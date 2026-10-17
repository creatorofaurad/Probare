//! Proof-Carrying Hardware (PCH) Cryptographic Exporter & Verifier.
//!
//! Bundles formal verification evidence (`target.ll`, `smt_trace.smt2`, `results.json`),
//! computes a deterministic SHA-256 digest, cryptographically signs the digest using Ed25519,
//! and packages the bundle into an immutable `.pch` (gzipped tarball) artifact.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Context, Result};
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, Builder, Header};

/// Standard artifact filenames expected in an evidence directory.
pub const ARTIFACT_FILES: &[&str] = &["target.ll", "smt_trace.smt2", "results.json"];

/// Development Ed25519 seed for reproducible dev signing.
pub const DEV_ED25519_SEED: [u8; 32] = [
    0x42, 0x13, 0x37, 0x00, 0x5a, 0x69, 0x67, 0x5f, 0x50, 0x72, 0x6f, 0x62, 0x61, 0x72, 0x65,
    0x5f, 0x53, 0x69, 0x6c, 0x69, 0x63, 0x6f, 0x6e, 0x5f, 0x53, 0x65, 0x61, 0x6c, 0x5f, 0x4b,
    0x65, 0x79,
];

/// Manifest embedded inside the `.pch` archive.
#[derive(Debug, Serialize, Deserialize)]
pub struct PchManifest {
    /// Format version.
    pub version: u32,
    /// Spec version.
    pub spec_version: String,
    /// Files included in hash computation in deterministic order.
    pub files: Vec<String>,
    /// Combined SHA-256 digest (hex-encoded) over file bytes.
    pub sha256_hash: String,
    /// Hex-encoded Ed25519 signature over the SHA-256 digest bytes.
    pub signature_hex: String,
    /// Hex-encoded Ed25519 verifying (public) key.
    pub public_key_hex: String,
}

/// Generates an immutable `.pch` artifact from the specified directory.
///
/// 1. Reads raw bytes of verification artifacts (`target.ll`, `smt_trace.smt2`, `results.json`).
/// 2. Hashes them in deterministic order with SHA-256.
/// 3. Signs the hash with an Ed25519 keypair.
/// 4. Bundles the files and a `manifest.json` into a `.tar.gz` (`.pch`).
pub fn generate_pch(dir: &Path, output_pch: &Path) -> Result<()> {
    if !dir.is_dir() {
        bail!("evidence target directory '{}' does not exist", dir.display());
    }

    let mut hasher = Sha256::new();
    let mut file_payloads: Vec<(String, Vec<u8>)> = Vec::new();

    // Deterministic traversal over artifact files
    for &filename in ARTIFACT_FILES {
        let file_path = dir.join(filename);
        if !file_path.exists() {
            bail!(
                "missing required evidence artifact '{}' in {}",
                filename,
                dir.display()
            );
        }
        let content = fs::read(&file_path)
            .with_context(|| format!("failed to read '{}'", file_path.display()))?;

        // Domain separation per file: filename bytes + length + content
        hasher.update(filename.as_bytes());
        hasher.update(&(content.len() as u64).to_le_bytes());
        hasher.update(&content);

        file_payloads.push((filename.to_string(), content));
    }

    let hash_result = hasher.finalize();
    let hash_hex = hex::encode(hash_result);

    // Cryptographic Ed25519 Signature
    let signing_key = SigningKey::from_bytes(&DEV_ED25519_SEED);
    let verifying_key = signing_key.verifying_key();
    let signature = signing_key.sign(&hash_result);

    let manifest = PchManifest {
        version: 1,
        spec_version: probare_core::SPEC_VERSION.to_string(),
        files: ARTIFACT_FILES.iter().map(|s| s.to_string()).collect(),
        sha256_hash: hash_hex,
        signature_hex: hex::encode(signature.to_bytes()),
        public_key_hex: hex::encode(verifying_key.to_bytes()),
    };

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .context("failed to serialize PCH manifest JSON")?;

    // Create compressed tarball
    if let Some(parent) = output_pch.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output directory '{}'", parent.display()))?;
    }

    let pch_file = File::create(output_pch)
        .with_context(|| format!("failed to create PCH file '{}'", output_pch.display()))?;
    let enc = GzEncoder::new(pch_file, Compression::best());
    let mut tar_builder = Builder::new(enc);

    // Add manifest.json
    let mut header = Header::new_gnu();
    header.set_size(manifest_json.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar_builder
        .append_data(&mut header, "manifest.json", &manifest_json[..])
        .context("failed to append manifest.json to PCH archive")?;

    // Add artifact files
    for (name, data) in file_payloads {
        let mut h = Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        tar_builder
            .append_data(&mut h, &name, &data[..])
            .with_context(|| format!("failed to append '{name}' to PCH archive"))?;
    }

    tar_builder
        .into_inner()
        .and_then(|gz| gz.finish())
        .context("failed to finalize gzipped PCH archive")?;

    Ok(())
}

/// Verifies a `.pch` artifact:
///
/// 1. Unpacks the gzipped tarball in-memory.
/// 2. Locates and parses `manifest.json`.
/// 3. Verifies the Ed25519 public key and signature against the manifest SHA-256 digest.
/// 4. Recomputes the SHA-256 digest across `target.ll`, `smt_trace.smt2`, and `results.json`.
/// 5. Confirms that the computed digest matches the manifest digest.
pub fn verify_pch(pch_path: &Path) -> Result<bool> {
    if !pch_path.exists() {
        bail!("PCH artifact '{}' not found", pch_path.display());
    }

    let file = File::open(pch_path)
        .with_context(|| format!("failed to open PCH file '{}'", pch_path.display()))?;
    let gz = GzDecoder::new(file);
    let mut archive = Archive::new(gz);

    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut files_map: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();

    for entry_res in archive.entries().context("corrupted tar entries")? {
        let mut entry = entry_res.context("failed to read tar entry")?;
        let path = entry.path().context("failed to parse tar entry path")?.to_path_buf();
        let path_str = path.to_string_lossy().to_string();

        let mut data = Vec::new();
        entry.read_to_end(&mut data).with_context(|| format!("failed reading entry '{path_str}'"))?;

        if path_str == "manifest.json" {
            manifest_bytes = Some(data);
        } else {
            files_map.insert(path_str, data);
        }
    }

    let manifest_raw = manifest_bytes.ok_or_else(|| anyhow::anyhow!("missing 'manifest.json' in PCH archive"))?;
    let manifest: PchManifest = serde_json::from_slice(&manifest_raw)
        .context("invalid PCH manifest schema")?;

    // 1. Validate Public Key and Signature
    let pubkey_bytes: [u8; 32] = hex::decode(&manifest.public_key_hex)
        .context("invalid hex in public_key_hex")?
        .try_into()
        .map_err(|_| anyhow::anyhow!("public key must be 32 bytes"))?;

    let sig_bytes: [u8; 64] = hex::decode(&manifest.signature_hex)
        .context("invalid hex in signature_hex")?
        .try_into()
        .map_err(|_| anyhow::anyhow!("signature must be 64 bytes"))?;

    let verifying_key = VerifyingKey::from_bytes(&pubkey_bytes)
        .map_err(|e| anyhow::anyhow!("invalid Ed25519 verifying key: {e}"))?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_bytes);

    let expected_hash_bytes = hex::decode(&manifest.sha256_hash)
        .context("invalid hex in sha256_hash")?;

    if verifying_key.verify(&expected_hash_bytes, &signature).is_err() {
        eprintln!("PCH Verification Error: Ed25519 signature verification failed!");
        return Ok(false);
    }

    // 2. Recompute SHA-256 Digest over files in manifest order
    let mut hasher = Sha256::new();
    for filename in &manifest.files {
        let content = match files_map.get(filename) {
            Some(c) => c,
            None => {
                eprintln!("PCH Verification Error: missing file '{filename}' in archive!");
                return Ok(false);
            }
        };
        hasher.update(filename.as_bytes());
        hasher.update(&(content.len() as u64).to_le_bytes());
        hasher.update(content);
    }

    let computed_hash = hasher.finalize();
    if computed_hash.as_slice() != expected_hash_bytes.as_slice() {
        eprintln!(
            "PCH Verification Error: SHA-256 mismatch! Expected {}, got {}",
            manifest.sha256_hash,
            hex::encode(computed_hash)
        );
        return Ok(false);
    }

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pch_export_and_verification_roundtrip() {
        let temp_dir = std::env::temp_dir().join(format!("pch_test_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&temp_dir).unwrap();

        let ll_path = temp_dir.join("target.ll");
        let smt_path = temp_dir.join("smt_trace.smt2");
        let res_path = temp_dir.join("results.json");

        fs::write(&ll_path, "define void @kernel() { ret void }").unwrap();
        fs::write(&smt_path, "(assert true)\n(check-sat)").unwrap();
        fs::write(&res_path, r#"{"outcome": "proved"}"#).unwrap();

        let pch_file = temp_dir.join("artifact.pch");

        generate_pch(&temp_dir, &pch_file).expect("PCH export failed");
        assert!(pch_file.exists());

        let valid = verify_pch(&pch_file).expect("PCH verification error");
        assert!(valid, "PCH must be cryptographically valid");

        // Clean up
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
