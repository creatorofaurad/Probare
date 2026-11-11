//! Zero-copy, zero-heap FFI bridge to the Zig 7-Solver Omni-Consensus Pantheon.

extern "C" {
    fn omni_consensus_verify(payload_ptr: *const u8, payload_len: usize) -> u32;
}

/// The 7 independent solvers evaluated by the Pantheon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolverId {
    Bitwuzla = 0,
    Z3 = 1,
    Cvc5 = 2,
    Yices2 = 3,
    Stp = 4,
    Boolector = 5,
    OpenSmt = 6,
}

impl SolverId {
    pub const ALL: [SolverId; 7] = [
        SolverId::Bitwuzla,
        SolverId::Z3,
        SolverId::Cvc5,
        SolverId::Yices2,
        SolverId::Stp,
        SolverId::Boolector,
        SolverId::OpenSmt,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            SolverId::Bitwuzla => "Bitwuzla",
            SolverId::Z3 => "Z3",
            SolverId::Cvc5 => "CVC5",
            SolverId::Yices2 => "Yices2",
            SolverId::Stp => "STP",
            SolverId::Boolector => "Boolector",
            SolverId::OpenSmt => "OpenSMT",
        }
    }
}

/// Consensus verdict across the 7-solver pantheon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsensusVerdict {
    /// Invariant mathematically confirmed sound (UNSAT across solvers).
    Safe,
    /// Invariant violated: counterexample exists (SAT detected).
    Vulnerable,
    /// Solvers timed out or diverged without consensus.
    Divergence,
}

/// The unpacked consensus result and solver bitmask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmniResult {
    pub verdict: ConsensusVerdict,
    /// Bitmask: Bit i is set if solver i answered SAT.
    pub solver_matrix: u8,
}

impl OmniResult {
    pub fn from_packed(packed: u32) -> Self {
        let matrix = (packed & 0x7F) as u8;
        let verdict_bits = (packed >> 8) & 0x03;

        let verdict = match verdict_bits {
            0x00 => ConsensusVerdict::Safe,
            0x01 => ConsensusVerdict::Vulnerable,
            _ => ConsensusVerdict::Divergence,
        };

        Self {
            verdict,
            solver_matrix: matrix,
        }
    }

    /// Checks if a specific solver in the pantheon reported SAT.
    pub fn did_solver_find_bug(&self, solver: SolverId) -> bool {
        (self.solver_matrix & (1 << (solver as u8))) != 0
    }
}

/// Dispatches an SMT-LIB2 payload across the Zig 7-Solver Pantheon.
///
/// Runs asynchronously off the tokio runtime via `spawn_blocking` to prevent
/// stalling reactor threads while Zig's bare-metal `sys_poll` awaits child pipes.
pub async fn verify_with_pantheon(smt_lib2_payload: &[u8]) -> OmniResult {
    verify_with_pantheon_options(smt_lib2_payload, false).await
}

/// Dispatches an SMT-LIB2 payload with optional `:produce-proofs true` header.
pub async fn verify_with_pantheon_options(smt_lib2_payload: &[u8], extract_proofs: bool) -> OmniResult {
    let mut payload_vec = smt_lib2_payload.to_vec();

    if extract_proofs {
        let mut with_proofs = b"(set-option :produce-proofs true)\n".to_vec();
        with_proofs.extend_from_slice(&payload_vec);
        payload_vec = with_proofs;
    }

    tokio::task::spawn_blocking(move || {
        // SAFETY: `payload_vec` is valid and owned by this blocking task closure.
        // The Zig FFI function reads the slice without retaining pointers or mutating it.
        let packed = unsafe {
            omni_consensus_verify(payload_vec.as_ptr(), payload_vec.len())
        };
        OmniResult::from_packed(packed)
    })
    .await
    .expect("Zig Omni-Consensus pantheon thread panicked")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_packed_verdict_decoding() {
        // Safe (UNSAT) with 0 SAT bits
        let res_safe = OmniResult::from_packed(0x00 << 8);
        assert_eq!(res_safe.verdict, ConsensusVerdict::Safe);
        assert_eq!(res_safe.solver_matrix, 0);

        // Vulnerable (SAT) with Bitwuzla (bit 0) and Z3 (bit 1) set
        let res_vuln = OmniResult::from_packed((0x01 << 8) | 0b0000_0011);
        assert_eq!(res_vuln.verdict, ConsensusVerdict::Vulnerable);
        assert!(res_vuln.did_solver_find_bug(SolverId::Bitwuzla));
        assert!(res_vuln.did_solver_find_bug(SolverId::Z3));
        assert!(!res_vuln.did_solver_find_bug(SolverId::Cvc5));
    }
}
