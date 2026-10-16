//! Tests for T13: Content-addressed verification record
//!
//! SPEC: T13.R001..T13.R041

use std::process::Command;
use std::fs;
use std::env;

#[test]
fn test_t13_export_evidence_flag_recognized() {
    let output = Command::new(env!("CARGO_BIN_EXE_probare"))
        .output()
        .expect("failed to run probare binary");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--export-evidence"),
        "SPEC: T13.R002: --export-evidence flag must be listed in USAGE. Got: {stderr}"
    );
    assert!(
        stderr.contains("--check-evidence"),
        "SPEC: T13.R002: --check-evidence flag must be listed in USAGE. Got: {stderr}"
    );
}

#[test]
fn test_t13_export_and_check_evidence_proved_case() {
    let tmp = env::temp_dir().join(format!("probare_ev_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create temp dir");
    let ev_dir = tmp.join("evidence");

    // 1. Export evidence on a known proved canary
    let out = Command::new(env!("CARGO_BIN_EXE_probare"))
        .arg("check")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/cases/620_evidence_add_guarded/program.prb"))
        .arg("--export-evidence")
        .arg(&ev_dir)
        .output()
        .expect("run probare check");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "Check on 620 must succeed. Stdout: {stdout}, Stderr: {stderr}");
    assert!(ev_dir.join("manifest.json").exists(), "manifest.json must exist");
    assert!(ev_dir.join("results.json").exists(), "results.json must exist");
    assert!(ev_dir.join("inputs").exists(), "inputs/ must exist");
    assert!(ev_dir.join("smt").exists(), "smt/ must exist");

    // 2. Offline verify via --check-evidence
    let chk = Command::new(env!("CARGO_BIN_EXE_probare"))
        .arg("check")
        .arg("--check-evidence")
        .arg(&ev_dir)
        .output()
        .expect("run probare check-evidence");

    assert_eq!(chk.status.code(), Some(0), "--check-evidence on unmodified dir must succeed");

    // 3. Tamper test: flip byte in manifest.json -> must fail
    let manifest_path = ev_dir.join("manifest.json");
    let manifest_str = fs::read_to_string(&manifest_path).expect("read manifest");
    fs::write(&manifest_path, manifest_str + " ").expect("tamper manifest");

    let chk_tampered = Command::new(env!("CARGO_BIN_EXE_probare"))
        .arg("check")
        .arg("--check-evidence")
        .arg(&ev_dir)
        .output()
        .expect("run probare check-evidence on tampered");

    assert_ne!(chk_tampered.status.code(), Some(0), "SPEC: T13.R038: tampered evidence must fail");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn ind_t13_oracle_m300_kill() {
    let tmp = std::env::temp_dir().join("probare_m300_test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let res = probare_evidence::export_evidence(
        &tmp,
        &std::path::PathBuf::from("test.prb"),
        "fn f() -> u8 { return 0; }",
        &[],
        &[],
        "proved",
    );
    assert!(res.is_ok());
    assert!(tmp.join("results.json").exists(), "M300 must be killed: results.json missing");
    let _ = std::fs::remove_dir_all(&tmp);
}
