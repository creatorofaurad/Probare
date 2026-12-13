//! Security regression tests for `.pch` v2 bundle verification in `probare-evidence`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ed25519_dalek::{Signer, SigningKey};
use flate2::write::GzEncoder;
use flate2::Compression;
use probare_core::pch::{PchBugType, PchHeaderV2, PchVerdict, DEFAULT_DEV_SIGNING_SEED};
use probare_evidence::pch_bundle::{
    resolve_verifying_key, resolve_verifying_key_strict, verify_pch_v2_bundle,
    verify_pch_v2_bundle_with_options, write_pch_v2_bundle, PchBundleSpec,
};
use probare_evidence::sha256;
use tar::{Builder, Header};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "probare_evidence_{tag}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_tar_gz(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut buf = Vec::new();
    let enc = GzEncoder::new(&mut buf, Compression::default());
    let mut builder = Builder::new(enc);
    for (name, data) in entries {
        let mut hdr = Header::new_gnu();
        hdr.set_size(data.len() as u64);
        hdr.set_mode(0o644);
        hdr.set_mtime(0);
        hdr.set_cksum();
        builder.append_data(&mut hdr, name, *data)?;
    }
    let gz = builder.into_inner()?;
    gz.finish()?;
    Ok(buf)
}

struct CustomArtifacts<'a> {
    verdict: PchVerdict,
    ll: &'a [u8],
    smt: &'a [u8],
    results: &'a [u8],
    exploit: Option<&'a [u8]>,
}

fn write_custom_pch(
    out_path: &Path,
    sk: &SigningKey,
    artifacts: &CustomArtifacts<'_>,
    tar_entries: Option<&[(&str, &[u8])]>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut header = PchHeaderV2 {
        verdict: artifacts.verdict as u8,
        bug_type: if artifacts.verdict == PchVerdict::Refuted {
            PchBugType::OobWrite.to_field_bytes()
        } else {
            PchBugType::None.to_field_bytes()
        },
        line: 42,
        k_bound: 8,
        ll_sha256: sha256(artifacts.ll),
        smt_sha256: sha256(artifacts.smt),
        results_sha256: sha256(artifacts.results),
        exploit_sha256: artifacts.exploit.map(sha256).unwrap_or([0u8; 32]),
        timestamp: 1_763_730_000,
        ..PchHeaderV2::default()
    };
    let unsigned = header.to_bytes();
    header.signature = sk.sign(&unsigned[..PchHeaderV2::SIGNED_LEN]).to_bytes();

    let mut raw = header.to_bytes().to_vec();
    if let Some(entries) = tar_entries {
        raw.extend_from_slice(&build_tar_gz(entries)?);
    }
    fs::write(out_path, raw)?;
    Ok(())
}

#[test]
fn test_resolve_verifying_key_fails_closed_without_explicit_opt_in() -> Result<(), String> {
    assert!(resolve_verifying_key(None).is_err());
    assert!(resolve_verifying_key_strict(None, false).is_err());
    assert!(resolve_verifying_key_strict(Some("  "), true).is_err());

    let dev_vk = resolve_verifying_key_strict(None, true)?;
    let expected = SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED).verifying_key();
    assert_eq!(dev_vk.to_bytes(), expected.to_bytes());
    Ok(())
}

#[test]
fn test_verify_pch_v2_bundle_requires_key_and_all_artifacts(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("bundle_strict")?;
    let seed = [0x33u8; 32];
    let sk = SigningKey::from_bytes(&seed);
    let pk_hex = hex::encode(sk.verifying_key().to_bytes());
    let seed_hex = hex::encode(seed);

    let ll = b"define i32 @f() { ret i32 0 }";
    let smt = b"(assert false)\n(check-sat)";
    let results = br#"{"target":"unit.c","function":"f","verdict":"proved"}"#;
    let exploit = b"int main(void) { return 1; }\n";

    let valid_path = dir.path().join("valid.pch");
    let spec = PchBundleSpec {
        target_name: "unit.c",
        function_name: "f",
        verdict: PchVerdict::Proved,
        bug_type: PchBugType::None,
        line: 10,
        k_bound: 8,
        solver1: "z3",
        solver2: "cvc5",
        ll_bytes: ll,
        smt_bytes: smt,
        results_json_bytes: results,
        exploit_c_bytes: None,
        timestamp_override: Some(1_763_730_000),
        signing_key_hint: Some(&seed_hex),
    };
    write_pch_v2_bundle(&spec, &valid_path).map_err(std::io::Error::other)?;

    // Explicit key passes.
    let verified =
        verify_pch_v2_bundle(&valid_path, Some(&pk_hex)).map_err(std::io::Error::other)?;
    assert_eq!(verified.target_name, "unit.c");
    assert_eq!(verified.function_name, "f");
    assert_eq!(
        verified.verified_attachments,
        vec!["target.ll", "smt_trace.smt2", "results.json"]
    );

    // Missing key fails closed.
    assert!(verify_pch_v2_bundle(&valid_path, None).is_err());
    assert!(verify_pch_v2_bundle_with_options(&valid_path, None, false).is_err());

    let proved_artifacts = CustomArtifacts {
        verdict: PchVerdict::Proved,
        ll,
        smt,
        results,
        exploit: None,
    };

    // Stripped tar trailer with non-zero digests fails closed.
    let stripped = dir.path().join("stripped.pch");
    write_custom_pch(&stripped, &sk, &proved_artifacts, None)?;
    let err = verify_pch_v2_bundle(&stripped, Some(&pk_hex))
        .err()
        .unwrap_or_default();
    assert!(
        err.contains("missing tar.gz artifact payload"),
        "unexpected error: {err}"
    );

    // Missing each mandatory file fails closed.
    for (label, entries) in [
        (
            "missing_ll",
            vec![
                ("smt_trace.smt2", smt.as_slice()),
                ("results.json", results.as_slice()),
            ],
        ),
        (
            "missing_smt",
            vec![
                ("target.ll", ll.as_slice()),
                ("results.json", results.as_slice()),
            ],
        ),
        (
            "missing_results",
            vec![
                ("target.ll", ll.as_slice()),
                ("smt_trace.smt2", smt.as_slice()),
            ],
        ),
    ] {
        let p = dir.path().join(format!("{label}.pch"));
        write_custom_pch(&p, &sk, &proved_artifacts, Some(&entries))?;
        assert!(
            verify_pch_v2_bundle(&p, Some(&pk_hex)).is_err(),
            "{label} must fail closed"
        );
    }

    // Missing exploit.c when exploit_sha256 != 0 fails closed.
    let refuted_artifacts = CustomArtifacts {
        verdict: PchVerdict::Refuted,
        ll,
        smt,
        results,
        exploit: Some(exploit),
    };
    let missing_exp = dir.path().join("missing_exploit.pch");
    write_custom_pch(
        &missing_exp,
        &sk,
        &refuted_artifacts,
        Some(&[
            ("target.ll", ll),
            ("smt_trace.smt2", smt),
            ("results.json", results),
        ]),
    )?;
    assert!(verify_pch_v2_bundle(&missing_exp, Some(&pk_hex)).is_err());

    // Tampered attachment fails closed.
    let tampered = dir.path().join("tampered_ll.pch");
    write_custom_pch(
        &tampered,
        &sk,
        &proved_artifacts,
        Some(&[
            ("target.ll", b"define i32 @f() { ret i32 999 }"),
            ("smt_trace.smt2", smt),
            ("results.json", results),
        ]),
    )?;
    assert!(verify_pch_v2_bundle(&tampered, Some(&pk_hex)).is_err());

    Ok(())
}
