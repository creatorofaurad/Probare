//! Standalone offline cryptographic verifier library for Probare `.pch` v2 certificates.
//!
//! Zero solver dependencies, zero network access, `< 10 ms` execution.
//! Validates the 256-byte `LPCH` v2 header Ed25519 signature over `bytes[0..192]`
//! and enforces fail-closed SHA-256 verification across every committed artifact
//! inside the trailing `tar.gz` payload.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use probare_core::pch::{
    decode_hex_32, parse_ed25519_key_text, ParsedEd25519Key, PchHeaderV2, PchVerdict,
    DEFAULT_DEV_SIGNING_SEED,
};
use probare_core::sha256::sha256;
use tar::Archive;

/// Process exit code returned whenever certificate or key verification fails closed.
pub const EXIT_VERIFICATION_FAILED: u8 = 20;

/// Options controlling `.pch` v2 verifying key resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyOptions {
    /// Explicit Ed25519 verifying key path (`.pub` / `.pem`) or 64-character hex public key.
    pub key: Option<String>,
    /// Explicitly opt in to verifying with the public development key (`DEFAULT_DEV_SIGNING_SEED`)
    /// when `key` is `None`. Disabled by default; never silently enabled.
    pub allow_dev_key: bool,
}

fn extract_json_field(json_str: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json_str.find(&needle)?;
    let rest = &json_str[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut esc = false;
    for c in after.chars() {
        if esc {
            out.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

/// Resolves the Ed25519 [`VerifyingKey`] from [`VerifyOptions`].
///
/// Fails closed when `options.key` is `None` unless `options.allow_dev_key` is
/// explicitly `true`, in which case a loud warning is printed to `stderr` and
/// the public key derived from [`DEFAULT_DEV_SIGNING_SEED`] is returned.
pub fn load_verifying_key(options: &VerifyOptions) -> Result<VerifyingKey, String> {
    match options.key.as_deref() {
        None => {
            if options.allow_dev_key {
                eprintln!(
                    "WARNING: verifying with PUBLIC development key (--allow-dev-key); NOT FOR PRODUCTION USE"
                );
                return Ok(SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED).verifying_key());
            }
            Err(
                "missing required --key <pubkey> (pass --key <file|hex>, or explicitly opt in with --allow-dev-key for development builds)"
                    .to_string(),
            )
        }
        Some(raw) => {
            let arg = raw.trim();
            if arg.is_empty() {
                return Err("empty value supplied for --key".to_string());
            }
            let path = Path::new(arg);
            if path.is_file() {
                let content = fs::read_to_string(path)
                    .map_err(|e| format!("failed reading '{}': {e}", path.display()))?;
                let trimmed = content.trim();
                if !trimmed.contains("-----BEGIN ")
                    && path.extension().and_then(|e| e.to_str()) == Some("pub")
                {
                    if let Some(pk) = decode_hex_32(trimmed) {
                        return VerifyingKey::from_bytes(&pk)
                            .map_err(|e| format!("invalid public key: {e}"));
                    }
                }
                return match parse_ed25519_key_text(trimmed).map_err(|e| e.to_string())? {
                    ParsedEd25519Key::PublicKey(pk) => VerifyingKey::from_bytes(&pk)
                        .map_err(|e| format!("invalid public key: {e}")),
                    ParsedEd25519Key::SecretSeed(seed) => {
                        Ok(SigningKey::from_bytes(&seed).verifying_key())
                    }
                };
            }
            if let Some(pk) = decode_hex_32(arg) {
                return VerifyingKey::from_bytes(&pk)
                    .map_err(|e| format!("invalid hex public key: {e}"));
            }
            match parse_ed25519_key_text(arg).map_err(|e| e.to_string())? {
                ParsedEd25519Key::PublicKey(pk) => {
                    VerifyingKey::from_bytes(&pk).map_err(|e| format!("invalid public key: {e}"))
                }
                ParsedEd25519Key::SecretSeed(seed) => {
                    Ok(SigningKey::from_bytes(&seed).verifying_key())
                }
            }
        }
    }
}

/// Verifies a single `.pch` v2 certificate on disk and returns its validated [`PchVerdict`].
///
/// Enforces fail-closed validation:
/// - Rejects any non-v2 header (including `.pch` v3).
/// - Verifies the Ed25519 signature over `bytes[0..192]`.
/// - Rejects header-only `.pch` v2 files (`len == 256`) if any artifact digest is non-zero.
/// - Requires all three mandatory `tar.gz` artifacts (`target.ll`, `smt_trace.smt2`,
///   `results.json`) plus `exploit.c` whenever `exploit_sha256` is non-zero, matching every
///   SHA-256 digest committed in the signed header.
pub fn verify_one_pch(pch_path: &Path, verifying_key: &VerifyingKey) -> Result<PchVerdict, String> {
    let raw =
        fs::read(pch_path).map_err(|e| format!("failed reading '{}': {e}", pch_path.display()))?;

    let header = PchHeaderV2::parse_from_bytes(&raw).map_err(|e| e.to_string())?;
    let verdict = header.verdict_enum().map_err(|e| e.to_string())?;
    let bug = header.bug_type_enum().map_err(|e| e.to_string())?;

    let sig = Signature::from_bytes(&header.signature);
    verifying_key
        .verify(&raw[..PchHeaderV2::SIGNED_LEN], &sig)
        .map_err(|e| format!("Ed25519 signature invalid: {e}"))?;

    let mut target = pch_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut function = "unknown".to_string();

    if raw.len() == PchHeaderV2::SIZE {
        if header.ll_sha256 != [0u8; 32]
            || header.smt_sha256 != [0u8; 32]
            || header.results_sha256 != [0u8; 32]
            || header.exploit_sha256 != [0u8; 32]
        {
            return Err("missing tar.gz artifact payload for non-zero header digest".to_string());
        }
    } else {
        let mut archive = Archive::new(GzDecoder::new(&raw[PchHeaderV2::SIZE..]));
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        {
            let entries = archive
                .entries()
                .map_err(|e| format!("corrupted tar.gz trailer: {e}"))?;
            for entry_res in entries {
                let mut entry = entry_res.map_err(|e| format!("bad tar entry: {e}"))?;
                let name = entry
                    .path()
                    .map_err(|e| format!("bad entry path: {e}"))?
                    .to_string_lossy()
                    .into_owned();
                let mut data = Vec::new();
                entry
                    .read_to_end(&mut data)
                    .map_err(|e| format!("read '{name}' failed: {e}"))?;
                if files.insert(name.clone(), data).is_some() {
                    return Err(format!("duplicate tar entry '{name}' in .pch archive"));
                }
            }
        }
        let mut gz = archive.into_inner();
        let mut drain = Vec::new();
        gz.read_to_end(&mut drain)
            .map_err(|e| format!("corrupted gzip trailer: {e}"))?;

        for (name, expected) in [
            ("target.ll", &header.ll_sha256),
            ("smt_trace.smt2", &header.smt_sha256),
            ("results.json", &header.results_sha256),
        ] {
            let Some(bytes) = files.get(name) else {
                return Err(format!(
                    "missing required artifact '{name}' in .pch tar.gz payload"
                ));
            };
            let actual = sha256(bytes);
            if &actual != expected {
                return Err(format!(
                    "SHA-256 mismatch for attached '{name}': expected {}, got {}",
                    hex::encode(expected),
                    hex::encode(actual)
                ));
            }
        }

        if header.exploit_sha256 != [0u8; 32] {
            let Some(exp_bytes) = files.get("exploit.c") else {
                return Err("missing attached 'exploit.c' required by header digest".to_string());
            };
            let actual = sha256(exp_bytes);
            if actual != header.exploit_sha256 {
                return Err(format!(
                    "SHA-256 mismatch for attached 'exploit.c': expected {}, got {}",
                    hex::encode(header.exploit_sha256),
                    hex::encode(actual)
                ));
            }
        }

        if let Some(res) = files.get("results.json") {
            let s = String::from_utf8_lossy(res);
            if let Some(t) = extract_json_field(&s, "target") {
                target = t;
            }
            if let Some(f) = extract_json_field(&s, "function") {
                function = f;
            }
        }
    }

    println!("✓ VERIFIED ({})", pch_path.display());
    println!("  Target:    {target}");
    println!("  Function:  {function}");
    println!("  Verdict:   {verdict}");
    println!("  Bug:       {bug} (line {})", header.line);
    println!(
        "  Solvers:   {} + {}",
        header.solver1_str(),
        header.solver2_str()
    );
    println!("  K:         {}", header.k_bound);
    println!("  Timestamp: {}", header.timestamp);
    println!("  Signature: Ed25519 VALID");

    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer;
    use probare_core::pch::PchBugType;

    #[test]
    fn test_load_verifying_key_fails_closed_without_key() {
        let opts = VerifyOptions::default();
        let err = load_verifying_key(&opts);
        assert!(
            err.is_err(),
            "load_verifying_key must fail closed when --key and --allow-dev-key are omitted"
        );
    }

    #[test]
    fn test_load_verifying_key_rejects_empty_key_even_with_allow_dev_key() {
        let opts = VerifyOptions {
            key: Some("   ".to_string()),
            allow_dev_key: true,
        };
        assert!(load_verifying_key(&opts).is_err());
    }

    #[test]
    fn test_load_verifying_key_accepts_explicit_hex_pubkey() -> Result<(), String> {
        let sk = SigningKey::from_bytes(&[0x42u8; 32]);
        let expected_vk = sk.verifying_key();
        let opts = VerifyOptions {
            key: Some(hex::encode(expected_vk.to_bytes())),
            allow_dev_key: false,
        };
        let vk = load_verifying_key(&opts)?;
        assert_eq!(vk.to_bytes(), expected_vk.to_bytes());
        Ok(())
    }

    #[test]
    fn test_load_verifying_key_allows_dev_key_only_when_explicitly_enabled() -> Result<(), String> {
        let opts = VerifyOptions {
            key: None,
            allow_dev_key: true,
        };
        let vk = load_verifying_key(&opts)?;
        let expected = SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED).verifying_key();
        assert_eq!(vk.to_bytes(), expected.to_bytes());
        Ok(())
    }

    #[test]
    fn test_standalone_header_only_zero_digests_and_tampered(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let sk = SigningKey::from_bytes(&[0x11u8; 32]);
        let vk = sk.verifying_key();

        let mut hdr = PchHeaderV2 {
            verdict: PchVerdict::Proved as u8,
            bug_type: PchBugType::None.to_field_bytes(),
            k_bound: 16,
            timestamp: 1_763_730_000,
            ..PchHeaderV2::default()
        };
        let unsigned = hdr.to_bytes();
        hdr.signature = sk.sign(&unsigned[..PchHeaderV2::SIGNED_LEN]).to_bytes();

        let dir = std::env::temp_dir().join(format!("pverify_unit_{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let good_pch = dir.join("proved_target.pch");
        fs::write(&good_pch, hdr.to_bytes())?;

        let v = verify_one_pch(&good_pch, &vk)?;
        assert_eq!(v, PchVerdict::Proved);

        let bad_pch = dir.join("tampered_target.pch");
        let mut tampered = hdr.to_bytes();
        tampered[18] ^= 0x01;
        fs::write(&bad_pch, tampered)?;
        assert!(verify_one_pch(&bad_pch, &vk).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
