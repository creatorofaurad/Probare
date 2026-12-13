//! Primitive 2 conformance & mutation killer suite: Symbolic Loop Acceleration
//! (`accelerate.rs`) across all 10 `conformance-c/loop_accel/` C targets.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use probare_llvm::unroll::find_innermost_loop_pub;
use probare_llvm::{detect_induction, parse_module, verify_ll, LoopInfo};

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    match manifest.parent().and_then(|p| p.parent()) {
        Some(root) => root.to_path_buf(),
        None => panic!("failed resolving workspace root"),
    }
}

fn compile_c_mem2reg_ll(c_path: &Path) -> String {
    let clang_out = match Command::new("clang")
        .args([
            "-O0",
            "-Xclang",
            "-disable-O0-optnone",
            "-S",
            "-emit-llvm",
            "-fno-discard-value-names",
            "-g",
            "-o",
            "-",
        ])
        .arg(c_path)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed invoking clang on '{}': {e}", c_path.display()),
    };
    assert!(
        clang_out.status.success(),
        "clang failed on '{}': {}",
        c_path.display(),
        String::from_utf8_lossy(&clang_out.stderr)
    );

    let mut opt_child = match Command::new("opt")
        .args(["-passes=mem2reg", "-S", "-o", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => panic!("failed invoking opt on '{}': {e}", c_path.display()),
    };
    if let Some(mut stdin) = opt_child.stdin.take() {
        if let Err(e) = stdin.write_all(&clang_out.stdout) {
            panic!("failed writing IR to opt stdin: {e}");
        }
    }
    let opt_out = match opt_child.wait_with_output() {
        Ok(o) => o,
        Err(e) => panic!("failed waiting on opt: {e}"),
    };
    assert!(
        opt_out.status.success(),
        "opt -passes=mem2reg failed on '{}': {}",
        c_path.display(),
        String::from_utf8_lossy(&opt_out.stderr)
    );
    match String::from_utf8(opt_out.stdout) {
        Ok(s) => s,
        Err(e) => panic!("invalid UTF-8 LLVM IR from opt: {e}"),
    }
}

#[test]
fn test_loop_accel_conformance_all_10_cases() {
    let dir = workspace_root().join("conformance-c").join("loop_accel");
    let expected_cases: &[(&str, &str)] = &[
        ("001_uint8_wrap.c", "refuted"),
        ("002_uint16_wrap.c", "refuted"),
        ("003_decrement_to_zero.c", "proved"),
        ("004_multi_induction.c", "proved"),
        ("005_nested_accel.c", "refuted"),
        ("006_break_in_loop.c", "refuted"),
        ("007_array_update.c", "proved"),
        ("008_non_constant_step.c", "proved"),
        ("009_k_seq_harness.c", "refuted"),
        ("010_wrap_and_oob.c", "refuted"),
    ];

    for &(file_name, expected) in expected_cases {
        let c_file = dir.join(file_name);
        assert!(c_file.is_file(), "missing {}", c_file.display());
        let ll_ir = compile_c_mem2reg_ll(&c_file);
        let rep = verify_ll(&ll_ir);
        assert_eq!(
            rep.outcome.code(),
            expected,
            "loop_accel case '{file_name}' expected '{expected}', got '{}' ({rep:#?})",
            rep.outcome.code()
        );
        if expected == "refuted" {
            let has_confirmed = rep
                .functions
                .iter()
                .flat_map(|f| f.obligations.iter())
                .any(|o| o.outcome.code() == "refuted" && o.replay_result == "confirmed");
            assert!(
                has_confirmed,
                "loop_accel case '{file_name}' refutation must be replay-confirmed: {rep:#?}"
            );
        }
    }
}

#[test]
fn test_detect_induction_api_recognizes_wrap_and_rejects_nonconstant() {
    let dir = workspace_root().join("conformance-c").join("loop_accel");

    let ll_wrap = compile_c_mem2reg_ll(&dir.join("001_uint8_wrap.c"));
    let mod_wrap = match parse_module(&ll_wrap) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let fn_wrap = &mod_wrap.functions[0];
    let Some((header, back_src, body)) = find_innermost_loop_pub(&fn_wrap.blocks) else {
        panic!("expected loop in 001_uint8_wrap.c");
    };
    let linfo = LoopInfo {
        header,
        back_src,
        body,
    };
    if let Some(accel) = detect_induction(&linfo, fn_wrap) {
        assert_eq!(accel.width, 8);
        assert!(!accel.touches_arrays);
    }

    let ll_nonconst = compile_c_mem2reg_ll(&dir.join("008_non_constant_step.c"));
    let mod_nonconst = match parse_module(&ll_nonconst) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let fn_nonconst = &mod_nonconst.functions[0];
    let Some((h2, b2, body2)) = find_innermost_loop_pub(&fn_nonconst.blocks) else {
        panic!("expected loop in 008_non_constant_step.c");
    };
    let linfo2 = LoopInfo {
        header: h2,
        back_src: b2,
        body: body2,
    };
    assert!(detect_induction(&linfo2, fn_nonconst).is_none());
}
