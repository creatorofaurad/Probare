//! Multi-solver Pantheon consensus bridge.
//!
//! When built with `--features pantheon-ffi`, dispatches SMT-LIB2 payloads over the
//! zero-copy Zig static library (`PROBARE_OMNI_LIB`). By default (for portable CI and
//! container builds), dispatches concurrently over installed CLI SMT solvers in pure safe Rust.

#[cfg(feature = "pantheon-ffi")]
#[allow(unsafe_code)]
mod ffi {
    // SAFETY: `omni_consensus_verify` is a stateless C-ABI entry point exported by
    // `libomni_consensus.a` that reads `payload_len` bytes starting at `payload_ptr`
    // synchronously without retaining the pointer, mutating memory, or unwinding across FFI.
    extern "C" {
        pub(super) fn omni_consensus_verify(payload_ptr: *const u8, payload_len: usize) -> u32;
    }

    /// Invokes the Zig Omni-Consensus FFI entry point on a valid byte slice.
    pub(super) fn call_omni_consensus(payload: &[u8]) -> u32 {
        // SAFETY: `payload.as_ptr()` is valid for `payload.len()` initialized bytes for the
        // entire duration of this synchronous C call, and `omni_consensus_verify` only reads it.
        unsafe { omni_consensus_verify(payload.as_ptr(), payload.len()) }
    }
}

/// The 7 independent solvers evaluated by the Pantheon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolverId {
    /// Bitwuzla bit-vector solver (bit 0).
    Bitwuzla = 0,
    /// Z3 theorem prover (bit 1).
    Z3 = 1,
    /// cvc5 SMT solver (bit 2).
    Cvc5 = 2,
    /// Yices2 SMT solver (bit 3).
    Yices2 = 3,
    /// STP bit-vector solver (bit 4).
    Stp = 4,
    /// Boolector bit-vector solver (bit 5).
    Boolector = 5,
    /// OpenSMT solver (bit 6).
    OpenSmt = 6,
}

impl SolverId {
    /// All 7 Pantheon solver identifiers in bitmask order.
    pub const ALL: [SolverId; 7] = [
        SolverId::Bitwuzla,
        SolverId::Z3,
        SolverId::Cvc5,
        SolverId::Yices2,
        SolverId::Stp,
        SolverId::Boolector,
        SolverId::OpenSmt,
    ];

    /// Human-readable name of this solver.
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
    /// Aggregate consensus verdict.
    pub verdict: ConsensusVerdict,
    /// Bitmask: Bit `i` is set if solver `i` answered SAT.
    pub solver_matrix: u8,
}

impl OmniResult {
    /// Decodes a packed 32-bit Pantheon FFI return word into [`OmniResult`].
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

/// Dispatches an SMT-LIB2 payload across the Pantheon solver ensemble.
pub async fn verify_with_pantheon(smt_lib2_payload: &[u8]) -> OmniResult {
    verify_with_pantheon_options(smt_lib2_payload, false).await
}

/// Dispatches an SMT-LIB2 payload with optional `:produce-proofs true` header.
pub async fn verify_with_pantheon_options(
    smt_lib2_payload: &[u8],
    extract_proofs: bool,
) -> OmniResult {
    let mut payload_vec = smt_lib2_payload.to_vec();

    if extract_proofs {
        let mut with_proofs = b"(set-option :produce-proofs true)\n".to_vec();
        with_proofs.extend_from_slice(&payload_vec);
        payload_vec = with_proofs;
    }

    #[cfg(feature = "pantheon-ffi")]
    {
        match tokio::task::spawn_blocking(move || {
            let packed = ffi::call_omni_consensus(&payload_vec);
            OmniResult::from_packed(packed)
        })
        .await
        {
            Ok(res) => res,
            Err(_) => OmniResult {
                verdict: ConsensusVerdict::Divergence,
                solver_matrix: 0,
            },
        }
    }

    #[cfg(not(feature = "pantheon-ffi"))]
    {
        run_portable_pantheon(&payload_vec).await
    }
}

#[cfg(not(feature = "pantheon-ffi"))]
async fn run_portable_pantheon(payload_bytes: &[u8]) -> OmniResult {
    use crate::{run_solver, SolverOutcome};
    use std::time::Duration;
    use tokio::task::JoinSet;

    let script = String::from_utf8_lossy(payload_bytes).into_owned();
    let timeout = Duration::from_secs(10);

    let candidates: [(SolverId, &'static str, &'static [&'static str]); 3] = [
        (SolverId::Bitwuzla, "bitwuzla", &["--lang=smt2"]),
        (SolverId::Z3, "z3", &["-in", "-smt2"]),
        (SolverId::Cvc5, "cvc5", &["--lang=smt2"]),
    ];

    let mut set = JoinSet::new();
    for (id, bin, args) in candidates {
        let s = script.clone();
        set.spawn(async move { (id, run_solver(bin, args, &s, timeout).await) });
    }

    let mut sat_mask: u8 = 0;
    let mut unsat_count: usize = 0;
    let mut sat_count: usize = 0;
    let mut other_count: usize = 0;

    while let Some(joined) = set.join_next().await {
        let Ok((id, res)) = joined else {
            other_count += 1;
            continue;
        };
        match res {
            Ok(SolverOutcome::Unsat) | Ok(SolverOutcome::UnsatWithProof(_)) => {
                unsat_count += 1;
                if unsat_count >= 2 && sat_count == 0 {
                    set.abort_all();
                    return OmniResult {
                        verdict: ConsensusVerdict::Safe,
                        solver_matrix: 0,
                    };
                }
            }
            Ok(SolverOutcome::Sat(_)) => {
                sat_count += 1;
                sat_mask |= 1u8 << (id as u8);
            }
            Ok(SolverOutcome::Timeout) | Ok(SolverOutcome::Unknown) => {
                other_count += 1;
            }
            Err(_) => {}
        }
    }

    let verdict = if sat_count > 0 && unsat_count == 0 {
        ConsensusVerdict::Vulnerable
    } else if sat_count == 0 && (unsat_count >= 2 || (unsat_count == 1 && other_count == 0)) {
        ConsensusVerdict::Safe
    } else {
        ConsensusVerdict::Divergence
    };

    OmniResult {
        verdict,
        solver_matrix: sat_mask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_packed_verdict_decoding() {
        let res_safe = OmniResult::from_packed(0);
        assert_eq!(res_safe.verdict, ConsensusVerdict::Safe);
        assert_eq!(res_safe.solver_matrix, 0);

        let res_vuln = OmniResult::from_packed((0x01 << 8) | 0b0000_0011);
        assert_eq!(res_vuln.verdict, ConsensusVerdict::Vulnerable);
        assert!(res_vuln.did_solver_find_bug(SolverId::Bitwuzla));
        assert!(res_vuln.did_solver_find_bug(SolverId::Z3));
        assert!(!res_vuln.did_solver_find_bug(SolverId::Cvc5));
    }
}
