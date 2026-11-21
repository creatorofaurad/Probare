//! Inductive loop invariant checker via three independent SMT obligations.

use crate::{verify_with_pantheon, ConsensusVerdict};

/// Verifies an inductive invariant by discharging three obligations:
/// 1. Initiation:    `Pre => Inv`
/// 2. Consecution:   `Inv /\ Transition => Inv'`
/// 3. Safety:        `Inv => !Bad`
pub async fn verify_invariant(
    inv: &str,
    pre: &str,
    transition: &str,
    bad: &str,
) -> InvariantVerdict {
    let initiation_q = format!("(assert (not (=> {pre} {inv})))\n(check-sat)");
    let consecution_q = format!("(assert (not (=> (and {inv} {transition}) {inv})))\n(check-sat)");
    let safety_q = format!("(assert (not (=> {inv} (not {bad}))))\n(check-sat)");

    let r1 = check_query(&initiation_q).await;
    let r2 = check_query(&consecution_q).await;
    let r3 = check_query(&safety_q).await;

    match (r1, r2, r3) {
        (QueryResult::Valid, QueryResult::Valid, QueryResult::Valid) => InvariantVerdict::Proved,
        (QueryResult::Invalid, _, _) => InvariantVerdict::InitiationFailed,
        (_, QueryResult::Invalid, _) => InvariantVerdict::ConsecutionFailed,
        (_, _, QueryResult::Invalid) => InvariantVerdict::SafetyFailed,
        _ => InvariantVerdict::Unknown,
    }
}

async fn check_query(q: &str) -> QueryResult {
    let res = verify_with_pantheon(q.as_bytes()).await;
    match res.verdict {
        ConsensusVerdict::Safe => QueryResult::Valid,
        ConsensusVerdict::Vulnerable => QueryResult::Invalid,
        ConsensusVerdict::Divergence => QueryResult::Unknown,
    }
}

/// Outcome of discharging the three inductive invariant obligations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvariantVerdict {
    /// Initiation, consecution, and safety all hold.
    Proved,
    /// Precondition does not imply the candidate invariant.
    InitiationFailed,
    /// Loop step does not preserve the candidate invariant.
    ConsecutionFailed,
    /// Candidate invariant does not exclude bad states.
    SafetyFailed,
    /// Solver ensemble could not decide one or more obligations.
    Unknown,
}

/// Outcome of a single refutation query during invariant checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryResult {
    /// Negated implication is UNSAT (implication holds).
    Valid,
    /// Negated implication is SAT (counterexample exists).
    Invalid,
    /// Solver returned inconclusive or diverged.
    Unknown,
}
