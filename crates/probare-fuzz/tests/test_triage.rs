//! Unit & integration tests for `probare_fuzz::triage`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_fuzz::pch_fuzz::verify_fuzz_pch;
use probare_fuzz::triage::{minimize_crash_input, triage_crashes, MAX_MINIMIZE_EVALS};

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn test_minimizer_respects_1000_eval_cap_and_shrinks_tail() {
    let mut big = vec![0xABu8; 2048];
    big[0] = 0x07;
    let mut calls = 0usize;
    let minimized = minimize_crash_input(&big, |cand| {
        calls += 1;
        !cand.is_empty() && cand[0] == 0x07
    });
    assert!(
        calls <= MAX_MINIMIZE_EVALS,
        "minimizer must never exceed 1,000 eval calls (got {calls})"
    );
    assert_eq!(minimized[0], 0x07);
    assert!(minimized.len() < big.len());
}

#[tokio::test]
async fn test_triage_confirm_minimize_standalone_gcc_exploit_and_sarif(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let crashes_dir = dir.path().join("crashes");
    let out_dir = dir.path().join("triage_out");
    fs::create_dir_all(&crashes_dir)?;

    // Metadata .txt must be ignored
    fs::write(crashes_dir.join("README.txt"), "AFL++ metadata")?;

    // Unconfirmed benign input (idx = 1, flag = 0 -> safe_exit)
    let mut benign = vec![0u8; 32];
    benign[0] = 1;
    fs::write(crashes_dir.join("crash_benign.bin"), &benign)?;

    // Confirmed OOB write input (idx = 7, flag = 0 -> oob_store at line 42) with noisy tail
    let mut crashing = vec![0xFFu8; 64];
    crashing[0..4].copy_from_slice(&7u32.to_le_bytes());
    crashing[4..8].copy_from_slice(&0u32.to_le_bytes());
    fs::write(crashes_dir.join("crash_oob_line42.bin"), &crashing)?;

    let target = fixture_path("oob_and_ext.ll");
    let results = triage_crashes(
        &crashes_dir,
        &target.to_string_lossy(),
        "vulnerable_with_ext",
        4,
        &out_dir,
    )
    .await?;

    assert_eq!(
        results.len(),
        2,
        "README.txt must be skipped, leaving 2 binary inputs"
    );

    let unconfirmed = results
        .iter()
        .find(|r| r.crash_file == "crash_benign.bin")
        .ok_or("missing benign result")?;
    assert!(!unconfirmed.confirmed);
    assert!(unconfirmed.exploit_c.is_none());
    assert!(unconfirmed.pch_path.is_none());

    let confirmed = results
        .iter()
        .find(|r| r.crash_file == "crash_oob_line42.bin")
        .ok_or("missing confirmed result")?;
    assert!(confirmed.confirmed);
    assert_eq!(confirmed.line, Some(42));
    assert!(confirmed.minimized_input_hex.len() / 2 < crashing.len());

    // Compile exploit.c standalone with `gcc exploit.c -o exploit` and verify deterministic crash!
    let exploit_c = PathBuf::from(confirmed.exploit_c.as_deref().ok_or("missing exploit_c")?);
    let exploit_bin = dir.path().join("standalone_exploit");
    let gcc_status = Command::new("gcc")
        .arg(&exploit_c)
        .arg("-o")
        .arg(&exploit_bin)
        .status()?;
    assert!(
        gcc_status.success(),
        "gcc exploit.c -o exploit must succeed standalone"
    );

    let run_out = Command::new(&exploit_bin).output()?;
    assert!(
        !run_out.status.success(),
        "standalone ./exploit must deterministically fault on execution"
    );

    // Verify .pch v2 certificate & SARIF 2.1.0 schema fields
    let pch_path = PathBuf::from(confirmed.pch_path.as_deref().ok_or("missing pch_path")?);
    let pch_summary = verify_fuzz_pch(&pch_path, None)?;
    assert_eq!(pch_summary.verdict, "REFUTED");
    assert_eq!(pch_summary.function, "vulnerable_with_ext");

    let sarif_text = fs::read_to_string(out_dir.join("probare_fuzz.sarif"))?;
    let sarif_val: serde_json::Value = serde_json::from_str(&sarif_text)?;
    assert_eq!(sarif_val["version"], "2.1.0");
    assert!(!sarif_val["runs"][0]["results"]
        .as_array()
        .ok_or("missing sarif results")?
        .is_empty());
    assert!(out_dir.join("triage_results.json").is_file());
    assert!(out_dir.join("summary.md").is_file());

    Ok(())
}
