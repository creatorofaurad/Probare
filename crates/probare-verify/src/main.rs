//! Standalone offline cryptographic verifier for Probare `.pch` v2 certificates.
//!
//! Zero solver dependencies, zero network access, `< 10 ms` execution.
//! Validates the 256-byte `LPCH` v2 header Ed25519 signature over `bytes[0..192]`
//! and recomputes SHA-256 digests across any attached `tar.gz` files.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use probare_core::pch::{
    decode_hex_32, parse_ed25519_key_text, ParsedEd25519Key, PchHeaderV2, PchVerdict,
    DEFAULT_DEV_SIGNING_SEED,
};
use sha2::{Digest, Sha256};
use tar::Archive;

const EXIT_VERIFICATION_FAILED: u8 = 20;

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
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

fn load_verifying_key(key_arg: Option<&str>) -> Result<VerifyingKey, String> {
    let Some(arg) = key_arg.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED).verifying_key());
    };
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
            ParsedEd25519Key::PublicKey(pk) => {
                VerifyingKey::from_bytes(&pk).map_err(|e| format!("invalid public key: {e}"))
            }
            ParsedEd25519Key::SecretSeed(seed) => Ok(SigningKey::from_bytes(&seed).verifying_key()),
        };
    }
    if let Some(pk) = decode_hex_32(arg) {
        return VerifyingKey::from_bytes(&pk).map_err(|e| format!("invalid hex public key: {e}"));
    }
    match parse_ed25519_key_text(arg).map_err(|e| e.to_string())? {
        ParsedEd25519Key::PublicKey(pk) => {
            VerifyingKey::from_bytes(&pk).map_err(|e| format!("invalid public key: {e}"))
        }
        ParsedEd25519Key::SecretSeed(seed) => Ok(SigningKey::from_bytes(&seed).verifying_key()),
    }
}

/// Verifies a single `.pch` v2 (256B) or Ed25519-signed `.pch` v3 (512B) certificate
/// and returns its validated [`PchVerdict`].
pub fn verify_one_pch(pch_path: &Path, verifying_key: &VerifyingKey) -> Result<PchVerdict, String> {
    let raw =
        fs::read(pch_path).map_err(|e| format!("failed reading '{}': {e}", pch_path.display()))?;

    // Handle 512-byte signed Vector B `.pch` v3 certificates (`LPCHv3\0\0` + Ed25519 over 0..448).
    if raw.len() >= 512 && &raw[0..8] == b"LPCHv3\0\0" {
        let version = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        if version != 3 {
            return Err(format!("unsupported .pch v3 version {version}"));
        }
        let mut sig_bytes = [0u8; 64];
        sig_bytes.copy_from_slice(&raw[448..512]);
        let sig = Signature::from_bytes(&sig_bytes);
        verifying_key
            .verify(&raw[..448], &sig)
            .map_err(|e| format!("Ed25519 .pch v3 signature invalid: {e}"))?;
        let isa_ver = u32::from_le_bytes([raw[44], raw[45], raw[46], raw[47]]);
        println!("✓ VERIFIED (.pch v3) ({})", pch_path.display());
        println!("  Version:   3 (512-byte Vector B header)");
        println!("  ISA Spec:  v{isa_ver}");
        println!("  Chain SHA: {}", hex::encode(&raw[12..44]));
        println!("  PolicySHA: {}", hex::encode(&raw[48..80]));
        println!("  Signature: Ed25519 VALID (bytes 0..448)");
        return Ok(PchVerdict::Proved);
    }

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

    if raw.len() > PchHeaderV2::SIZE {
        let mut archive = Archive::new(GzDecoder::new(&raw[PchHeaderV2::SIZE..]));
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for entry_res in archive
            .entries()
            .map_err(|e| format!("corrupted tar.gz trailer: {e}"))?
        {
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
            files.insert(name, data);
        }

        for (name, expected) in [
            ("target.ll", &header.ll_sha256),
            ("smt_trace.smt2", &header.smt_sha256),
            ("results.json", &header.results_sha256),
        ] {
            if let Some(bytes) = files.get(name) {
                if &sha256_bytes(bytes) != expected {
                    return Err(format!("SHA-256 mismatch for attached '{name}'"));
                }
            }
        }
        if header.exploit_sha256 != [0u8; 32] {
            let Some(exp_bytes) = files.get("exploit.c") else {
                return Err("missing attached 'exploit.c' required by header digest".into());
            };
            if sha256_bytes(exp_bytes) != header.exploit_sha256 {
                return Err("SHA-256 mismatch for attached 'exploit.c'".into());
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("usage: probare-verify <file.pch>... [--key <file|hex>]");
        return ExitCode::from(EXIT_VERIFICATION_FAILED);
    }

    let mut pch_files: Vec<PathBuf> = Vec::new();
    let mut key_arg: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-k" | "--key" => {
                if i + 1 >= args.len() {
                    eprintln!("✗ FAILED\n  Reason: missing value for --key");
                    return ExitCode::from(EXIT_VERIFICATION_FAILED);
                }
                key_arg = Some(args[i + 1].clone());
                i += 2;
            }
            arg if arg.starts_with("--key=") => {
                key_arg = Some(arg["--key=".len()..].to_string());
                i += 1;
            }
            other => {
                pch_files.push(PathBuf::from(other));
                i += 1;
            }
        }
    }

    if pch_files.is_empty() {
        eprintln!("✗ FAILED\n  Reason: no .pch files provided");
        return ExitCode::from(EXIT_VERIFICATION_FAILED);
    }

    let verifying_key = match load_verifying_key(key_arg.as_deref()) {
        Ok(vk) => vk,
        Err(e) => {
            println!("✗ FAILED\n  Signature: {e}");
            return ExitCode::from(EXIT_VERIFICATION_FAILED);
        }
    };

    let mut worst_exit: u8 = 0;
    for path in &pch_files {
        match verify_one_pch(path, &verifying_key) {
            Ok(verdict) => {
                let code = verdict.exit_code();
                if code == 10 || (code == 11 && worst_exit == 0) {
                    worst_exit = code;
                }
            }
            Err(reason) => {
                println!("✗ FAILED ({})\n  Signature: {reason}", path.display());
                return ExitCode::from(EXIT_VERIFICATION_FAILED);
            }
        }
    }

    ExitCode::from(worst_exit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer;
    use probare_core::pch::PchBugType;

    #[test]
    fn test_standalone_pch_verify_valid_and_tampered() -> Result<(), Box<dyn std::error::Error>> {
        let sk = SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED);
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

        let dir = std::env::temp_dir().join(format!("pverify_{}", std::process::id()));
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
