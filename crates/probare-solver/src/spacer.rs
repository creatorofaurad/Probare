//! Z3 Spacer Constrained Horn Clause (CHC) invariant synthesis helper.

use std::time::Duration;

use crate::chc_emitter::parse_invariant;
use crate::{run_solver, SolverOutcome};

/// Structured representation of a synthesized inductive loop invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InductiveInvariant {
    /// Initiation obligation formula string.
    pub initiation: String,
    /// Consecution obligation formula string.
    pub consecution: String,
    /// Safety implication formula string.
    pub safety: String,
    /// Raw SMT-LIB2 invariant body synthesized by Spacer.
    pub raw: String,
}

/// Synthesizes an inductive invariant for a loop via Z3 Spacer.
///
/// Returns the invariant expression if Spacer finds a valid Horn model within `timeout_secs`.
pub async fn synthesize_invariant(chc_query: &str, timeout_secs: u64) -> Option<String> {
    let mut payload = String::new();
    payload.push_str("(set-logic HORN)\n");
    payload.push_str("(set-option :engine spacer)\n");
    payload.push_str("(set-option :produce-proofs true)\n");
    payload.push_str(chc_query);
    payload.push_str("\n(query Bad :print-certificate true)\n");

    let timeout_dur = Duration::from_secs(timeout_secs);
    match run_solver("z3", &["-in"], &payload, timeout_dur).await {
        Ok(SolverOutcome::UnsatWithProof(proof)) => parse_invariant(&proof),
        Ok(SolverOutcome::Sat(model)) => parse_invariant(&model),
        _ => None,
    }
}
