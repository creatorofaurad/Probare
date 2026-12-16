//! End-to-end fail-closed CLI regression tests for `probare verify-ll` and `probare audit`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_core::pch::PchVerdict;
use probare_verify::{load_verifying_key, verify_one_pch, VerifyOptions};

fn probare_bin() -> &'static str {
    env!("CARGO_BIN_EXE_probare")
}

fn unique_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "probare_cli_fail_closed_{tag}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    if let Err(e) = fs::create_dir_all(&dir) {
        panic!("failed creating temp dir '{}': {e}", dir.display());
    }
    dir
}

fn assert_never_proved(stdout: &str, stderr: &str, context: &str) {
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    assert!(
        !combined.contains("proved"),
        "{context}: output must never report 'proved', got:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn verify_ll_invalid_or_corrupted_ir_fails_closed() {
    let dir = unique_temp_dir("invalid_ll");
    let bad_ll = dir.join("corrupted.ll");
    if let Err(e) = fs::write(
        &bad_ll,
        "define i32 @broken(i32 %x) {\n  %r = add nsw i32 %x, @@@CORRUPT\n",
    ) {
        panic!("failed writing corrupted .ll: {e}");
    }

    for fmt in ["text", "json"] {
        let out = match Command::new(probare_bin())
            .args(["verify-ll", "--format", fmt])
            .arg(&bad_ll)
            .output()
        {
            Ok(o) => o,
            Err(e) => panic!("failed spawning probare verify-ll: {e}"),
        };

        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(20),
            "corrupted .ll (--format {fmt}) must exit 20, got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status.code()
        );
        assert_never_proved(&stdout, &stderr, "corrupted .ll");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn audit_invalid_c_syntax_fails_closed_both_frontends() {
    let dir = unique_temp_dir("invalid_c");
    let bad_c = dir.join("broken.c");
    if let Err(e) = fs::write(&bad_c, "int broken(int x { return x + ; }\n") {
        panic!("failed writing broken C file: {e}");
    }

    for frontend in ["clang", "probare"] {
        let out_dir = dir.join(format!("out_{frontend}"));
        let out = match Command::new(probare_bin())
            .args(["audit", "--frontend", frontend, "--output"])
            .arg(&out_dir)
            .arg(&bad_c)
            .output()
        {
            Ok(o) => o,
            Err(e) => panic!("failed spawning probare audit ({frontend}): {e}"),
        };

        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(20),
            "invalid C syntax (--frontend {frontend}) must exit 20, got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status.code()
        );
        assert_never_proved(&stdout, &stderr, &format!("invalid C ({frontend})"));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn verify_ll_missing_solvers_empty_path_fails_closed() {
    let dir = unique_temp_dir("missing_solvers");
    let valid_ll = dir.join("safe.ll");
    let ll_ir = "\
define dso_local i32 @safe_add(i32 %a, i32 %b) {
entry:
  %c1 = icmp sgt i32 %a, 100
  %c2 = icmp slt i32 %a, -100
  %o1 = or i1 %c1, %c2
  %c3 = icmp sgt i32 %b, 100
  %c4 = icmp slt i32 %b, -100
  %o2 = or i1 %c3, %c4
  %oob = or i1 %o1, %o2
  br i1 %oob, label %bail, label %ok
bail:
  ret i32 0
ok:
  %sum = add nsw i32 %a, %b
  ret i32 %sum
}
";
    if let Err(e) = fs::write(&valid_ll, ll_ir) {
        panic!("failed writing valid .ll: {e}");
    }

    let out = match Command::new(probare_bin())
        .env("PATH", "")
        .args(["verify-ll", "--format", "json"])
        .arg(&valid_ll)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed spawning probare verify-ll with empty PATH: {e}"),
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(20),
        "verify-ll with PATH=\"\" must exit 20, got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code()
    );
    assert_never_proved(&stdout, &stderr, "missing solvers (PATH=\"\")");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn audit_safe_c_with_pch_emits_verified_proved_bundle() {
    if !probare_driver::is_available("z3") || !probare_driver::is_available("cvc5") {
        eprintln!("skipping: z3/cvc5 solvers not available");
        return;
    }

    let dir = unique_temp_dir("safe_pch");
    let safe_c = dir.join("safe_add.c");
    let ev_dir = dir.join("evidence");
    let pch_path = dir.join("safe_add.pch");

    let c_src = "\
int safe_add(int a, int b) {
    if (a > 100 || a < -100 || b > 100 || b < -100) {
        return 0;
    }
    return a + b;
}
";
    if let Err(e) = fs::write(&safe_c, c_src) {
        panic!("failed writing safe C file: {e}");
    }

    let out = match Command::new(probare_bin())
        .args(["audit", "--output"])
        .arg(&ev_dir)
        .arg("--pch")
        .arg(&pch_path)
        .arg(&safe_c)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed spawning probare audit: {e}"),
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "audit on safe C must exit 0 (PROVED), got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code()
    );

    assert!(ev_dir.join("target.ll").is_file(), "target.ll must exist");
    assert!(
        ev_dir.join("smt_trace.smt2").is_file(),
        "smt_trace.smt2 must exist"
    );
    assert!(
        ev_dir.join("results.json").is_file(),
        "results.json must exist"
    );
    assert!(
        !ev_dir.join("exploit.c").exists(),
        "safe C program must not emit exploit.c"
    );
    assert!(pch_path.is_file(), "sealed .pch v2 file must exist");

    let results_str = match fs::read_to_string(ev_dir.join("results.json")) {
        Ok(s) => s,
        Err(e) => panic!("failed reading results.json: {e}"),
    };
    assert!(results_str.contains("\"target\": \"safe_add.c\""));
    assert!(results_str.contains("\"function\": \"safe_add\""));
    assert!(results_str.contains("\"outcome\": \"proved\""));

    // Verify the emitted .pch v2 bundle offline with an explicit public key (never silent dev fallback).
    let pub_key_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_key.pub");
    assert!(
        pub_key_path.is_file(),
        "expected workspace test_key.pub at '{}'",
        pub_key_path.display()
    );
    let vk = match load_verifying_key(&VerifyOptions {
        key: Some(pub_key_path.to_string_lossy().into_owned()),
        allow_dev_key: false,
    }) {
        Ok(k) => k,
        Err(e) => panic!("failed loading explicit public key: {e}"),
    };

    let verdict = match verify_one_pch(&pch_path, &vk) {
        Ok(v) => v,
        Err(e) => panic!("verify_one_pch failed on emitted .pch v2 bundle: {e}"),
    };
    assert_eq!(
        verdict,
        PchVerdict::Proved,
        "verified .pch v2 verdict must be PchVerdict::Proved"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn audit_unconfirmed_repro_downgrades_exit_json_and_pch() {
    if !probare_driver::is_available("z3") || !probare_driver::is_available("cvc5") {
        eprintln!("skipping: z3/cvc5 solvers not available");
        return;
    }

    let dir = unique_temp_dir("repro_downgrade");
    let c_path = dir.join("unconfirmable_size.c");
    let ev_dir = dir.join("evidence");
    let pch_path = dir.join("unconfirmable_size.pch");

    // `SizeOverflow` on `_kmalloc_noprof(a + b, 0)` is SAT and refuted in SMT/IR eval,
    // while standalone C reproducer linking/ASan cannot reproduce an external kernel alloc.
    let c_src = "\
void *_kmalloc_noprof(unsigned long size, int flags);
void *alloc_sum(unsigned int a, unsigned int b) {
    unsigned int total = a + b;
    return _kmalloc_noprof(total, 0);
}
";
    if let Err(e) = fs::write(&c_path, c_src) {
        panic!("failed writing test C file: {e}");
    }

    let out = match Command::new(probare_bin())
        .args(["audit", "--output"])
        .arg(&ev_dir)
        .arg("--pch")
        .arg(&pch_path)
        .arg(&c_path)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed spawning probare audit: {e}"),
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(11),
        "unconfirmed SMT refutation under audit must downgrade to exit 11 (UNKNOWN), got {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status.code()
    );
    assert!(
        !ev_dir.join("exploit.c").exists(),
        "unconfirmed audit must not emit exploit.c"
    );

    let results_str = match fs::read_to_string(ev_dir.join("results.json")) {
        Ok(s) => s,
        Err(e) => panic!("failed reading results.json: {e}"),
    };
    assert!(
        results_str.contains("\"outcome\": \"possible_violation\""),
        "results.json must report possible_violation after failed replay:\n{results_str}"
    );
    assert!(
        !results_str.contains("\"refuted\""),
        "results.json must never retain 'refuted' after failed replay:\n{results_str}"
    );

    let pub_key_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_key.pub");
    let vk = match load_verifying_key(&VerifyOptions {
        key: Some(pub_key_path.to_string_lossy().into_owned()),
        allow_dev_key: false,
    }) {
        Ok(k) => k,
        Err(e) => panic!("failed loading public key: {e}"),
    };
    let verdict = match verify_one_pch(&pch_path, &vk) {
        Ok(v) => v,
        Err(e) => panic!("verify_one_pch failed on downgraded .pch bundle: {e}"),
    };
    assert_eq!(
        verdict,
        PchVerdict::Unknown,
        "sealed .pch verdict must be PchVerdict::Unknown when ASan replay fails"
    );

    let _ = fs::remove_dir_all(&dir);
}
