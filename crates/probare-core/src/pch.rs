//! Proof-Carrying Hardware (.pch) v2 Specification and Codec.
//!
//! # TCB Delta (v1 -> v2)
//! - **What v2 removes from trust:**
//!   The multi-solver voting consensus is demoted from a soundness carrier to advisory defense-in-depth.
//!   Trust no longer rests on the bug-freedom of 7 independent SMT solver codebases.
//! - **What v2 establishes:**
//!   Trust is transferred entirely to an independent, qualifiable proof checker (<500 lines of C)
//!   validating low-level proof objects (DRAT/LRAT for propositional refutations, Alethe for theory lemmas).
//! - **What remains in the TCB (until Phase 3/4):**
//!   1. The front-end IR->QF_ABV encoding semantics in Probare.
//!   2. The bit-blaster / CNF translation logic.
//!   3. The CPU hardware and the operating substrate.

use std::fmt;

/// 4-byte Magic Identifier: "LPCH" (Leibniz Proof-Carrying Hardware).
pub const PCH_MAGIC: [u8; 4] = *b"LPCH";

/// Specification Version 2.
pub const PCH_VERSION_2: u16 = 0x0002;

/// Known ISA Targets.
pub mod isa {
    /// Intel AVX-512 EVEX Target.
    pub const AVX512_EVEX: u16 = 0x0512;
    /// Intel/AMD AVX2 VEX Target.
    pub const AVX2_VEX: u16    = 0x0256;
    /// ARM SVE2 Target.
    pub const ARM_SVE2: u16    = 0x5002;
    /// RISC-V Vector Target.
    pub const RISCV_VECTOR: u16= 0x7001;
}

/// Known Proof Formats.
///
/// NOTE: `proof_kind = None` is strictly invalid in v2 policy.
/// Proof emission is mandatory for certificate generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ProofKind {
    /// Linear Resolution Asymmetric Tautology (SAT / Bit-Blasting engine refutation).
    Lrat = 0x01,
    /// DRAT format (Deletion-extended Resolution Asymmetric Tautology).
    Drat = 0x02,
    /// Alethe proof format (CVC5 / veriT SMT higher-order theory lemmas).
    Alethe = 0x03,
}

impl TryFrom<u8> for ProofKind {
    type Error = PchError;

    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0x01 => Ok(ProofKind::Lrat),
            0x02 => Ok(ProofKind::Drat),
            0x03 => Ok(ProofKind::Alethe),
            _ => Err(PchError::UnknownProofKind(v)),
        }
    }
}

/// Packaging Format for the Proof Object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ProofPackaging {
    /// Proof stored as a detached sidecar file (`<binary>.pchs`).
    Sidecar = 0x01,
    /// Proof embedded in an ELF section (`.probare_proof`).
    ElfSection = 0x02,
}

impl TryFrom<u8> for ProofPackaging {
    type Error = PchError;

    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0x01 => Ok(ProofPackaging::Sidecar),
            0x02 => Ok(ProofPackaging::ElfSection),
            _ => Err(PchError::UnknownPackaging(v)),
        }
    }
}

/// The Exact 256-byte Canonical On-Disk Proof-Carrying Hardware Header (v2).
/// Strictly aligned to 64-bit boundaries with zero implicit padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PchHeaderV2 {
    /// Magic string "LPCH" [0..4]
    pub magic: [u8; 4],
    /// Header version = 0x0002 [4..6]
    pub version: u16,
    /// Target ISA (e.g. 0x0512 for AVX-512) [6..8]
    pub isa_target: u16,

    /// Minimum version of the independent proof-checker required [8..10]
    pub checker_min_version: u16,
    /// Format of the proof object (LRAT=1, DRAT=2, Alethe=3) [10]
    pub proof_kind: u8,
    /// Packaging method (Sidecar=1, ElfSection=2) [11]
    pub proof_packaging: u8,
    /// Advisory solver voting mask (0x7F = 7 solvers unanimous) [12]
    pub advisory_solver_mask: u8,
    /// Reserved zero-padding for 64-bit alignment [13..16]
    pub reserved_pad: [u8; 3],

    /// SHA-256 Digest of canonical LLVM SSA IR [16..48]
    pub ir_sha256: [u8; 32],
    /// SHA-256 Digest of the emitted executable machine code [48..80]
    pub bin_sha256: [u8; 32],
    /// SHA-256 Digest of the serialized proof object [80..112]
    pub proof_digest: [u8; 32],
    /// SHA-256 Digest of the PC-satisfiability witness (Vacuity Defense, Limitation 7) [112..144]
    pub vacuity_witness_digest: [u8; 32],

    /// Byte offset in the binary/sidecar file where the proof payload starts [144..152]
    pub proof_offset: u64,
    /// Total byte length of the proof payload [152..160]
    pub proof_len: u64,

    /// Compiler / Node Instance Signer Identity [160..168]
    pub signer_id: [u8; 8],
    /// Reserved future expansion block (zeroed) [168..192]
    pub reserved_expansion: [u8; 24],
    /// Ed25519 Cryptographic Signature over all preceding fields (192 bytes) [192..256]
    pub signature: [u8; 64],
}

impl Default for PchHeaderV2 {
    fn default() -> Self {
        Self {
            magic: PCH_MAGIC,
            version: PCH_VERSION_2,
            isa_target: isa::AVX512_EVEX,
            checker_min_version: 1,
            proof_kind: ProofKind::Drat as u8,
            proof_packaging: ProofPackaging::Sidecar as u8,
            advisory_solver_mask: 0x7F,
            reserved_pad: [0u8; 3],
            ir_sha256: [0u8; 32],
            bin_sha256: [0u8; 32],
            proof_digest: [0u8; 32],
            vacuity_witness_digest: [0u8; 32],
            proof_offset: 0,
            proof_len: 0,
            signer_id: [0u8; 8],
            reserved_expansion: [0u8; 24],
            signature: [0u8; 64],
        }
    }
}

/// Errors encountered when decoding or verifying a `.pch` header.
#[derive(Debug, PartialEq, Eq)]
pub enum PchError {
    /// The 4-byte magic did not match "LPCH".
    InvalidMagic([u8; 4]),
    /// The format version is unsupported.
    UnsupportedVersion(u16),
    /// The proof format identifier is unrecognized or rejected (e.g., None).
    UnknownProofKind(u8),
    /// The proof packaging identifier is unrecognized.
    UnknownPackaging(u8),
    /// Cryptographic hash mismatch between header and component payload.
    DigestMismatch {
        /// Expected SHA-256 digest.
        expected: [u8; 32],
        /// Actual computed SHA-256 digest.
        actual: [u8; 32],
    },
    /// The Ed25519 signature over the header failed verification.
    SignatureVerificationFailed,
    /// The input buffer was smaller than the mandatory 256-byte header.
    PayloadTooShort,
    /// Vacuous proof obligation detected.
    VacuousProofObligation,
}

impl fmt::Display for PchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PchError::InvalidMagic(m) => write!(f, "Invalid PCH magic: {:?}", m),
            PchError::UnsupportedVersion(v) => write!(f, "Unsupported PCH version: {}", v),
            PchError::UnknownProofKind(k) => write!(f, "Unknown/rejected proof kind: 0x{:02X}", k),
            PchError::UnknownPackaging(p) => write!(f, "Unknown proof packaging: 0x{:02X}", p),
            PchError::DigestMismatch { .. } => write!(f, "Cryptographic digest mismatch in .pch envelope"),
            PchError::SignatureVerificationFailed => write!(f, "Ed25519 signature verification failed"),
            PchError::PayloadTooShort => write!(f, "Binary stream too short to contain PCH header"),
            PchError::VacuousProofObligation => write!(f, "Vacuous proof obligation detected (PC is unsatisfiable)"),
        }
    }
}

impl std::error::Error for PchError {}

impl PchHeaderV2 {
    /// Exact byte size of the canonical serialized binary header (strictly 256 bytes).
    pub const SIZE: usize = 256;

    /// Parses a raw byte slice into a validated PchHeaderV2 without any unsafe blocks.
    pub fn parse_from_bytes(bytes: &[u8]) -> Result<Self, PchError> {
        if bytes.len() < Self::SIZE {
            return Err(PchError::PayloadTooShort);
        }

        let mut magic = [0u8; 4];
        magic.copy_from_slice(&bytes[0..4]);
        if magic != PCH_MAGIC {
            return Err(PchError::InvalidMagic(magic));
        }

        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != PCH_VERSION_2 {
            return Err(PchError::UnsupportedVersion(version));
        }

        let isa_target = u16::from_le_bytes([bytes[6], bytes[7]]);
        let checker_min_version = u16::from_le_bytes([bytes[8], bytes[10 - 1]]);
        let proof_kind = bytes[10];
        let _ = ProofKind::try_from(proof_kind)?;

        let proof_packaging = bytes[11];
        let _ = ProofPackaging::try_from(proof_packaging)?;

        let advisory_solver_mask = bytes[12];
        let mut reserved_pad = [0u8; 3];
        reserved_pad.copy_from_slice(&bytes[13..16]);

        let mut ir_sha256 = [0u8; 32];
        ir_sha256.copy_from_slice(&bytes[16..48]);

        let mut bin_sha256 = [0u8; 32];
        bin_sha256.copy_from_slice(&bytes[48..80]);

        let mut proof_digest = [0u8; 32];
        proof_digest.copy_from_slice(&bytes[80..112]);

        let mut vacuity_witness_digest = [0u8; 32];
        vacuity_witness_digest.copy_from_slice(&bytes[112..144]);

        let mut poff_bytes = [0u8; 8];
        poff_bytes.copy_from_slice(&bytes[144..152]);
        let proof_offset = u64::from_le_bytes(poff_bytes);

        let mut plen_bytes = [0u8; 8];
        plen_bytes.copy_from_slice(&bytes[152..160]);
        let proof_len = u64::from_le_bytes(plen_bytes);

        let mut signer_id = [0u8; 8];
        signer_id.copy_from_slice(&bytes[160..168]);

        let mut reserved_expansion = [0u8; 24];
        reserved_expansion.copy_from_slice(&bytes[168..192]);

        let mut signature = [0u8; 64];
        signature.copy_from_slice(&bytes[192..256]);

        Ok(Self {
            magic,
            version,
            isa_target,
            checker_min_version,
            proof_kind,
            proof_packaging,
            advisory_solver_mask,
            reserved_pad,
            ir_sha256,
            bin_sha256,
            proof_digest,
            vacuity_witness_digest,
            proof_offset,
            proof_len,
            signer_id,
            reserved_expansion,
            signature,
        })
    }

    /// Serializes the header into an immutable 256-byte array with strict deterministic endianness.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut buf = [0u8; Self::SIZE];
        buf[0..4].copy_from_slice(&self.magic);
        buf[4..6].copy_from_slice(&self.version.to_le_bytes());
        buf[6..8].copy_from_slice(&self.isa_target.to_le_bytes());
        buf[8..10].copy_from_slice(&self.checker_min_version.to_le_bytes());
        buf[10] = self.proof_kind;
        buf[11] = self.proof_packaging;
        buf[12] = self.advisory_solver_mask;
        buf[13..16].copy_from_slice(&self.reserved_pad);
        buf[16..48].copy_from_slice(&self.ir_sha256);
        buf[48..80].copy_from_slice(&self.bin_sha256);
        buf[80..112].copy_from_slice(&self.proof_digest);
        buf[112..144].copy_from_slice(&self.vacuity_witness_digest);
        buf[144..152].copy_from_slice(&self.proof_offset.to_le_bytes());
        buf[152..160].copy_from_slice(&self.proof_len.to_le_bytes());
        buf[160..168].copy_from_slice(&self.signer_id);
        buf[168..192].copy_from_slice(&self.reserved_expansion);
        buf[192..256].copy_from_slice(&self.signature);
        buf
    }
}

/// Offset definitions in bytes for foreign C-ABI parity assertion.
pub mod offsets {
    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 4;
    pub const ISA_TARGET: usize = 6;
    pub const CHECKER_MIN_VERSION: usize = 8;
    pub const PROOF_KIND: usize = 10;
    pub const PROOF_PACKAGING: usize = 11;
    pub const ADVISORY_SOLVER_MASK: usize = 12;
    pub const RESERVED_PAD: usize = 13;
    pub const IR_SHA256: usize = 16;
    pub const BIN_SHA256: usize = 48;
    pub const PROOF_DIGEST: usize = 80;
    pub const VACUITY_WITNESS_DIGEST: usize = 112;
    pub const PROOF_OFFSET: usize = 144;
    pub const PROOF_LEN: usize = 152;
    pub const SIGNER_ID: usize = 160;
    pub const RESERVED_EXPANSION: usize = 168;
    pub const SIGNATURE: usize = 192;
    pub const TOTAL_SIZE: usize = 256;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_header_size_and_roundtrip() {
        assert_eq!(PchHeaderV2::SIZE, 256, "Header must be strictly 256 bytes");

        let mut h = PchHeaderV2::default();
        h.ir_sha256 = [0xAA; 32];
        h.bin_sha256 = [0xBB; 32];
        h.proof_digest = [0xCC; 32];
        h.vacuity_witness_digest = [0xDD; 32];
        h.proof_len = 1048576;
        h.proof_offset = 4096;

        let bytes = h.to_bytes();
        let parsed = PchHeaderV2::parse_from_bytes(&bytes).expect("Roundtrip parse failed");

        assert_eq!(parsed.magic, PCH_MAGIC);
        assert_eq!(parsed.version, PCH_VERSION_2);
        assert_eq!(parsed.ir_sha256, [0xAA; 32]);
        assert_eq!(parsed.bin_sha256, [0xBB; 32]);
        assert_eq!(parsed.proof_digest, [0xCC; 32]);
        assert_eq!(parsed.vacuity_witness_digest, [0xDD; 32]);
        assert_eq!(parsed.proof_len, 1048576);
        assert_eq!(parsed.proof_offset, 4096);
    }
}
