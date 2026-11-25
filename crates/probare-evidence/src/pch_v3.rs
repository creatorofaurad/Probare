//! Proof-Carrying Hardware (`.pch`) v3 512-byte header emission, parsing, and v2 -> v3 upgrade.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use probare_core::pch::{PchHeaderV3, PCH_VERSION_3};

/// Byte offset of the 64-byte Ed25519 signature inside a 512-byte `.pch` v3 header (`448..512`).
pub const PCH_V3_SIGNATURE_OFFSET: usize = 448;

/// Byte length of the Ed25519-signed prefix covering all `.pch` v3 fields (`0..448`).
pub const PCH_V3_SIGNED_LEN: usize = 448;

/// Canonical 512-byte `.pch` v3 header fields for Vector B evidence sealing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PchV3Header {
    /// 8-byte format magic header (`0..8`).
    pub magic: [u8; 8],
    /// Format version (`3`, `8..12` LE).
    pub version: u32,
    /// SHA-256 digest of the composed refinement proof chain (`12..44`).
    pub refinement_chain_hash: [u8; 32],
    /// Monotonically increasing formal ISA specification version (`44..48` LE).
    pub isa_semantics_version: u32,
    /// SHA-256 digest of the declarative policy TOML (`48..80`).
    pub policy_toml_hash: [u8; 32],
    /// SHA-256 digest of the kernel module dependency DAG (`80..112`).
    pub kernel_module_dag_hash: [u8; 32],
    /// SHA-256 digest of incremental verification cache/commit metadata (`112..144`).
    pub incremental_metadata_hash: [u8; 32],
}

impl Default for PchV3Header {
    fn default() -> Self {
        Self {
            magic: *b"LPCHv3\0\0",
            version: u32::from(PCH_VERSION_3),
            refinement_chain_hash: [0u8; 32],
            isa_semantics_version: 1,
            policy_toml_hash: [0u8; 32],
            kernel_module_dag_hash: [0u8; 32],
            incremental_metadata_hash: [0u8; 32],
        }
    }
}

/// Exact serialized byte length of a `.pch` v3 header (`512`).
pub const PCH_V3_HEADER_LEN: usize = 512;

/// Serialize a [`PchV3Header`] into its exact 512-byte little-endian layout.
pub fn emit_header(h: &PchV3Header) -> Vec<u8> {
    let mut b = vec![0u8; PCH_V3_HEADER_LEN];
    b[0..8].copy_from_slice(&h.magic);
    b[8..12].copy_from_slice(&h.version.to_le_bytes());
    b[12..44].copy_from_slice(&h.refinement_chain_hash);
    b[44..48].copy_from_slice(&h.isa_semantics_version.to_le_bytes());
    b[48..80].copy_from_slice(&h.policy_toml_hash);
    b[80..112].copy_from_slice(&h.kernel_module_dag_hash);
    b[112..144].copy_from_slice(&h.incremental_metadata_hash);
    b
}

/// Parse a 512-byte `.pch` v3 header buffer back into a [`PchV3Header`].
pub fn parse_header(b: &[u8]) -> Option<PchV3Header> {
    if b.len() < PCH_V3_HEADER_LEN {
        return None;
    }
    let mut magic = [0u8; 8];
    magic.copy_from_slice(&b[0..8]);
    let rd32 = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let rdh = |o: usize| {
        let mut h = [0u8; 32];
        h.copy_from_slice(&b[o..o + 32]);
        h
    };
    Some(PchV3Header {
        magic,
        version: rd32(8),
        refinement_chain_hash: rdh(12),
        isa_semantics_version: rd32(44),
        policy_toml_hash: rdh(48),
        kernel_module_dag_hash: rdh(80),
        incremental_metadata_hash: rdh(112),
    })
}

/// Upgrade a legacy `.pch` v2 (256-byte) header into a 512-byte `.pch` v3 header,
/// preserving the leading 8-byte magic prefix and sealing the refinement chain & policy hashes.
pub fn upgrade_v2_to_v3(v2: &[u8], chain_hash: [u8; 32], policy_hash: [u8; 32]) -> Vec<u8> {
    let mut h = PchV3Header {
        magic: [0; 8],
        version: 3,
        refinement_chain_hash: chain_hash,
        isa_semantics_version: 1,
        policy_toml_hash: policy_hash,
        kernel_module_dag_hash: [0; 32],
        incremental_metadata_hash: [0; 32],
    };
    if v2.len() >= 8 {
        h.magic.copy_from_slice(&v2[0..8]);
    }
    emit_header(&h)
}

/// Bridges a [`PchV3Header`] into the canonical `probare-core` [`PchHeaderV3`] TCB representation.
pub fn to_core_v3(h: &PchV3Header) -> PchHeaderV3 {
    PchHeaderV3 {
        refinement_chain_sha256: h.refinement_chain_hash,
        policy_toml_sha256: h.policy_toml_hash,
        kernel_module_graph_sha256: h.kernel_module_dag_hash,
        isa_semantics_version: h.isa_semantics_version,
        ..PchHeaderV3::default()
    }
}

/// Emits a 512-byte `.pch` v3 header cryptographically sealed with an Ed25519 signature
/// over all header fields (`bytes[0..448]`) written into `bytes[448..512]`.
pub fn emit_signed_header(h: &PchV3Header, signing_seed: &[u8; 32]) -> Vec<u8> {
    let mut b = emit_header(h);
    let sk = SigningKey::from_bytes(signing_seed);
    let sig = sk.sign(&b[..PCH_V3_SIGNED_LEN]).to_bytes();
    b[PCH_V3_SIGNATURE_OFFSET..PCH_V3_HEADER_LEN].copy_from_slice(&sig);
    b
}

/// Verifies the Ed25519 signature over `bytes[0..448]` of a 512-byte signed `.pch` v3 header
/// and returns the authenticated [`PchV3Header`].
pub fn verify_signed_header(
    bytes: &[u8],
    verifying_key_bytes: &[u8; 32],
) -> Result<PchV3Header, String> {
    if bytes.len() != PCH_V3_HEADER_LEN {
        return Err(format!(
            "invalid .pch v3 header length: {} != {PCH_V3_HEADER_LEN}",
            bytes.len()
        ));
    }
    let vk = VerifyingKey::from_bytes(verifying_key_bytes)
        .map_err(|e| format!("invalid Ed25519 verifying key: {e}"))?;
    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(&bytes[PCH_V3_SIGNATURE_OFFSET..PCH_V3_HEADER_LEN]);
    let sig = Signature::from_bytes(&sig_arr);
    vk.verify(&bytes[..PCH_V3_SIGNED_LEN], &sig)
        .map_err(|e| format!("Ed25519 .pch v3 signature invalid: {e}"))?;
    let hdr = parse_header(bytes)
        .ok_or_else(|| "failed to parse verified .pch v3 header".to_string())?;
    if hdr.version != u32::from(PCH_VERSION_3) {
        return Err(format!(
            "invalid .pch v3 version field: {} != {PCH_VERSION_3}",
            hdr.version
        ));
    }
    Ok(hdr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pch_v3_roundtrip_and_upgrade() {
        let chain = probare_core::sha256(b"chain");
        let pol = probare_core::sha256(b"policy");
        let dag = probare_core::sha256(b"dag");
        let inc = probare_core::sha256(b"inc");
        let hdr = PchV3Header {
            magic: *b"LPCHv3\0\0",
            version: 3,
            refinement_chain_hash: chain,
            isa_semantics_version: 2,
            policy_toml_hash: pol,
            kernel_module_dag_hash: dag,
            incremental_metadata_hash: inc,
        };
        let bytes = emit_header(&hdr);
        assert_eq!(bytes.len(), 512);
        let parsed = parse_header(&bytes);
        assert_eq!(parsed, Some(hdr.clone()));

        let core_v3 = to_core_v3(&hdr);
        assert_eq!(core_v3.refinement_chain_sha256, chain);
        assert_eq!(core_v3.policy_toml_sha256, pol);

        let mut v2 = vec![0u8; 256];
        v2[0..4].copy_from_slice(b"LPCH");
        v2[4] = 2;
        let upgraded = upgrade_v2_to_v3(&v2, chain, pol);
        assert_eq!(upgraded.len(), 512);
        let up_hdr = parse_header(&upgraded);
        assert!(up_hdr.is_some());
        if let Some(u) = up_hdr {
            assert_eq!(&u.magic[0..4], b"LPCH");
            assert_eq!(u.version, 3);
            assert_eq!(u.refinement_chain_hash, chain);
            assert_eq!(u.policy_toml_hash, pol);
        }
    }
}
