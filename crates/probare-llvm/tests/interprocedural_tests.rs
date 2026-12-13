//! Primitive 4 conformance & mutation killer suite: Inter-Procedural Summaries
//! (`summary.rs`) + `llvm-link` cross-file linking across all 10 `conformance-c/interprocedural/` targets.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use probare_llvm::{compute_summaries, parse_module, verify_ll};

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    match manifest.parent().and_then(|p| p.parent()) {
        Some(root) => root.to_path_buf(),
        None => panic!("failed resolving workspace root"),
    }
}

fn compile_c_to_ll(c_path: &Path) -> String {
    let out = match Command::new("clang")
        .args([
            "-O0",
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
        out.status.success(),
        "clang failed on '{}': {}",
        c_path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    match String::from_utf8(out.stdout) {
        Ok(s) => s,
        Err(e) => panic!("invalid UTF-8 LLVM IR from clang: {e}"),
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
    assert!(clang_out.status.success());
    let mut opt_child = match Command::new("opt")
        .args(["-passes=mem2reg", "-S", "-o", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => panic!("failed invoking opt: {e}"),
    };
    if let Some(mut stdin) = opt_child.stdin.take() {
        if let Err(e) = stdin.write_all(&clang_out.stdout) {
            panic!("failed writing to opt stdin: {e}");
        }
    }
    let opt_out = match opt_child.wait_with_output() {
        Ok(o) => o,
        Err(e) => panic!("failed waiting on opt: {e}"),
    };
    assert!(opt_out.status.success());
    match String::from_utf8(opt_out.stdout) {
        Ok(s) => s,
        Err(e) => panic!("invalid UTF-8: {e}"),
    }
}

fn link_two_c_files_to_ll(src_a: &Path, src_b: &Path) -> String {
    let work_dir = std::env::temp_dir().join(format!("probare_link_test_{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&work_dir) {
        panic!("failed creating temp dir: {e}");
    }
    let bc_a = work_dir.join("a.bc");
    let bc_b = work_dir.join("b.bc");
    let linked_ll = work_dir.join("linked.ll");

    for (src, bc) in [(src_a, &bc_a), (src_b, &bc_b)] {
        let st = match Command::new("clang")
            .args(["-O0", "-emit-llvm", "-c", "-g", "-fno-discard-value-names"])
            .arg(src)
            .arg("-o")
            .arg(bc)
            .status()
        {
            Ok(s) => s,
            Err(e) => panic!("clang failed on '{}': {e}", src.display()),
        };
        assert!(
            st.success(),
            "clang bitcode compile failed on '{}'",
            src.display()
        );
    }

    let link_st = match Command::new("llvm-link")
        .args(["-S", "-o"])
        .arg(&linked_ll)
        .arg(&bc_a)
        .arg(&bc_b)
        .status()
    {
        Ok(s) => s,
        Err(e) => panic!("llvm-link failed: {e}"),
    };
    assert!(link_st.success(), "llvm-link exited non-zero");

    let text = match fs::read_to_string(&linked_ll) {
        Ok(s) => s,
        Err(e) => panic!("failed reading linked .ll: {e}"),
    };
    let _ = fs::remove_dir_all(&work_dir);
    text
}

#[test]
fn test_interprocedural_conformance_cases_001_to_009() {
    let dir = workspace_root()
        .join("conformance-c")
        .join("interprocedural");
    let expected_cases: &[(&str, &str)] = &[
        ("001_cross_file_validation.c", "proved"),
        ("002_precondition_violation.c", "refuted"),
        ("003_global_modification.c", "refuted"),
        ("004_recursive_havoc.c", "refuted"),
        ("005_inlined_small.c", "proved"),
        ("006_summarized_large.c", "proved"),
        ("007_multi_callee_chain.c", "proved"),
        ("008_shared_global_race.c", "refuted"),
        ("009_return_value_flow.c", "refuted"),
    ];

    for &(file_name, expected) in expected_cases {
        let c_file = dir.join(file_name);
        assert!(c_file.is_file(), "missing {}", c_file.display());
        let ll_ir = if file_name.starts_with("006_") {
            compile_c_mem2reg_ll(&c_file)
        } else {
            compile_c_to_ll(&c_file)
        };
        let rep = verify_ll(&ll_ir);
        assert_eq!(
            rep.outcome.code(),
            expected,
            "interprocedural case '{file_name}' expected '{expected}', got '{}' ({rep:#?})",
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
                "interprocedural case '{file_name}' refutation must be replay-confirmed: {rep:#?}"
            );
        }
    }
}

#[test]
fn test_interprocedural_010_llvm_link_cross_file() {
    let dir = workspace_root()
        .join("conformance-c")
        .join("interprocedural");
    let ir_text = link_two_c_files_to_ll(
        &dir.join("010_llvm_link_cross_file.c"),
        &dir.join("010_llvm_link_helper.c"),
    );
    let rep = verify_ll(&ir_text);
    assert_eq!(
        rep.outcome.code(),
        "refuted",
        "010_llvm_link_cross_file expected 'refuted', got '{}' ({rep:#?})",
        rep.outcome.code()
    );
}

#[test]
fn test_compute_summaries_threshold_and_recursion_detection() {
    let dir = workspace_root()
        .join("conformance-c")
        .join("interprocedural");

    let ll_small = compile_c_to_ll(&dir.join("005_inlined_small.c"));
    let mod_small = match parse_module(&ll_small) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let sums_small = compute_summaries(&mod_small);
    let Some(s_small) = sums_small.get("small_mask_helper") else {
        panic!("missing small_mask_helper summary");
    };
    assert!(s_small.is_exact, "expected < 50-block function to be exact");
    assert!(!s_small.is_recursive);

    let ll_large = compile_c_to_ll(&dir.join("006_summarized_large.c"));
    let mod_large = match parse_module(&ll_large) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let sums_large = compute_summaries(&mod_large);
    let Some(s_large) = sums_large.get("large_dispatch_clamp") else {
        panic!("missing large_dispatch_clamp summary");
    };
    assert!(
        !s_large.is_exact,
        "expected >= 50-block function to be summarized (!is_exact)"
    );

    let ll_rec = compile_c_to_ll(&dir.join("004_recursive_havoc.c"));
    let mod_rec = match parse_module(&ll_rec) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let sums_rec = compute_summaries(&mod_rec);
    let Some(s_rec) = sums_rec.get("recursive_walk") else {
        panic!("missing recursive_walk summary");
    };
    assert!(
        s_rec.is_recursive,
        "expected recursive_walk to be marked recursive"
    );
}
