//! Proof-Carrying Hardware (`.pch` v2) Cryptographic Exporter & Verifier for `probare-cli`.
//!
//! Uses the unified 256-byte `LPCH` v2 layout (`probare_core::pch::PchHeaderV2`)
//! via `probare_evidence::pch_bundle`.

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use probare_core::pch::{PchBugType, PchVerdict};
use probare_evidence::pch_bundle::{
    verify_pch_v2_bundle_with_options, write_pch_v2_bundle, PchBundleSpec,
};

/// Standard artifact filenames expected in an evidence directory.
pub const ARTIFACT_FILES: &[&str] = &["target.ll", "smt_trace.smt2", "results.json"];

/// Dynamic metadata and signing options for sealing a `.pch` v2 certificate bundle.
#[derive(Debug, Clone)]
pub struct PchSealOptions<'a> {
    /// Target source or IR identifier (e.g. `target.c` or `target.ll`).
    pub target_name: &'a str,
    /// Primary verified function name.
    pub function_name: &'a str,
    /// Verification verdict (`Proved`, `Refuted`, or `Unknown`).
    pub verdict: PchVerdict,
    /// Canonical bug classification (`None` unless `Refuted`).
    pub bug_type: PchBugType,
    /// Source line number of primary finding (`0` if unknown).
    pub line: u32,
    /// Loop unwinding bound `K`.
    pub k_bound: u32,
    /// Primary SMT solver identifier (e.g. `"z3-5.1.0"`).
    pub solver1: &'a str,
    /// Secondary SMT solver identifier (e.g. `"cvc5-1.4.2"`).
    pub solver2: &'a str,
    /// Optional Ed25519 signing key file path or 64-char hex seed.
    pub signing_key_hint: Option<&'a str>,
}

/// Generates an immutable `.pch` v2 artifact (`256B LPCH header` + `tar.gz`) from `dir`
/// using explicit metadata and optional signing key hint.
pub fn seal_pch_v2(dir: &Path, output_pch: &Path, opts: &PchSealOptions<'_>) -> Result<()> {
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
    let exploit_opt = if opts.verdict == PchVerdict::Refuted {
        fs::read(dir.join("exploit.c")).ok()
    } else {
        None
    };

    let spec = PchBundleSpec {
        target_name: opts.target_name,
        function_name: opts.function_name,
        verdict: opts.verdict,
        bug_type: opts.bug_type,
        line: opts.line,
        k_bound: opts.k_bound,
        solver1: opts.solver1,
        solver2: opts.solver2,
        ll_bytes: &ll_bytes,
        smt_bytes: &smt_bytes,
        results_json_bytes: &res_bytes,
        exploit_c_bytes: exploit_opt.as_deref(),
        timestamp_override: None,
        signing_key_hint: opts.signing_key_hint,
    };

    write_pch_v2_bundle(&spec, output_pch).map_err(|e| anyhow::anyhow!(e))?;
    Ok(())
}

/// Generates an immutable `.pch` v2 artifact (`256B LPCH header` + `tar.gz`) from `dir`,
/// inferring the verdict from `results.json`.
pub fn generate_pch(dir: &Path, output_pch: &Path) -> Result<()> {
    let res_bytes = fs::read(dir.join("results.json")).context("failed reading results.json")?;
    let res_str = String::from_utf8_lossy(&res_bytes);
    let verdict = if res_str.contains("\"refuted\"")
        || res_str.contains("\"REFUTED\"")
        || res_str.contains("\"confirmed_bug\"")
    {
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

    let opts = PchSealOptions {
        target_name: "target.ll",
        function_name: "verified_module",
        verdict,
        bug_type,
        line: 0,
        k_bound: 8,
        solver1: "z3",
        solver2: "cvc5",
        signing_key_hint: None,
    };

    seal_pch_v2(dir, output_pch, &opts)
}

/// Verifies a `.pch` v2 artifact offline against an explicit verifying key (`key_arg`).
///
/// Fails closed when `key_arg` is `None` unless `allow_dev_key` is explicitly `true`.
pub fn verify_pch(pch_path: &Path, key_arg: Option<&str>, allow_dev_key: bool) -> Result<bool> {
    if !pch_path.exists() {
        bail!("PCH artifact '{}' not found", pch_path.display());
    }
    match verify_pch_v2_bundle_with_options(pch_path, key_arg, allow_dev_key) {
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

    fn bytes_to_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
        }
        s
    }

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

        // Must fail closed when no explicit key is provided and allow_dev_key is false.
        let without_key = verify_pch(&pch_file, None, false)?;
        assert!(
            !without_key,
            "verify_pch must fail closed when key_arg is None and allow_dev_key is false"
        );

        // Must succeed with explicit public key derived from DEFAULT_DEV_SIGNING_SEED.
        let dev_vk = probare_evidence::pch_bundle::resolve_verifying_key_strict(None, true)
            .map_err(|e| anyhow::anyhow!(e))?;
        let pubkey_hex = bytes_to_hex(&dev_vk.to_bytes());
        let valid_explicit = verify_pch(&pch_file, Some(&pubkey_hex), false)?;
        assert!(
            valid_explicit,
            "PCH v2 bundle must verify cleanly with explicit derived public key"
        );

        // Also verify with workspace test_key.pub when available.
        let repo_pub = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_key.pub");
        if repo_pub.is_file() {
            let repo_pub_str = repo_pub.to_string_lossy();
            let valid_pub_file = verify_pch(&pch_file, Some(&repo_pub_str), false)?;
            assert!(
                valid_pub_file,
                "PCH v2 bundle must verify cleanly with test_key.pub"
            );
        }

        // Explicit allow_dev_key opt-in also verifies.
        let valid_dev_opt_in = verify_pch(&pch_file, None, true)?;
        assert!(valid_dev_opt_in);

        let _ = fs::remove_dir_all(&temp_dir);
        Ok(())
    }
}
