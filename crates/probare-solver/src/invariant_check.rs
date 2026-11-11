use crate::{verify_with_pantheon, ConsensusVerdict};

/// Verifies an inductive invariant by discharging three obligations:
/// 1. Initiation:    Pre => Inv
/// 2. Consecution:   Inv /\ Transition => Inv'
/// 3. Safety:        Inv => !Bad
/// Each query is small, independent, and checkable.
pub async fn verify_invariant(
    inv: &str,
    pre: &str,
    transition: &str,
    bad: &str,
) -> InvariantVerdict {
    let initiation_q = format!(
        "(assert (not (=> {} {})))\n(check-sat)", pre, inv
    );
    let consecution_q = format!(
        "(assert (not (=> (and {} {}) {})))\n(check-sat)", inv, transition, inv
    );
    let safety_q = format!(
        "(assert (not (=> {} (not {}))))\n(check-sat)", inv, bad
    );

    let r1 = check_query(&initiation_q).await;
    let r2 = check_query(&consecution_q).await;
    let r3 = check_query(&safety_q).await;

    match (r1, r2, r3) {
        (QueryResult::Valid, QueryResult::Valid, QueryResult::Valid) => {
            InvariantVerdict::Proved
        }
        (QueryResult::Invalid, _, _) => InvariantVerdict::InitiationFailed,
        (_, QueryResult::Invalid, _) => InvariantVerdict::ConsecutionFailed,
        (_, _, QueryResult::Invalid) => InvariantVerdict::SafetyFailed,
        _ => InvariantVerdict::Unknown,
    }
}

async fn check_query(q: &str) -> QueryResult {
    let res = verify_with_pantheon(q.as_bytes()).await;
    match res.verdict {
        ConsensusVerdict::Safe => QueryResult::Valid,      // negation is unsat => valid implication
        ConsensusVerdict::Vulnerable => QueryResult::Invalid, // negation is sat => counterexample
        _ => QueryResult::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvariantVerdict {
    Proved,
    InitiationFailed,
    ConsecutionFailed,
    SafetyFailed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryResult {
    Valid,
    Invalid,
    Unknown,
}
