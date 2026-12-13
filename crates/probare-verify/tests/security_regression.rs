//! Security regression tests for standalone `.pch` v2 verification in `probare-verify`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ed25519_dalek::{Signer, SigningKey};
use flate2::write::GzEncoder;
use flate2::Compression;
use probare_core::pch::{PchBugType, PchHeaderV2, PchVerdict, DEFAULT_DEV_SIGNING_SEED};
use probare_core::sha256::sha256;
use probare_evidence::pch_bundle::{write_pch_v2_bundle, PchBundleSpec};
use probare_verify::{verify_one_pch, EXIT_VERIFICATION_FAILED};
use tar::{Builder, Header};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "probare_verify_sec_{tag}_{}_{id}",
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

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_probare-verify")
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

struct CraftedArtifacts<'a> {
    verdict: PchVerdict,
    ll: &'a [u8],
    smt: &'a [u8],
    results: &'a [u8],
    exploit: Option<&'a [u8]>,
}

fn write_crafted_pch_v2(
    out_path: &Path,
    sk: &SigningKey,
    artifacts: &CraftedArtifacts<'_>,
    tar_entries: Option<&[(&str, &[u8])]>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut header = PchHeaderV2 {
        verdict: artifacts.verdict as u8,
        bug_type: if artifacts.verdict == PchVerdict::Refuted {
            PchBugType::OobWrite.to_field_bytes()
        } else {
            PchBugType::None.to_field_bytes()
        },
        line: 17,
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

fn write_signed_pch_v3(out_path: &Path, sk: &SigningKey) -> Result<(), Box<dyn std::error::Error>> {
    let mut raw = vec![0u8; 512];
    raw[0..8].copy_from_slice(b"LPCHv3\0\0");
    raw[8..12].copy_from_slice(&3u32.to_le_bytes());
    raw[44..48].copy_from_slice(&1u32.to_le_bytes());
    let sig = sk.sign(&raw[..448]).to_bytes();
    raw[448..512].copy_from_slice(&sig);
    fs::write(out_path, raw)?;
    Ok(())
}

#[test]
fn test_cli_valid_pch_v2_passes_with_explicit_key() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("valid_explicit_key")?;
    let seed = [0x5Au8; 32];
    let sk = SigningKey::from_bytes(&seed);
    let pk_hex = hex::encode(sk.verifying_key().to_bytes());
    let seed_hex = hex::encode(seed);

    let pch_path = dir.path().join("proved.pch");
    let spec = PchBundleSpec {
        target_name: "driver.c",
        function_name: "probe_rx",
        verdict: PchVerdict::Proved,
        bug_type: PchBugType::None,
        line: 0,
        k_bound: 16,
        solver1: "z3-4.13",
        solver2: "cvc5-1.2",
        ll_bytes: b"define void @probe_rx() { ret void }",
        smt_bytes: b"(assert false)\n(check-sat)",
        results_json_bytes: br#"{"target":"driver.c","function":"probe_rx","verdict":"proved"}"#,
        exploit_c_bytes: None,
        timestamp_override: Some(1_763_730_000),
        signing_key_hint: Some(&seed_hex),
    };
    write_pch_v2_bundle(&spec, &pch_path).map_err(std::io::Error::other)?;

    // Also test verifying via a `.pub` key file.
    let pub_file = dir.path().join("release.pub");
    fs::write(&pub_file, format!("{pk_hex}\n"))?;

    let out_hex = Command::new(bin_path())
        .arg(&pch_path)
        .arg("--key")
        .arg(&pk_hex)
        .output()?;
    assert_eq!(out_hex.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out_hex.stdout);
    assert!(stdout.contains("✓ VERIFIED"));
    assert!(stdout.contains("probe_rx"));

    let out_file = Command::new(bin_path())
        .arg(&pch_path)
        .arg(format!("--key={}", pub_file.display()))
        .output()?;
    assert_eq!(out_file.status.code(), Some(0));

    // Valid Refuted bundle with exploit.c returns verdict exit code 10.
    let refuted_path = dir.path().join("refuted.pch");
    let refuted_spec = PchBundleSpec {
        verdict: PchVerdict::Refuted,
        bug_type: PchBugType::OobWrite,
        line: 88,
        exploit_c_bytes: Some(b"int main(void) { *(volatile int*)0 = 1; }\n"),
        ..spec
    };
    write_pch_v2_bundle(&refuted_spec, &refuted_path).map_err(std::io::Error::other)?;
    let out_refuted = Command::new(bin_path())
        .arg(&refuted_path)
        .arg("-k")
        .arg(&pk_hex)
        .output()?;
    assert_eq!(out_refuted.status.code(), Some(10));

    Ok(())
}

#[test]
fn test_cli_missing_key_fails_closed_without_allow_dev_key(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("missing_key")?;
    let dev_seed_hex = hex::encode(DEFAULT_DEV_SIGNING_SEED);
    let pch_path = dir.path().join("dev_signed.pch");
    let spec = PchBundleSpec {
        target_name: "demo.c",
        function_name: "entry",
        verdict: PchVerdict::Proved,
        bug_type: PchBugType::None,
        line: 0,
        k_bound: 8,
        solver1: "z3",
        solver2: "cvc5",
        ll_bytes: b"define void @entry() { ret void }",
        smt_bytes: b"(check-sat)",
        results_json_bytes: br#"{"target":"demo.c","function":"entry"}"#,
        exploit_c_bytes: None,
        timestamp_override: Some(1_763_730_000),
        signing_key_hint: Some(&dev_seed_hex),
    };
    write_pch_v2_bundle(&spec, &pch_path).map_err(std::io::Error::other)?;

    // Omitting --key without --allow-dev-key MUST fail closed with exit code 20.
    let output = Command::new(bin_path()).arg(&pch_path).output()?;
    assert_eq!(
        output.status.code(),
        Some(i32::from(EXIT_VERIFICATION_FAILED)),
        "expected fail-closed exit code 20 when --key is omitted"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--key"),
        "expected error message mentioning --key, got: {stderr}"
    );
    Ok(())
}

#[test]
fn test_cli_allow_dev_key_succeeds_with_loud_stderr_warning(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("allow_dev_key")?;
    let dev_seed_hex = hex::encode(DEFAULT_DEV_SIGNING_SEED);
    let pch_path = dir.path().join("dev_signed.pch");
    let spec = PchBundleSpec {
        target_name: "demo.c",
        function_name: "entry",
        verdict: PchVerdict::Proved,
        bug_type: PchBugType::None,
        line: 0,
        k_bound: 8,
        solver1: "z3",
        solver2: "cvc5",
        ll_bytes: b"define void @entry() { ret void }",
        smt_bytes: b"(check-sat)",
        results_json_bytes: br#"{"target":"demo.c","function":"entry"}"#,
        exploit_c_bytes: None,
        timestamp_override: Some(1_763_730_000),
        signing_key_hint: Some(&dev_seed_hex),
    };
    write_pch_v2_bundle(&spec, &pch_path).map_err(std::io::Error::other)?;

    let output = Command::new(bin_path())
        .arg(&pch_path)
        .arg("--allow-dev-key")
        .output()?;
    assert_eq!(output.status.code(), Some(0));

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("WARNING") && stderr.contains("PUBLIC development key"),
        "expected loud stderr warning for --allow-dev-key, got: {stderr}"
    );
    Ok(())
}

#[test]
fn test_signed_pch_v3_is_rejected_fail_closed() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("reject_v3")?;
    let sk = SigningKey::from_bytes(&[0x77u8; 32]);
    let vk = sk.verifying_key();
    let pk_hex = hex::encode(vk.to_bytes());

    let v3_path = dir.path().join("forged_v3.pch");
    write_signed_pch_v3(&v3_path, &sk)?;

    // Library API rejects signed v3.
    assert!(
        verify_one_pch(&v3_path, &vk).is_err(),
        "verify_one_pch must reject .pch v3 even with valid Ed25519 signature"
    );

    // CLI binary rejects signed v3 with exit code 20.
    let output = Command::new(bin_path())
        .arg(&v3_path)
        .arg("--key")
        .arg(&pk_hex)
        .output()?;
    assert_eq!(
        output.status.code(),
        Some(i32::from(EXIT_VERIFICATION_FAILED)),
        "CLI must fail closed on .pch v3"
    );
    Ok(())
}

#[test]
fn test_missing_tampered_or_stripped_tar_artifacts_fail_closed(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("tar_hardening")?;
    let sk = SigningKey::from_bytes(&[0x99u8; 32]);
    let vk = sk.verifying_key();
    let pk_hex = hex::encode(vk.to_bytes());

    let ll = b"define i32 @f(i32 %x) { ret i32 %x }";
    let smt = b"(declare-const x Int)\n(assert false)\n(check-sat)";
    let results = br#"{"target":"net.c","function":"f","verdict":"proved"}"#;
    let exploit = b"int main(void) { return 42; }\n";

    let proved = CraftedArtifacts {
        verdict: PchVerdict::Proved,
        ll,
        smt,
        results,
        exploit: None,
    };
    let refuted = CraftedArtifacts {
        verdict: PchVerdict::Refuted,
        ll,
        smt,
        results,
        exploit: Some(exploit),
    };

    // 1. Missing target.ll
    let missing_ll = dir.path().join("missing_ll.pch");
    write_crafted_pch_v2(
        &missing_ll,
        &sk,
        &proved,
        Some(&[("smt_trace.smt2", smt), ("results.json", results)]),
    )?;

    // 2. Missing smt_trace.smt2
    let missing_smt = dir.path().join("missing_smt.pch");
    write_crafted_pch_v2(
        &missing_smt,
        &sk,
        &proved,
        Some(&[("target.ll", ll), ("results.json", results)]),
    )?;

    // 3. Missing results.json
    let missing_results = dir.path().join("missing_results.pch");
    write_crafted_pch_v2(
        &missing_results,
        &sk,
        &proved,
        Some(&[("target.ll", ll), ("smt_trace.smt2", smt)]),
    )?;

    // 4. Missing exploit.c when header.exploit_sha256 != 0
    let missing_exploit = dir.path().join("missing_exploit.pch");
    write_crafted_pch_v2(
        &missing_exploit,
        &sk,
        &refuted,
        Some(&[
            ("target.ll", ll),
            ("smt_trace.smt2", smt),
            ("results.json", results),
        ]),
    )?;

    // 5. Tampered target.ll
    let tampered_ll = dir.path().join("tampered_ll.pch");
    write_crafted_pch_v2(
        &tampered_ll,
        &sk,
        &proved,
        Some(&[
            ("target.ll", b"define i32 @f(i32 %x) { ret i32 0 }"),
            ("smt_trace.smt2", smt),
            ("results.json", results),
        ]),
    )?;

    // 6. Tampered exploit.c
    let tampered_exploit = dir.path().join("tampered_exploit.pch");
    write_crafted_pch_v2(
        &tampered_exploit,
        &sk,
        &refuted,
        Some(&[
            ("target.ll", ll),
            ("smt_trace.smt2", smt),
            ("results.json", results),
            ("exploit.c", b"int main(void) { return 0; }\n"),
        ]),
    )?;

    // 7. Stripped tar trailer (256-byte header-only) with non-zero digests
    let stripped_trailer = dir.path().join("stripped_trailer.pch");
    write_crafted_pch_v2(&stripped_trailer, &sk, &proved, None)?;

    // 8. Duplicate tar entry shadowing attempt
    let duplicate_entry = dir.path().join("duplicate_entry.pch");
    write_crafted_pch_v2(
        &duplicate_entry,
        &sk,
        &proved,
        Some(&[
            ("target.ll", ll),
            ("target.ll", ll),
            ("smt_trace.smt2", smt),
            ("results.json", results),
        ]),
    )?;

    for (label, path) in [
        ("missing_ll", &missing_ll),
        ("missing_smt", &missing_smt),
        ("missing_results", &missing_results),
        ("missing_exploit", &missing_exploit),
        ("tampered_ll", &tampered_ll),
        ("tampered_exploit", &tampered_exploit),
        ("stripped_trailer", &stripped_trailer),
        ("duplicate_entry", &duplicate_entry),
    ] {
        assert!(
            verify_one_pch(path, &vk).is_err(),
            "library verify_one_pch must fail closed on {label}"
        );
        let out = Command::new(bin_path())
            .arg(path)
            .arg("--key")
            .arg(&pk_hex)
            .output()?;
        assert_eq!(
            out.status.code(),
            Some(i32::from(EXIT_VERIFICATION_FAILED)),
            "CLI must fail closed with exit 20 on {label}"
        );
    }

    Ok(())
}
