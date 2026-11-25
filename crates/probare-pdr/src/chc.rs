//! Constrained Horn Clauses (CHC / HORN) emission for Z3 Spacer / cvc5,
//! with automatic fallback to IC3/PDR on timeout.

use crate::pdr::{ic3, PdrResult, SatOracle};

/// CHC solver result.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ChcResult {
    Invariant(String),
    Counterexample(String),
    Timeout,
}

/// Emit a HORN query for a loop: `Init => Inv`, `Inv ∧ body => Inv'`, `Inv ∧ ¬guard => Post`.
pub fn emit_horn(inv_pred: &str, init: &str, body: &str, guard: &str, post: &str) -> String {
    format!(
        "(set-logic HORN)\n\
         (declare-fun {inv_pred} (Int) Bool)\n\
         (assert (forall ((x Int)) (=> {init} ({inv_pred} x))))\n\
         (assert (forall ((x Int) (xp Int)) (=> (and ({inv_pred} x) {body}) ({inv_pred} xp))))\n\
         (assert (forall ((x Int)) (=> (and ({inv_pred} x) (not {guard})) {post})))\n\
         (check-sat)\n\
         (get-model)\n"
    )
}

/// Parse CHC solver stdout into a structured `ChcResult`.
pub fn parse_result(stdout: &str) -> ChcResult {
    if stdout.contains("unsat") {
        ChcResult::Invariant(stdout.to_string())
    } else if stdout.contains("sat") {
        ChcResult::Counterexample(stdout.to_string())
    } else {
        ChcResult::Timeout
    }
}

/// Solve via CHC solver; fall back to IC3/PDR on timeout.
pub fn solve_with_fallback(
    horn: &str,
    run_chc: &dyn Fn(&str) -> ChcResult,
    oracle: &dyn SatOracle,
) -> PdrResult {
    match run_chc(horn) {
        ChcResult::Invariant(_) => PdrResult::Proved { invariant: vec![] },
        ChcResult::Counterexample(_) => PdrResult::Refuted {
            counterexample: vec![],
        },
        ChcResult::Timeout => ic3(oracle, 1000),
    }
}
