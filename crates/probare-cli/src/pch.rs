//! Proof-Carrying Hardware (`.pch` v2) Cryptographic Exporter & Verifier for `probare-cli`.
//!
//! Uses the unified 256-byte `LPCH` v2 layout (`probare_core::pch::PchHeaderV2`)
//! via `probare_evidence::pch_bundle`.

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use probare_core::pch::{PchBugType, PchVerdict};
use probare_evidence::pch_bundle::{verify_pch_v2_bundle, write_pch_v2_bundle, PchBundleSpec};

/// Standard artifact filenames expected in an evidence directory.
pub const ARTIFACT_FILES: &[&str] = &["target.ll", "smt_trace.smt2", "results.json"];

/// Generates an immutable `.pch` v2 artifact (`256B LPCH header` + `tar.gz`) from `dir`.
pub fn generate_pch(dir: &Path, output_pch: &Path) -> Result<()> {
    if !dir.is_dir() {
        bail!(
            "evidence target directory '{}' does not exist",
            dir.display()
        );
    }

    for &filename in ARTIFACT_FILES {
        let p = dir.join(filename);
        if !p.exists() {
            bail!(
                "missing required evidence artifact '{}' in {}",
                filename,
                dir.display()
            );
        }
    }

    let ll_bytes = fs::read(dir.join("target.ll")).context("failed reading target.ll")?;
    let smt_bytes =
        fs::read(dir.join("smt_trace.smt2")).context("failed reading smt_trace.smt2")?;
    let res_bytes = fs::read(dir.join("results.json")).context("failed reading results.json")?;
    let exploit_opt = fs::read(dir.join("exploit.c")).ok();

    let res_str = String::from_utf8_lossy(&res_bytes);
    let verdict = if res_str.contains("\"refuted\"") || res_str.contains("\"REFUTED\"") {
        PchVerdict::Refuted
    } else if res_str.contains("\"proved\"") || res_str.contains("\"PROVED\"") {
        PchVerdict::Proved
    } else {
        PchVerdict::Unknown
    };
    let bug_type = if verdict == PchVerdict::Refuted {
        PchBugType::Other
    } else {
        PchBugType::None
    };

    let spec = PchBundleSpec {
        target_name: "target.ll",
        function_name: "verified_module",
        verdict,
        bug_type,
        line: 0,
        k_bound: 8,
        solver1: "z3-5.1.0",
        solver2: "cvc5-1.4.2",
        ll_bytes: &ll_bytes,
        smt_bytes: &smt_bytes,
        results_json_bytes: &res_bytes,
        exploit_c_bytes: exploit_opt.as_deref(),
        timestamp_override: None,
        signing_key_hint: None,
    };

    write_pch_v2_bundle(&spec, output_pch).map_err(|e| anyhow::anyhow!(e))?;
    Ok(())
}

/// Verifies a `.pch` v2 artifact offline.
pub fn verify_pch(pch_path: &Path) -> Result<bool> {
    if !pch_path.exists() {
        bail!("PCH artifact '{}' not found", pch_path.display());
    }
    match verify_pch_v2_bundle(pch_path, None) {
        Ok(_) => Ok(true),
        Err(e) => {
            eprintln!("PCH Verification Error: {e}");
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pch_export_and_verification_roundtrip() -> Result<()> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("pch_test_{nanos}"));
        fs::create_dir_all(&temp_dir)?;

        fs::write(
            temp_dir.join("target.ll"),
            "define void @kernel() { ret void }",
        )?;
        fs::write(
            temp_dir.join("smt_trace.smt2"),
            "(assert true)\n(check-sat)",
        )?;
        fs::write(
            temp_dir.join("results.json"),
            r#"{"target":"target.ll","function":"kernel","outcome":"proved"}"#,
        )?;

        let pch_file = temp_dir.join("artifact.pch");
        generate_pch(&temp_dir, &pch_file)?;
        assert!(pch_file.exists());

        let valid = verify_pch(&pch_file)?;
        assert!(valid, "PCH v2 bundle must verify cleanly");

        let _ = fs::remove_dir_all(&temp_dir);
        Ok(())
    }
}
