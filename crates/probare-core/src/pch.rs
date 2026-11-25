//! Proof-Carrying Hardware (`.pch` v2) 256-Byte Binary Header Specification and Codec.
//!
//! Canonical 256-byte `LPCH` v2 layout shared across `probare-core`,
//! `probare-evidence`, `probare-cli`, `probare-fuzz`, and `probare-verify`:
//! - `[0..4]`   : `magic` (`"LPCH"`)
//! - `[4]`      : `version` (`2`)
//! - `[5]`      : `verdict` (`0 = PROVED`, `1 = REFUTED`, `2 = UNKNOWN`)
//! - `[6..14]`  : `bug_type` (`PchBugType` discriminant + ASCII tag)
//! - `[14..18]` : `line` (`u32` LE, `0` if unknown)
//! - `[18..22]` : `k_bound` (`u32` LE)
//! - `[22..38]` : `solver1` (`[u8; 16]` null-padded ASCII, e.g. `"z3-5.1.0"`)
//! - `[38..54]` : `solver2` (`[u8; 16]` null-padded ASCII, e.g. `"cvc5-1.4.2"`)
//! - `[54..86]` : `ll_sha256` (`[u8; 32]`)
//! - `[86..118]`: `smt_sha256` (`[u8; 32]`)
//! - `[118..150]`: `results_sha256` (`[u8; 32]`)
//! - `[150..182]`: `exploit_sha256` (`[u8; 32]`, `[0; 32]` when `PROVED`)
//! - `[182..190]`: `timestamp` (`u64` LE, Unix seconds)
//! - `[190..192]`: `reserved` (`[u8; 2]`, zeroed)
//! - `[192..256]`: `signature` (`[u8; 64]`, Ed25519 signature over `bytes[0..192]`)

use std::fmt;

/// 4-byte Magic Identifier: `"LPCH"` (Leibniz Proof-Carrying Hardware).
pub const PCH_MAGIC: [u8; 4] = *b"LPCH";

/// Specification Version `2` (1-byte header field).
pub const PCH_VERSION_2: u8 = 2;

/// Specification Version `3` (1-byte header field, 512-byte extended header).
pub const PCH_VERSION_3: u8 = 3;

/// Default deterministic development Ed25519 32-byte private seed (matches `test_key.pub`).
pub const DEFAULT_DEV_SIGNING_SEED: [u8; 32] = [
    0x42, 0x13, 0x37, 0x00, 0x5a, 0x69, 0x67, 0x5f, 0x50, 0x72, 0x6f, 0x62, 0x61, 0x72, 0x65, 0x5f,
    0x53, 0x69, 0x6c, 0x69, 0x63, 0x6f, 0x6e, 0x5f, 0x53, 0x65, 0x61, 0x6c, 0x5f, 0x4b, 0x65, 0x79,
];

/// Verification verdict recorded in byte `[5]` of [`PchHeaderV2`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PchVerdict {
    /// Dual-solver consensus proved all obligations (`0`).
    Proved = 0,
    /// Concrete replay confirmed a safety/invariant violation (`1`).
    Refuted = 1,
    /// Unproved obligation, bound cutoff, or solver inconclusive (`2`).
    Unknown = 2,
}

impl PchVerdict {
    /// Stable uppercase string representation (`"PROVED"`, `"REFUTED"`, `"UNKNOWN"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proved => "PROVED",
            Self::Refuted => "REFUTED",
            Self::Unknown => "UNKNOWN",
        }
    }

    /// Standard Probare process exit code (`0`, `10`, `11`).
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Proved => 0,
            Self::Refuted => 10,
            Self::Unknown => 11,
        }
    }
}

impl TryFrom<u8> for PchVerdict {
    type Error = PchError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Proved),
            1 => Ok(Self::Refuted),
            2 => Ok(Self::Unknown),
            other => Err(PchError::InvalidVerdict(other)),
        }
    }
}

impl fmt::Display for PchVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Canonical bug classification recorded in bytes `[6..14]` of [`PchHeaderV2`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PchBugType {
    /// No bug (`PROVED` or `UNKNOWN`).
    None = 0,
    /// Out-of-bounds memory read.
    OobRead = 1,
    /// Out-of-bounds memory write.
    OobWrite = 2,
    /// Signed or unsigned integer overflow.
    IntOverflow = 3,
    /// Null pointer dereference.
    NullDeref = 4,
    /// Division or remainder by zero.
    DivZero = 5,
    /// Shift amount out of `[0, width - 1]`.
    InvalidShift = 6,
    /// Temporal use-after-free.
    Uaf = 7,
    /// Duplicate descriptor / double free (`#122029`).
    DupFree = 8,
    /// Stale or corrupted callback invocation.
    StaleCb = 9,
    /// Other memory-safety or invariant violation.
    Other = 10,
    /// Reference-count underflow on decrement.
    RefcountUnderflow = 11,
    /// Context-bounded concurrent data race.
    DataRace = 12,
    /// Heap or slab allocator metadata corruption.
    HeapCorruption = 13,
    /// Kernel page table entry/walk corruption (P5D/P4D/PUD/PMD/PTE).
    PageTableCorruption = 14,
    /// Kernel SLUB/SLAB freelist or object metadata corruption.
    SlabCorruption = 15,
    /// Kernel RCU grace period stall violation.
    RcuStall = 16,
    /// Non-shared IRQ handler reentrancy violation.
    IrqReentry = 17,
    /// Kernel `preempt_count()` underflow below zero.
    PreemptCountUnderflow = 18,
    /// Per-CPU variable accessed from wrong CPU or without preemption/IRQ protection.
    PerCpuAccessViolation = 19,
    /// Lock ordering inversion cycle (potential kernel deadlock).
    LockOrderViolation = 20,
    /// DMA buffer accessed without required `dma_sync_single_for_*` barrier.
    DmaConsistencyViolation = 21,
}

impl PchBugType {
    /// Canonical uppercase identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::OobRead => "OOB_READ",
            Self::OobWrite => "OOB_WRITE",
            Self::IntOverflow => "INT_OVERFLOW",
            Self::NullDeref => "NULL_DEREF",
            Self::DivZero => "DIV_ZERO",
            Self::InvalidShift => "INVALID_SHIFT",
            Self::Uaf => "UAF",
            Self::DupFree => "DUP_FREE",
            Self::StaleCb => "STALE_CB",
            Self::Other => "OTHER",
            Self::RefcountUnderflow => "REFCOUNT_UNDERFLOW",
            Self::DataRace => "DATA_RACE",
            Self::HeapCorruption => "HEAP_CORRUPTION",
            Self::PageTableCorruption => "PAGE_TABLE_CORRUPTION",
            Self::SlabCorruption => "SLAB_CORRUPTION",
            Self::RcuStall => "RCU_STALL",
            Self::IrqReentry => "IRQ_REENTRY",
            Self::PreemptCountUnderflow => "PREEMPT_COUNT_UNDERFLOW",
            Self::PerCpuAccessViolation => "PER_CPU_ACCESS_VIOLATION",
            Self::LockOrderViolation => "LOCK_ORDER_VIOLATION",
            Self::DmaConsistencyViolation => "DMA_CONSISTENCY_VIOLATION",
        }
    }

    /// Maps a free-form obligation/sanitizer bug label into a canonical [`PchBugType`].
    pub fn classify(label: &str) -> Self {
        let up = label.trim().to_ascii_uppercase();
        if up.is_empty() || up == "NONE" {
            return Self::None;
        }
        if up.contains("PAGE_TABLE") || up.contains("PAGETABLE") || up.contains("PAGE-TABLE") {
            return Self::PageTableCorruption;
        }
        if up.contains("SLAB_CORRUPT") || up.contains("SLABCORRUPT") || up.contains("SLAB-CORRUPT")
        {
            return Self::SlabCorruption;
        }
        if up.contains("RCU_STALL") || up.contains("RCUSTALL") || up.contains("RCU-STALL") {
            return Self::RcuStall;
        }
        if up.contains("IRQ_REENTRY") || up.contains("IRQREENTRY") || up.contains("IRQ-REENTRY") {
            return Self::IrqReentry;
        }
        if up.contains("PREEMPT") && up.contains("UNDERFLOW") {
            return Self::PreemptCountUnderflow;
        }
        if up.contains("PER_CPU") || up.contains("PERCPU") || up.contains("PER-CPU") {
            return Self::PerCpuAccessViolation;
        }
        if up.contains("LOCK_ORDER") || up.contains("LOCKORDER") || up.contains("DEADLOCK") {
            return Self::LockOrderViolation;
        }
        if up.contains("DMA_CONSISTENCY")
            || up.contains("DMACONSISTENCY")
            || up.contains("DMA-CONSISTENCY")
        {
            return Self::DmaConsistencyViolation;
        }
        if up.contains("REFCOUNTUNDERFLOW")
            || up.contains("REFCOUNT_UNDERFLOW")
            || up.contains("REFCOUNT-UNDERFLOW")
        {
            return Self::RefcountUnderflow;
        }
        if up.contains("DATARACE") || up.contains("DATA_RACE") || up.contains("DATA-RACE") {
            return Self::DataRace;
        }
        if up.contains("HEAPCORRUPTION")
            || up.contains("HEAP_CORRUPTION")
            || up.contains("HEAP-CORRUPTION")
        {
            return Self::HeapCorruption;
        }
        if up.contains("DUP_FREE") || up.contains("DUPLICATE_FREE") || up.contains("DOUBLE-FREE") {
            return Self::DupFree;
        }
        if up.contains("STALE_CB") || up.contains("CALLBACK") {
            return Self::StaleCb;
        }
        if up.contains("USE-AFTER-FREE")
            || up.contains("USE_AFTER_FREE")
            || up.contains("USEAFTERFREE")
            || up == "UAF"
        {
            return Self::Uaf;
        }
        if up.contains("OOB_WRITE") || up.contains("WRITE") {
            return Self::OobWrite;
        }
        if up.contains("OOB_READ")
            || up.contains("OOB")
            || up.contains("BUFFER-OVERFLOW")
            || up.contains("OUT_OF_BOUNDS")
        {
            return Self::OobRead;
        }
        if up.contains("DIV") {
            return Self::DivZero;
        }
        if up.contains("SHIFT") {
            return Self::InvalidShift;
        }
        if up.contains("NULL") || up.contains("SEGV") {
            return Self::NullDeref;
        }
        if up.contains("OVERFLOW")
            || up.contains("NSW")
            || up.contains("NUW")
            || up.contains("NEGMIN")
        {
            return Self::IntOverflow;
        }
        Self::Other
    }

    /// Encodes this [`PchBugType`] into the 8-byte header field (`[tag, ascii_hint...]`).
    pub fn to_field_bytes(self) -> [u8; 8] {
        let mut out = [0u8; 8];
        out[0] = self as u8;
        let tag = self.as_str().as_bytes();
        let copy_len = tag.len().min(7);
        out[1..1 + copy_len].copy_from_slice(&tag[..copy_len]);
        out
    }

    /// Decodes an 8-byte header field into a [`PchBugType`].
    pub fn from_field_bytes(bytes: [u8; 8]) -> Result<Self, PchError> {
        match bytes[0] {
            0 => Ok(Self::None),
            1 => Ok(Self::OobRead),
            2 => Ok(Self::OobWrite),
            3 => Ok(Self::IntOverflow),
            4 => Ok(Self::NullDeref),
            5 => Ok(Self::DivZero),
            6 => Ok(Self::InvalidShift),
            7 => Ok(Self::Uaf),
            8 => Ok(Self::DupFree),
            9 => Ok(Self::StaleCb),
            10 => Ok(Self::Other),
            11 => Ok(Self::RefcountUnderflow),
            12 => Ok(Self::DataRace),
            13 => Ok(Self::HeapCorruption),
            14 => Ok(Self::PageTableCorruption),
            15 => Ok(Self::SlabCorruption),
            16 => Ok(Self::RcuStall),
            17 => Ok(Self::IrqReentry),
            18 => Ok(Self::PreemptCountUnderflow),
            19 => Ok(Self::PerCpuAccessViolation),
            20 => Ok(Self::LockOrderViolation),
            21 => Ok(Self::DmaConsistencyViolation),
            other => Err(PchError::InvalidBugType(other)),
        }
    }
}

impl fmt::Display for PchBugType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Encodes an ASCII solver identifier (e.g. `"z3-5.1.0"`) into a null-padded 16-byte array.
pub fn encode_solver_slot(name: &str) -> [u8; 16] {
    let mut slot = [0u8; 16];
    let raw = name.as_bytes();
    let n = raw.len().min(16);
    slot[..n].copy_from_slice(&raw[..n]);
    slot
}

/// Decodes a null-padded 16-byte ASCII solver slot into a `String`.
pub fn decode_solver_slot(slot: &[u8; 16]) -> String {
    let end = slot.iter().position(|&b| b == 0).unwrap_or(16);
    String::from_utf8_lossy(&slot[..end]).into_owned()
}

/// The Exact 256-Byte Canonical `.pch` v2 Proof-Carrying Hardware Header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PchHeaderV2 {
    /// Magic identifier `"LPCH"` (`[0..4]`).
    pub magic: [u8; 4],
    /// Format version `2` (`[4]`).
    pub version: u8,
    /// Verification verdict (`0 = PROVED`, `1 = REFUTED`, `2 = UNKNOWN`) (`[5]`).
    pub verdict: u8,
    /// Canonical 8-byte bug classification field (`[6..14]`).
    pub bug_type: [u8; 8],
    /// Source line number (`0` if unknown) (`[14..18]`).
    pub line: u32,
    /// Loop unrolling bound `K` (`[18..22]`).
    pub k_bound: u32,
    /// Primary solver name, null-padded ASCII (`[22..38]`).
    pub solver1: [u8; 16],
    /// Secondary solver name, null-padded ASCII (`[38..54]`).
    pub solver2: [u8; 16],
    /// SHA-256 digest of `target.ll` (`[54..86]`).
    pub ll_sha256: [u8; 32],
    /// SHA-256 digest of SMT-LIB2 trace (`[86..118]`).
    pub smt_sha256: [u8; 32],
    /// SHA-256 digest of `results.json` (`[118..150]`).
    pub results_sha256: [u8; 32],
    /// SHA-256 digest of `exploit.c` (`[0; 32]` when `PROVED`) (`[150..182]`).
    pub exploit_sha256: [u8; 32],
    /// Unix timestamp in seconds (`[182..190]`).
    pub timestamp: u64,
    /// Zeroed alignment padding completing the 192-byte signed prefix (`[190..192]`).
    pub reserved: [u8; 2],
    /// Ed25519 signature over `bytes[0..192]` (`[192..256]`).
    pub signature: [u8; 64],
}

impl Default for PchHeaderV2 {
    fn default() -> Self {
        Self {
            magic: PCH_MAGIC,
            version: PCH_VERSION_2,
            verdict: PchVerdict::Proved as u8,
            bug_type: PchBugType::None.to_field_bytes(),
            line: 0,
            k_bound: 1,
            solver1: encode_solver_slot("z3-5.1.0"),
            solver2: encode_solver_slot("cvc5-1.4.2"),
            ll_sha256: [0u8; 32],
            smt_sha256: [0u8; 32],
            results_sha256: [0u8; 32],
            exploit_sha256: [0u8; 32],
            timestamp: 0,
            reserved: [0u8; 2],
            signature: [0u8; 64],
        }
    }
}

/// Errors encountered when decoding or validating a `.pch` v2 header or key.
#[derive(Debug, PartialEq, Eq)]
pub enum PchError {
    /// The 4-byte magic did not match `"LPCH"`.
    InvalidMagic([u8; 4]),
    /// The format version byte did not equal `2`.
    UnsupportedVersion(u8),
    /// Unrecognized verdict byte (expected `0`, `1`, or `2`).
    InvalidVerdict(u8),
    /// Unrecognized bug type discriminant byte.
    InvalidBugType(u8),
    /// Non-zero reserved padding bytes.
    NonZeroReserved([u8; 2]),
    /// Cryptographic hash mismatch between header and attached payload.
    DigestMismatch {
        /// Expected SHA-256 digest from signed header.
        expected: [u8; 32],
        /// Computed SHA-256 digest of attached file.
        actual: [u8; 32],
    },
    /// Ed25519 signature verification failed.
    SignatureVerificationFailed,
    /// Input stream shorter than mandatory 256-byte header.
    PayloadTooShort,
    /// Input stream shorter than mandatory 512-byte `.pch` v3 header.
    PayloadTooShortV3,
    /// Non-zero reserved bytes in the `.pch` v3 extension tail (`[456..512]`).
    NonZeroV3Reserved,
    /// Malformed Ed25519 PEM or hex key string.
    InvalidKeyMaterial,
}

impl fmt::Display for PchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic(m) => write!(f, "invalid PCH magic: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported PCH version: {v}"),
            Self::InvalidVerdict(v) => write!(f, "invalid PCH verdict tag: {v}"),
            Self::InvalidBugType(b) => write!(f, "invalid PCH bug_type tag: 0x{b:02X}"),
            Self::NonZeroReserved(r) => write!(f, "non-zero reserved bytes in PCH header: {r:?}"),
            Self::DigestMismatch { .. } => write!(f, "SHA-256 digest mismatch in .pch bundle"),
            Self::SignatureVerificationFailed => {
                write!(f, "Ed25519 signature verification failed")
            }
            Self::PayloadTooShort => write!(f, "stream shorter than 256-byte PCH v2 header"),
            Self::PayloadTooShortV3 => write!(f, "stream shorter than 512-byte PCH v3 header"),
            Self::NonZeroV3Reserved => {
                write!(f, "non-zero reserved bytes in PCH v3 extension tail")
            }
            Self::InvalidKeyMaterial => write!(f, "invalid Ed25519 PEM or 64-char hex key"),
        }
    }
}

impl std::error::Error for PchError {}

impl PchHeaderV2 {
    /// Exact byte length of the serialized `.pch` v2 header (`256`).
    pub const SIZE: usize = 256;
    /// Byte length of the Ed25519-signed prefix (`0..192`).
    pub const SIGNED_LEN: usize = 192;

    /// Parses a raw byte slice (`>= 256` bytes) into a validated [`PchHeaderV2`].
    pub fn parse_from_bytes(bytes: &[u8]) -> Result<Self, PchError> {
        if bytes.len() < Self::SIZE {
            return Err(PchError::PayloadTooShort);
        }

        let mut magic = [0u8; 4];
        magic.copy_from_slice(&bytes[offsets::MAGIC..offsets::VERSION]);
        if magic != PCH_MAGIC {
            return Err(PchError::InvalidMagic(magic));
        }

        let version = bytes[offsets::VERSION];
        if version != PCH_VERSION_2 {
            return Err(PchError::UnsupportedVersion(version));
        }

        let verdict = bytes[offsets::VERDICT];
        let _ = PchVerdict::try_from(verdict)?;

        let mut bug_type = [0u8; 8];
        bug_type.copy_from_slice(&bytes[offsets::BUG_TYPE..offsets::LINE]);
        let _ = PchBugType::from_field_bytes(bug_type)?;

        let line = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
        let k_bound = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);

        let mut solver1 = [0u8; 16];
        solver1.copy_from_slice(&bytes[offsets::SOLVER1..offsets::SOLVER2]);

        let mut solver2 = [0u8; 16];
        solver2.copy_from_slice(&bytes[offsets::SOLVER2..offsets::LL_SHA256]);

        let mut ll_sha256 = [0u8; 32];
        ll_sha256.copy_from_slice(&bytes[offsets::LL_SHA256..offsets::SMT_SHA256]);

        let mut smt_sha256 = [0u8; 32];
        smt_sha256.copy_from_slice(&bytes[offsets::SMT_SHA256..offsets::RESULTS_SHA256]);

        let mut results_sha256 = [0u8; 32];
        results_sha256.copy_from_slice(&bytes[offsets::RESULTS_SHA256..offsets::EXPLOIT_SHA256]);

        let mut exploit_sha256 = [0u8; 32];
        exploit_sha256.copy_from_slice(&bytes[offsets::EXPLOIT_SHA256..offsets::TIMESTAMP]);

        let mut ts_bytes = [0u8; 8];
        ts_bytes.copy_from_slice(&bytes[offsets::TIMESTAMP..offsets::RESERVED]);
        let timestamp = u64::from_le_bytes(ts_bytes);

        let mut reserved = [0u8; 2];
        reserved.copy_from_slice(&bytes[offsets::RESERVED..offsets::SIGNATURE]);
        if reserved != [0u8; 2] {
            return Err(PchError::NonZeroReserved(reserved));
        }

        let mut signature = [0u8; 64];
        signature.copy_from_slice(&bytes[offsets::SIGNATURE..offsets::TOTAL_SIZE]);

        Ok(Self {
            magic,
            version,
            verdict,
            bug_type,
            line,
            k_bound,
            solver1,
            solver2,
            ll_sha256,
            smt_sha256,
            results_sha256,
            exploit_sha256,
            timestamp,
            reserved,
            signature,
        })
    }

    /// Serializes [`PchHeaderV2`] into an exact 256-byte little-endian array.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut buf = [0u8; Self::SIZE];
        buf[offsets::MAGIC..offsets::VERSION].copy_from_slice(&self.magic);
        buf[offsets::VERSION] = self.version;
        buf[offsets::VERDICT] = self.verdict;
        buf[offsets::BUG_TYPE..offsets::LINE].copy_from_slice(&self.bug_type);
        buf[offsets::LINE..offsets::K_BOUND].copy_from_slice(&self.line.to_le_bytes());
        buf[offsets::K_BOUND..offsets::SOLVER1].copy_from_slice(&self.k_bound.to_le_bytes());
        buf[offsets::SOLVER1..offsets::SOLVER2].copy_from_slice(&self.solver1);
        buf[offsets::SOLVER2..offsets::LL_SHA256].copy_from_slice(&self.solver2);
        buf[offsets::LL_SHA256..offsets::SMT_SHA256].copy_from_slice(&self.ll_sha256);
        buf[offsets::SMT_SHA256..offsets::RESULTS_SHA256].copy_from_slice(&self.smt_sha256);
        buf[offsets::RESULTS_SHA256..offsets::EXPLOIT_SHA256].copy_from_slice(&self.results_sha256);
        buf[offsets::EXPLOIT_SHA256..offsets::TIMESTAMP].copy_from_slice(&self.exploit_sha256);
        buf[offsets::TIMESTAMP..offsets::RESERVED].copy_from_slice(&self.timestamp.to_le_bytes());
        buf[offsets::RESERVED..offsets::SIGNATURE].copy_from_slice(&self.reserved);
        buf[offsets::SIGNATURE..offsets::TOTAL_SIZE].copy_from_slice(&self.signature);
        buf
    }

    /// Decodes the typed [`PchVerdict`] of this header.
    pub fn verdict_enum(&self) -> Result<PchVerdict, PchError> {
        PchVerdict::try_from(self.verdict)
    }

    /// Decodes the typed [`PchBugType`] of this header.
    pub fn bug_type_enum(&self) -> Result<PchBugType, PchError> {
        PchBugType::from_field_bytes(self.bug_type)
    }

    /// Decodes `solver1` as a trimmed UTF-8 string.
    pub fn solver1_str(&self) -> String {
        decode_solver_slot(&self.solver1)
    }

    /// Decodes `solver2` as a trimmed UTF-8 string.
    pub fn solver2_str(&self) -> String {
        decode_solver_slot(&self.solver2)
    }
}

/// Decoded Ed25519 key material from a hex string or RFC 8410 PEM document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedEd25519Key {
    /// 32-byte Ed25519 secret signing seed (from PKCS#8 `PRIVATE KEY` PEM or 64-char hex).
    SecretSeed([u8; 32]),
    /// 32-byte Ed25519 public verifying key (from SPKI `PUBLIC KEY` PEM).
    PublicKey([u8; 32]),
}

/// Parses an Ed25519 key from RFC 8410 PKCS#8/SPKI PEM text or a 64-character hex string.
pub fn parse_ed25519_key_text(text: &str) -> Result<ParsedEd25519Key, PchError> {
    let trimmed = text.trim();
    if trimmed.contains("-----BEGIN ") {
        let is_priv = trimmed.contains("PRIVATE KEY-----");
        let is_pub = trimmed.contains("PUBLIC KEY-----");
        if !is_priv && !is_pub {
            return Err(PchError::InvalidKeyMaterial);
        }
        let mut b64 = String::with_capacity(trimmed.len());
        for line in trimmed.lines() {
            let l = line.trim();
            if !l.starts_with("-----") {
                b64.push_str(l);
            }
        }
        let der = decode_base64(&b64).ok_or(PchError::InvalidKeyMaterial)?;
        if is_priv {
            // RFC 8410 PKCS#8 v1 Ed25519 DER: 16-byte prefix + 32-byte seed = 48 bytes
            const PKCS8_PREFIX: [u8; 16] = [
                0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
                0x04, 0x20,
            ];
            if der.len() == 48 && der[..16] == PKCS8_PREFIX {
                let mut seed = [0u8; 32];
                seed.copy_from_slice(&der[16..48]);
                return Ok(ParsedEd25519Key::SecretSeed(seed));
            }
            if der.len() == 32 {
                let mut seed = [0u8; 32];
                seed.copy_from_slice(&der);
                return Ok(ParsedEd25519Key::SecretSeed(seed));
            }
            return Err(PchError::InvalidKeyMaterial);
        } else {
            // RFC 8410 SPKI Ed25519 DER: 12-byte prefix + 32-byte pubkey = 44 bytes
            const SPKI_PREFIX: [u8; 12] = [
                0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
            ];
            if der.len() == 44 && der[..12] == SPKI_PREFIX {
                let mut pk = [0u8; 32];
                pk.copy_from_slice(&der[12..44]);
                return Ok(ParsedEd25519Key::PublicKey(pk));
            }
            if der.len() == 32 {
                let mut pk = [0u8; 32];
                pk.copy_from_slice(&der);
                return Ok(ParsedEd25519Key::PublicKey(pk));
            }
            return Err(PchError::InvalidKeyMaterial);
        }
    }

    let raw = decode_hex_32(trimmed).ok_or(PchError::InvalidKeyMaterial)?;
    Ok(ParsedEd25519Key::SecretSeed(raw))
}

/// Decodes an exact 64-character hexadecimal string into `[u8; 32]`.
pub fn decode_hex_32(hex_str: &str) -> Option<[u8; 32]> {
    let s = hex_str.trim();
    if s.len() != 64 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[2 * i])?;
        let lo = hex_nibble(bytes[2 * i + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || clean.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks_exact(4) {
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = b64_val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = b64_val(chunk[3])?;
                out.push((c << 6) | d);
            }
        } else if chunk[3] != b'=' {
            return None;
        }
    }
    Some(out)
}

/// Canonical byte offsets for foreign C-ABI and cross-crate parity verification.
pub mod offsets {
    /// Offset of 4-byte `"LPCH"` magic (`0`).
    pub const MAGIC: usize = 0;
    /// Offset of 1-byte version (`4`).
    pub const VERSION: usize = 4;
    /// Offset of 1-byte verdict (`5`).
    pub const VERDICT: usize = 5;
    /// Offset of 8-byte bug classification (`6`).
    pub const BUG_TYPE: usize = 6;
    /// Offset of 4-byte LE source line number (`14`).
    pub const LINE: usize = 14;
    /// Offset of 4-byte LE loop unrolling bound `K` (`18`).
    pub const K_BOUND: usize = 18;
    /// Offset of 16-byte null-padded solver 1 ASCII name (`22`).
    pub const SOLVER1: usize = 22;
    /// Offset of 16-byte null-padded solver 2 ASCII name (`38`).
    pub const SOLVER2: usize = 38;
    /// Offset of 32-byte `target.ll` SHA-256 (`54`).
    pub const LL_SHA256: usize = 54;
    /// Offset of 32-byte SMT trace SHA-256 (`86`).
    pub const SMT_SHA256: usize = 86;
    /// Offset of 32-byte `results.json` SHA-256 (`118`).
    pub const RESULTS_SHA256: usize = 118;
    /// Offset of 32-byte `exploit.c` SHA-256 (`150`).
    pub const EXPLOIT_SHA256: usize = 150;
    /// Offset of 8-byte LE Unix timestamp (`182`).
    pub const TIMESTAMP: usize = 182;
    /// Offset of 2-byte zeroed alignment padding (`190`).
    pub const RESERVED: usize = 190;
    /// Offset of 64-byte Ed25519 signature over `bytes[0..192]` (`192`).
    pub const SIGNATURE: usize = 192;
    /// Total `.pch` v2 header size in bytes (`256`).
    pub const TOTAL_SIZE: usize = 256;
}

/// Canonical byte offsets for `.pch` v3 512-byte header extension (`256..512`).
///
/// Bytes `0..256` preserve the exact [`offsets`] layout of `.pch` v2 (with `version = 3`
/// and Ed25519 signature over `bytes[0..192]`). Bytes `256..512` append Vector B
/// refinement chain, ISA semantics, policy, kernel module DAG, incremental verification,
/// and 5-solver Pantheon metadata:
/// - `[256..288]` (32 B): `refinement_chain_sha256`
/// - `[288..320]` (32 B): `isa_semantics_sha256`
/// - `[320..352]` (32 B): `policy_toml_sha256`
/// - `[352..384]` (32 B): `kernel_module_graph_sha256`
/// - `[384..392]` (8 B) : `last_verified_commit` (`u64` LE)
/// - `[392..396]` (4 B) : `functions_verified` (`u32` LE)
/// - `[396..400]` (4 B) : `functions_total` (`u32` LE)
/// - `[400..404]` (4 B) : `isa_semantics_version` (`u32` LE)
/// - `[404..408]` (4 B) : `pantheon_solver_mask` (`u32` LE)
/// - `[408..424]` (16 B): `solver3` (Bitwuzla ASCII slot)
/// - `[424..440]` (16 B): `solver4` (OpenSMT / MathSAT5 interpolator ASCII slot)
/// - `[440..456]` (16 B): `solver5` (Yices 2 ASCII slot)
/// - `[456..512]` (56 B): `v3_reserved` (all zeros)
pub mod offsets_v3 {
    /// Start of v3 extension block (`256`).
    pub const V3_START: usize = 256;
    /// SHA-256 of composed refinement proof chain (`256..288`).
    pub const REFINEMENT_CHAIN_SHA256: usize = 256;
    /// SHA-256 of formal ISA semantics specification (`288..320`).
    pub const ISA_SEMANTICS_SHA256: usize = 288;
    /// SHA-256 of policy TOML (`320..352`).
    pub const POLICY_TOML_SHA256: usize = 320;
    /// SHA-256 of kernel module dependency DAG (`352..384`).
    pub const KERNEL_MODULE_GRAPH_SHA256: usize = 352;
    /// Incremental verification last verified commit (`u64` LE, `384..392`).
    pub const LAST_VERIFIED_COMMIT: usize = 384;
    /// Number of verified functions (`u32` LE, `392..396`).
    pub const FUNCTIONS_VERIFIED: usize = 392;
    /// Total number of target functions (`u32` LE, `396..400`).
    pub const FUNCTIONS_TOTAL: usize = 396;
    /// Formal ISA semantics specification version (`u32` LE, `400..404`).
    pub const ISA_SEMANTICS_VERSION: usize = 400;
    /// Bitmask recording Pantheon solver participation (`u32` LE, `404..408`).
    pub const PANTHEON_SOLVER_MASK: usize = 404;
    /// 16-byte null-padded solver 3 ASCII identifier (`408..424`).
    pub const SOLVER3: usize = 408;
    /// 16-byte null-padded solver 4 ASCII identifier (`424..440`).
    pub const SOLVER4: usize = 424;
    /// 16-byte null-padded solver 5 ASCII identifier (`440..456`).
    pub const SOLVER5: usize = 440;
    /// 56-byte zeroed v3 reserved tail (`456..512`).
    pub const V3_RESERVED: usize = 456;
    /// Total `.pch` v3 header size in bytes (`512`).
    pub const TOTAL_SIZE: usize = 512;
}

/// The Exact 512-Byte Canonical `.pch` v3 Proof-Carrying Hardware Header.
///
/// Backward-compatible with [`PchHeaderV2`] across bytes `0..256` (preserving the
/// exact Ed25519 signature span `0..192` and signature slot `192..256`), while
/// adding Vector B refinement chain, ISA semantics, policy, kernel DAG, incremental
/// verification, and 5-solver Pantheon slots in bytes `256..512`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PchHeaderV3 {
    /// Leading 256-byte prefix (with `version = 3`).
    pub v2_prefix: PchHeaderV2,
    /// SHA-256 of the composed refinement proof chain (`[256..288]`).
    pub refinement_chain_sha256: [u8; 32],
    /// SHA-256 of the formal ISA semantics specification (`[288..320]`).
    pub isa_semantics_sha256: [u8; 32],
    /// SHA-256 of the policy TOML file (`[320..352]`).
    pub policy_toml_sha256: [u8; 32],
    /// SHA-256 of the kernel module dependency DAG (`[352..384]`).
    pub kernel_module_graph_sha256: [u8; 32],
    /// Incremental verification commit tag/hash prefix (`u64` LE, `[384..392]`).
    pub last_verified_commit: u64,
    /// Number of verified functions (`u32` LE, `[392..396]`).
    pub functions_verified: u32,
    /// Total target functions (`u32` LE, `[396..400]`).
    pub functions_total: u32,
    /// Formal ISA semantics specification version (`u32` LE, `[400..404]`).
    pub isa_semantics_version: u32,
    /// Bitmask of participating Pantheon solvers (`0b11111` for full 5-solver, `[404..408]`).
    pub pantheon_solver_mask: u32,
    /// Third Pantheon solver ASCII slot (`[408..424]`, e.g. `"bitwuzla-0.9.1"`).
    pub solver3: [u8; 16],
    /// Fourth Pantheon solver ASCII slot (`[424..440]`, e.g. `"opensmt-interp"` or `"mathsat-5.6.8"`).
    pub solver4: [u8; 16],
    /// Fifth Pantheon solver ASCII slot (`[440..456]`, e.g. `"yices-2.7.0"`).
    pub solver5: [u8; 16],
    /// Strictly zeroed v3 extension padding (`[456..512]`).
    pub v3_reserved: [u8; 56],
}

impl Default for PchHeaderV3 {
    fn default() -> Self {
        let v2_prefix = PchHeaderV2 {
            version: PCH_VERSION_3,
            ..PchHeaderV2::default()
        };
        Self {
            v2_prefix,
            refinement_chain_sha256: [0u8; 32],
            isa_semantics_sha256: [0u8; 32],
            policy_toml_sha256: [0u8; 32],
            kernel_module_graph_sha256: [0u8; 32],
            last_verified_commit: 0,
            functions_verified: 0,
            functions_total: 0,
            isa_semantics_version: 1,
            pantheon_solver_mask: 0b1_1111,
            solver3: encode_solver_slot("bitwuzla-0.9.1"),
            solver4: encode_solver_slot("opensmt-interp"),
            solver5: encode_solver_slot("yices-2.7.0"),
            v3_reserved: [0u8; 56],
        }
    }
}

impl PchHeaderV3 {
    /// Exact byte length of the serialized `.pch` v3 header (`512`).
    pub const SIZE: usize = 512;
    /// Byte length of the Ed25519-signed prefix (`0..192`, identical to v2).
    pub const SIGNED_LEN: usize = PchHeaderV2::SIGNED_LEN;
    /// Byte length of the v2-compatible prefix (`0..256`).
    pub const V2_PREFIX_LEN: usize = PchHeaderV2::SIZE;

    /// Upgrades a [`PchHeaderV2`] into a [`PchHeaderV3`] by bumping `version` to `3`
    /// and zero-initializing v3 hash fields with default Pantheon slots.
    pub fn from_v2(mut v2: PchHeaderV2) -> Self {
        v2.version = PCH_VERSION_3;
        Self {
            v2_prefix: v2,
            ..Self::default()
        }
    }

    /// Parses a raw byte slice (`>= 512` bytes) into a validated [`PchHeaderV3`].
    pub fn parse_from_bytes(bytes: &[u8]) -> Result<Self, PchError> {
        if bytes.len() < Self::SIZE {
            return Err(PchError::PayloadTooShortV3);
        }

        let mut magic = [0u8; 4];
        magic.copy_from_slice(&bytes[offsets::MAGIC..offsets::VERSION]);
        if magic != PCH_MAGIC {
            return Err(PchError::InvalidMagic(magic));
        }

        let version = bytes[offsets::VERSION];
        if version != PCH_VERSION_3 {
            return Err(PchError::UnsupportedVersion(version));
        }

        // Reuse strict v2 field validation over a patched version=2 copy of bytes[0..256].
        let mut v2_copy = [0u8; PchHeaderV2::SIZE];
        v2_copy.copy_from_slice(&bytes[..PchHeaderV2::SIZE]);
        v2_copy[offsets::VERSION] = PCH_VERSION_2;
        let mut v2_prefix = PchHeaderV2::parse_from_bytes(&v2_copy)?;
        v2_prefix.version = PCH_VERSION_3;

        let mut refinement_chain_sha256 = [0u8; 32];
        refinement_chain_sha256.copy_from_slice(
            &bytes[offsets_v3::REFINEMENT_CHAIN_SHA256..offsets_v3::ISA_SEMANTICS_SHA256],
        );

        let mut isa_semantics_sha256 = [0u8; 32];
        isa_semantics_sha256.copy_from_slice(
            &bytes[offsets_v3::ISA_SEMANTICS_SHA256..offsets_v3::POLICY_TOML_SHA256],
        );

        let mut policy_toml_sha256 = [0u8; 32];
        policy_toml_sha256.copy_from_slice(
            &bytes[offsets_v3::POLICY_TOML_SHA256..offsets_v3::KERNEL_MODULE_GRAPH_SHA256],
        );

        let mut kernel_module_graph_sha256 = [0u8; 32];
        kernel_module_graph_sha256.copy_from_slice(
            &bytes[offsets_v3::KERNEL_MODULE_GRAPH_SHA256..offsets_v3::LAST_VERIFIED_COMMIT],
        );

        let mut commit_bytes = [0u8; 8];
        commit_bytes.copy_from_slice(
            &bytes[offsets_v3::LAST_VERIFIED_COMMIT..offsets_v3::FUNCTIONS_VERIFIED],
        );
        let last_verified_commit = u64::from_le_bytes(commit_bytes);

        let functions_verified = u32::from_le_bytes([
            bytes[offsets_v3::FUNCTIONS_VERIFIED],
            bytes[offsets_v3::FUNCTIONS_VERIFIED + 1],
            bytes[offsets_v3::FUNCTIONS_VERIFIED + 2],
            bytes[offsets_v3::FUNCTIONS_VERIFIED + 3],
        ]);
        let functions_total = u32::from_le_bytes([
            bytes[offsets_v3::FUNCTIONS_TOTAL],
            bytes[offsets_v3::FUNCTIONS_TOTAL + 1],
            bytes[offsets_v3::FUNCTIONS_TOTAL + 2],
            bytes[offsets_v3::FUNCTIONS_TOTAL + 3],
        ]);
        let isa_semantics_version = u32::from_le_bytes([
            bytes[offsets_v3::ISA_SEMANTICS_VERSION],
            bytes[offsets_v3::ISA_SEMANTICS_VERSION + 1],
            bytes[offsets_v3::ISA_SEMANTICS_VERSION + 2],
            bytes[offsets_v3::ISA_SEMANTICS_VERSION + 3],
        ]);
        let pantheon_solver_mask = u32::from_le_bytes([
            bytes[offsets_v3::PANTHEON_SOLVER_MASK],
            bytes[offsets_v3::PANTHEON_SOLVER_MASK + 1],
            bytes[offsets_v3::PANTHEON_SOLVER_MASK + 2],
            bytes[offsets_v3::PANTHEON_SOLVER_MASK + 3],
        ]);

        let mut solver3 = [0u8; 16];
        solver3.copy_from_slice(&bytes[offsets_v3::SOLVER3..offsets_v3::SOLVER4]);

        let mut solver4 = [0u8; 16];
        solver4.copy_from_slice(&bytes[offsets_v3::SOLVER4..offsets_v3::SOLVER5]);

        let mut solver5 = [0u8; 16];
        solver5.copy_from_slice(&bytes[offsets_v3::SOLVER5..offsets_v3::V3_RESERVED]);

        let mut v3_reserved = [0u8; 56];
        v3_reserved.copy_from_slice(&bytes[offsets_v3::V3_RESERVED..offsets_v3::TOTAL_SIZE]);
        if v3_reserved.iter().any(|&b| b != 0) {
            return Err(PchError::NonZeroV3Reserved);
        }

        Ok(Self {
            v2_prefix,
            refinement_chain_sha256,
            isa_semantics_sha256,
            policy_toml_sha256,
            kernel_module_graph_sha256,
            last_verified_commit,
            functions_verified,
            functions_total,
            isa_semantics_version,
            pantheon_solver_mask,
            solver3,
            solver4,
            solver5,
            v3_reserved,
        })
    }

    /// Serializes [`PchHeaderV3`] into an exact 512-byte little-endian array.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut buf = [0u8; Self::SIZE];
        let mut prefix = self.v2_prefix;
        prefix.version = PCH_VERSION_3;
        buf[..PchHeaderV2::SIZE].copy_from_slice(&prefix.to_bytes());
        buf[offsets_v3::REFINEMENT_CHAIN_SHA256..offsets_v3::ISA_SEMANTICS_SHA256]
            .copy_from_slice(&self.refinement_chain_sha256);
        buf[offsets_v3::ISA_SEMANTICS_SHA256..offsets_v3::POLICY_TOML_SHA256]
            .copy_from_slice(&self.isa_semantics_sha256);
        buf[offsets_v3::POLICY_TOML_SHA256..offsets_v3::KERNEL_MODULE_GRAPH_SHA256]
            .copy_from_slice(&self.policy_toml_sha256);
        buf[offsets_v3::KERNEL_MODULE_GRAPH_SHA256..offsets_v3::LAST_VERIFIED_COMMIT]
            .copy_from_slice(&self.kernel_module_graph_sha256);
        buf[offsets_v3::LAST_VERIFIED_COMMIT..offsets_v3::FUNCTIONS_VERIFIED]
            .copy_from_slice(&self.last_verified_commit.to_le_bytes());
        buf[offsets_v3::FUNCTIONS_VERIFIED..offsets_v3::FUNCTIONS_TOTAL]
            .copy_from_slice(&self.functions_verified.to_le_bytes());
        buf[offsets_v3::FUNCTIONS_TOTAL..offsets_v3::ISA_SEMANTICS_VERSION]
            .copy_from_slice(&self.functions_total.to_le_bytes());
        buf[offsets_v3::ISA_SEMANTICS_VERSION..offsets_v3::PANTHEON_SOLVER_MASK]
            .copy_from_slice(&self.isa_semantics_version.to_le_bytes());
        buf[offsets_v3::PANTHEON_SOLVER_MASK..offsets_v3::SOLVER3]
            .copy_from_slice(&self.pantheon_solver_mask.to_le_bytes());
        buf[offsets_v3::SOLVER3..offsets_v3::SOLVER4].copy_from_slice(&self.solver3);
        buf[offsets_v3::SOLVER4..offsets_v3::SOLVER5].copy_from_slice(&self.solver4);
        buf[offsets_v3::SOLVER5..offsets_v3::V3_RESERVED].copy_from_slice(&self.solver5);
        buf[offsets_v3::V3_RESERVED..offsets_v3::TOTAL_SIZE].copy_from_slice(&self.v3_reserved);
        buf
    }

    /// Returns all 5 decoded Pantheon solver slot identifiers in canonical order.
    pub fn solver_slots(&self) -> [String; 5] {
        [
            self.v2_prefix.solver1_str(),
            self.v2_prefix.solver2_str(),
            decode_solver_slot(&self.solver3),
            decode_solver_slot(&self.solver4),
            decode_solver_slot(&self.solver5),
        ]
    }

    /// Computes the deterministic SHA-256 digest of the v3 extension region (`bytes[256..512]`).
    pub fn extension_sha256(&self) -> [u8; 32] {
        let raw = self.to_bytes();
        crate::sha256::sha256(&raw[Self::V2_PREFIX_LEN..Self::SIZE])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_header_size_and_roundtrip() {
        assert_eq!(PchHeaderV2::SIZE, 256);
        assert_eq!(PchHeaderV2::SIGNED_LEN, 192);

        let h = PchHeaderV2 {
            verdict: PchVerdict::Refuted as u8,
            bug_type: PchBugType::OobWrite.to_field_bytes(),
            line: 47,
            k_bound: 16,
            solver1: encode_solver_slot("z3-5.1.0"),
            solver2: encode_solver_slot("cvc5-1.4.2"),
            ll_sha256: [0xAA; 32],
            smt_sha256: [0xBB; 32],
            results_sha256: [0xCC; 32],
            exploit_sha256: [0xDD; 32],
            timestamp: 1_763_730_000,
            ..PchHeaderV2::default()
        };

        let bytes = h.to_bytes();
        let parsed = match PchHeaderV2::parse_from_bytes(&bytes) {
            Ok(p) => p,
            Err(e) => panic!("roundtrip parse failed: {e}"),
        };

        assert_eq!(parsed, h);
        assert_eq!(parsed.verdict_enum(), Ok(PchVerdict::Refuted));
        assert_eq!(parsed.bug_type_enum(), Ok(PchBugType::OobWrite));
        assert_eq!(parsed.solver1_str(), "z3-5.1.0");
        assert_eq!(parsed.solver2_str(), "cvc5-1.4.2");
    }

    #[test]
    fn test_pem_and_hex_key_parsing() {
        let spki_pem = "-----BEGIN PUBLIC KEY-----\n\
            MCowBQYDK2VwAyEAYJKzDVufol0PTVhMtzOlquSxLs7cDSkFgNHpVEPiqRI=\n\
            -----END PUBLIC KEY-----\n";
        let parsed = parse_ed25519_key_text(spki_pem);
        assert!(matches!(parsed, Ok(ParsedEd25519Key::PublicKey(_))));
    }

    #[test]
    fn test_pch_v3_512_byte_layout_and_roundtrip() {
        assert_eq!(PchHeaderV3::SIZE, 512);
        assert_eq!(PchHeaderV3::SIGNED_LEN, 192);
        assert_eq!(offsets_v3::TOTAL_SIZE, 512);

        let h = PchHeaderV3 {
            v2_prefix: PchHeaderV2 {
                version: PCH_VERSION_3,
                verdict: PchVerdict::Refuted as u8,
                bug_type: PchBugType::PageTableCorruption.to_field_bytes(),
                line: 128,
                k_bound: 32,
                ..PchHeaderV2::default()
            },
            refinement_chain_sha256: [0x11; 32],
            isa_semantics_sha256: [0x22; 32],
            policy_toml_sha256: [0x33; 32],
            kernel_module_graph_sha256: [0x44; 32],
            last_verified_commit: 0xdead_beef_cafe_babe,
            functions_verified: 98_412,
            functions_total: 100_000,
            isa_semantics_version: 7,
            pantheon_solver_mask: 0b1_1111,
            ..PchHeaderV3::default()
        };

        let bytes = h.to_bytes();
        assert_eq!(bytes[offsets::VERSION], PCH_VERSION_3);
        let parsed = match PchHeaderV3::parse_from_bytes(&bytes) {
            Ok(p) => p,
            Err(e) => panic!("v3 roundtrip parse failed: {e}"),
        };
        assert_eq!(parsed, h);
        assert_eq!(
            parsed.v2_prefix.bug_type_enum(),
            Ok(PchBugType::PageTableCorruption)
        );
        assert_eq!(
            parsed.solver_slots(),
            [
                "z3-5.1.0".to_string(),
                "cvc5-1.4.2".to_string(),
                "bitwuzla-0.9.1".to_string(),
                "opensmt-interp".to_string(),
                "yices-2.7.0".to_string(),
            ]
        );

        let mut corrupted = bytes;
        corrupted[offsets_v3::V3_RESERVED + 5] = 0x01;
        assert_eq!(
            PchHeaderV3::parse_from_bytes(&corrupted),
            Err(PchError::NonZeroV3Reserved)
        );
    }

    #[test]
    fn test_kernel_bug_type_classification() {
        assert_eq!(
            PchBugType::classify("PageTableCorruption"),
            PchBugType::PageTableCorruption
        );
        assert_eq!(
            PchBugType::classify("no-slab-corruption"),
            PchBugType::SlabCorruption
        );
        assert_eq!(PchBugType::classify("RCU-stall"), PchBugType::RcuStall);
        assert_eq!(PchBugType::classify("IRQ-reentry"), PchBugType::IrqReentry);
        assert_eq!(
            PchBugType::classify("PreemptCountUnderflow"),
            PchBugType::PreemptCountUnderflow
        );
        assert_eq!(
            PchBugType::classify("PerCpuAccessViolation"),
            PchBugType::PerCpuAccessViolation
        );
        assert_eq!(
            PchBugType::classify("LockOrderViolation"),
            PchBugType::LockOrderViolation
        );
        assert_eq!(
            PchBugType::classify("DMAConsistencyViolation"),
            PchBugType::DmaConsistencyViolation
        );
    }
}
