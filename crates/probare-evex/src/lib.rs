//! Verified EVEX Lowering and Translation Validator crate.

pub mod ir;
pub mod object_emitter;
pub mod self_check;
pub mod validator;

pub use ir::{EvexMasking, EvexOpcode, VerifiedEvexNode};
pub use object_emitter::emit_object_file;
pub use self_check::{validate_emitted_code, SelfCheckError};
pub use validator::generate_translation_validation_formula;

use probare_solver::{verify_with_pantheon, ConsensusVerdict, OmniResult};

/// Verifies that an emitted EVEX node strictly conforms to its mathematical IR semantics.
///
/// Refutes the negation of the translation validation formula against the 7-Solver Pantheon.
/// Returns `Ok(OmniResult)` if verified safe, or `Err(OmniResult)` if a translation bug is caught.
pub async fn verify_evex_emission(
    node: &VerifiedEvexNode,
    lane_count: usize,
) -> Result<OmniResult, OmniResult> {
    // 1. Generate the equivalence formula
    let equiv_formula = generate_translation_validation_formula(node, lane_count);

    // 2. We assert the negation of the equivalence invariant.
    // `probare_smt::emitter::emit_query(hypotheses, goal)` emits:
    //   (assert (and hypotheses))
    //   (assert (not goal))
    // So passing `equiv_formula` directly as `goal` already negates it!
    let smt_query = probare_smt::emitter::emit_query(&[], &equiv_formula);

    let res = verify_with_pantheon(smt_query.as_bytes()).await;

    if res.verdict == ConsensusVerdict::Safe {
        // UNSAT = Safe, translation equivalence proved!
        Ok(res)
    } else {
        // SAT or Divergence = Compiler bug caught before emitting code!
        Err(res)
    }
}
