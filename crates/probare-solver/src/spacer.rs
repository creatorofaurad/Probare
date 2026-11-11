use std::time::Duration;
use crate::chc_emitter::parse_invariant;
use crate::{run_solver, SolverOutcome};

pub struct InductiveInvariant {
    pub initiation: String,
    pub consecution: String,
    pub safety: String,
    pub raw: String,
}

/// Synthesize an inductive invariant for a loop via Z3 Spacer.
/// Returns the invariant if Spacer proves safety (returns unsat with proof/certificate or sat horn model).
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
