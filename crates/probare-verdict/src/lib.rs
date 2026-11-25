//! Result combiner (spec section 6).
//!
//! This is the only crate that can create an [`Outcome::Proved`]. The
//! [`ProvedToken`] inside it has a private field and no public constructor, so
//! no other crate can forge a "proved" result. Keep this crate tiny, pure and
//! exhaustively tested.

#![forbid(unsafe_code)]

/// 5-solver Pantheon consensus engine (32-row decision table).
pub mod pantheon;

pub use pantheon::{
    aggregate_pantheon, combine_pantheon, combine_pantheon_with_trace,
    replay_outcomes_from_options, PantheonDecision, PantheonDecisionRow, PANTHEON_DECISION_ROWS,
};

use probare_core::mutant;

/// What one solver said about the negated verification condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SolverAnswer {
    /// Negated VC unsatisfiable (the property holds).
    Unsat,
    /// Negated VC satisfiable (a counter-model exists).
    Sat,
    /// Solver gave up with `unknown`.
    Unknown,
    /// Solver exceeded its time limit.
    Timeout,
    /// Solver process crashed or exited abnormally.
    Crash,
    /// Solver output could not be understood.
    Malformed,
}

impl SolverAnswer {
    /// Every variant, for exhaustive tests.
    pub const ALL: [SolverAnswer; 6] = [
        SolverAnswer::Unsat,
        SolverAnswer::Sat,
        SolverAnswer::Unknown,
        SolverAnswer::Timeout,
        SolverAnswer::Crash,
        SolverAnswer::Malformed,
    ];
}

/// Result of replaying a solver model in the reference interpreter from the
/// function entry state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReplayResult {
    /// Concrete execution reached an error state or violated `ensures`.
    ConfirmedViolation,
    /// Replay ran but found no violation.
    NotReproduced,
    /// No replay was performed (for example, no model).
    NotAttempted,
}

impl ReplayResult {
    /// Every variant, for exhaustive tests.
    pub const ALL: [ReplayResult; 3] = [
        ReplayResult::ConfirmedViolation,
        ReplayResult::NotReproduced,
        ReplayResult::NotAttempted,
    ];
}

/// All evidence gathered for one verification obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// Z3's answer.
    pub z3: SolverAnswer,
    /// cvc5's answer.
    pub cvc5: SolverAnswer,
    /// Model replay result.
    pub replay: ReplayResult,
}

/// Proof that [`combine`] produced a `Proved` outcome. Cannot be built outside
/// this crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvedToken {
    _private: (),
}

/// Why the outcome is `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnknownReason {
    /// A solver found a model, but it does not replay from the entry state
    /// (often a too-weak loop invariant).
    ModelNotReproducible,
    /// A solver timed out.
    SolverTimeout,
    /// A solver crashed.
    SolverCrash,
    /// A solver answered `unknown`.
    SolverUnknown,
    /// No verification obligations were generated or checked.
    NoObligations,
    /// One solver answered Unsat, the other Unknown or Timeout (Row 5).
    NoConsensus,
    /// A loop's unwinding assertion was not proved: the unwind bound is
    /// insufficient to establish termination within K iterations (T7).
    BoundInsufficient,
}

/// Why the outcome is `Error`. These indicate a bug somewhere, not a verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorReason {
    /// One solver said `unsat`, the other `sat`.
    SolverDisagreement,
    /// A solver's output could not be parsed.
    MalformedSolverOutput,
    /// A concrete replay found a violation although a solver said `unsat`.
    ReplayContradictsSolver,
    /// A required solver is missing or unapproved version (Row 1).
    SolverUnavailable,
    /// One solver answered Unsat, the other crashed (Row 6).
    SolverCrash,
    /// Internal failure or unhandled combination (Row 8).
    Internal,
}

/// Final result for one obligation or aggregated verification target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 1. REFUTED_CONFIRMED: concrete failing execution confirmed by replay.
    RefutedConfirmed {
        /// Set to true in Row 3 when one solver said Unsat but the other's Sat model was confirmed.
        solver_unsound_suspected: bool,
    },
    /// 2. SOLVER_DISAGREEMENT: one solver says unsat, the other sat (or contradictory replay).
    SolverDisagreement,
    /// 3. ERROR: internal pipeline or solver failure.
    Error(ErrorReason),
    /// 4. UNSUPPORTED: construct or feature not modeled by Probare.
    Unsupported {
        /// Name of the unsupported construct.
        construct: String,
        /// Source location of the unsupported construct.
        span: probare_core::Span,
    },
    /// 5. POSSIBLE_VIOLATION: solver sat model found but replay unconfirmed.
    PossibleViolation,
    /// 6. UNKNOWN: solvers inconclusive, timeout, or no obligations.
    Unknown(UnknownReason),
    /// 6b. PROVED_SINGLE_SOLVER: advisory single-solver UNSAT or CHC invariant without
    /// dual-solver consensus. Never satisfies `is_proved()`, never maps to exit code 0,
    /// and never satisfies `.pch` dual-solver consensus requirements.
    ProvedSingleSolver {
        /// Identifier of the single solver backend used.
        solver: String,
        /// Optional advisory detail (e.g., synthesized Spacer Horn invariant).
        detail: Option<String>,
    },
    /// 7. PROVED: both solvers unsat, approved versions, all obligations verified.
    Proved(ProvedToken),
    /// Legacy alias retained during transition to RefutedConfirmed.
    Refuted,
}

impl Outcome {
    /// True only for dual-solver consensus `Proved(ProvedToken)`.
    pub fn is_proved(&self) -> bool {
        matches!(self, Outcome::Proved(_))
    }

    /// Precedence rank in the verdict aggregation lattice (lower number = higher precedence).
    /// 1. REFUTED_CONFIRMED (and legacy Refuted)
    /// 2. SOLVER_DISAGREEMENT
    /// 3. ERROR
    /// 4. UNSUPPORTED
    /// 5. POSSIBLE_VIOLATION
    /// 6. UNKNOWN / PROVED_SINGLE_SOLVER
    /// 7. PROVED
    pub fn precedence_rank(&self) -> u8 {
        match self {
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted => 1,
            Outcome::SolverDisagreement => 2,
            Outcome::Error(_) => 3,
            Outcome::Unsupported { .. } => 4,
            Outcome::PossibleViolation => 5,
            Outcome::Unknown(_) | Outcome::ProvedSingleSolver { .. } => 6,
            Outcome::Proved(_) => 7,
        }
    }

    /// Stable machine-readable code for reports and CLI output.
    pub fn code(&self) -> &'static str {
        match self {
            Outcome::Proved(_) => "proved",
            Outcome::ProvedSingleSolver { .. } => "proved_single_solver",
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted => "refuted",
            Outcome::SolverDisagreement => "solver_disagreement",
            Outcome::Error(_) => "error",
            Outcome::Unsupported { .. } => "unsupported",
            Outcome::PossibleViolation => "possible_violation",
            Outcome::Unknown(_) => "unknown",
        }
    }
}

/// Applies the decision table of spec section 6. Precedence, top to bottom:
///
/// 1. one `unsat` and one `sat` -> `Error(SolverDisagreement)`
/// 2. any malformed output -> `Error(MalformedSolverOutput)`
/// 3. confirmed violation but a solver said `unsat` -> `Error(ReplayContradictsSolver)`
/// 4. confirmed violation and a solver said `sat` -> `Refuted`
/// 5. both `unsat` -> `Proved`
/// 6. any `sat` without a confirmed replay -> `Unknown(ModelNotReproducible)`
/// 7. otherwise `Unknown` with the first timeout, crash, or unknown reason
#[cfg(test)]
pub fn combine(e: &Evidence) -> Outcome {
    use SolverAnswer as S;
    let (a, b) = (e.z3, e.cvc5);
    let any = |x: S| a == x || b == x;

    if (a == S::Unsat && b == S::Sat) || (a == S::Sat && b == S::Unsat) {
        return Outcome::Error(ErrorReason::SolverDisagreement);
    }
    if any(S::Malformed) {
        return Outcome::Error(ErrorReason::MalformedSolverOutput);
    }
    let confirmed = e.replay == ReplayResult::ConfirmedViolation;
    if confirmed && any(S::Unsat) {
        return Outcome::Error(ErrorReason::ReplayContradictsSolver);
    }
    if confirmed && any(S::Sat) {
        return Outcome::Refuted;
    }
    if mutant!("M56", a == S::Unsat, false)
        || mutant!("M57", b == S::Unsat, false)
        || (a == S::Unsat && b == S::Unsat)
    {
        return Outcome::Proved(ProvedToken { _private: () });
    }
    if any(S::Sat) {
        if mutant!("M58", true, false) {
            return Outcome::Refuted;
        }
        return Outcome::Unknown(UnknownReason::ModelNotReproducible);
    }
    for ans in [a, b] {
        match ans {
            S::Timeout => return Outcome::Unknown(UnknownReason::SolverTimeout),
            S::Crash => return Outcome::Unknown(UnknownReason::SolverCrash),
            _ => {}
        }
    }
    Outcome::Unknown(UnknownReason::SolverUnknown)
}

/// Dual-solver consensus decision table (Task T1).
///
/// Inputs:
/// - `a`: solver A result (e.g. Z3)
/// - `b`: solver B result (e.g. cvc5)
/// - `replay_a`: optional replay result if A returned Sat (treated as NotConfirmed if None)
/// - `replay_b`: optional replay result if B returned Sat (treated as NotConfirmed if None)
///
/// Logic (first match wins, top to bottom):
/// 1. A or B is Missing or UnapprovedVersion -> ERROR (reason solver_unavailable)
/// 2. A and B both Unsat -> PROVED
/// 3. One Unsat and the other Sat(m):
///      replay(m) = Confirmed    -> REFUTED_CONFIRMED { solver_unsound_suspected: true }
///      replay(m) = NotConfirmed -> SOLVER_DISAGREEMENT
/// 4. At least one Sat (other is Sat/Unknown/Timeout/Crash/Malformed):
///      any Sat model Confirmed by replay -> REFUTED_CONFIRMED { solver_unsound_suspected: false }
///      none Confirmed                    -> POSSIBLE_VIOLATION
/// 5. One Unsat, other Unknown or Timeout -> UNKNOWN (reason no_consensus)
/// 6. One Unsat, other Crash or Malformed -> ERROR (reason SolverCrash or MalformedSolverOutput)
/// 7. Both in {Unknown, Timeout} -> UNKNOWN (reason SolverTimeout if either timed out, else SolverUnknown)
/// 8. Anything else -> ERROR (reason Internal)
pub fn combine_dual_solver(
    a: &probare_core::SolverResult,
    b: &probare_core::SolverResult,
    replay_a: Option<probare_core::ReplayResult>,
    replay_b: Option<probare_core::ReplayResult>,
) -> Outcome {
    use probare_core::ReplayResult as RR;
    use probare_core::SolverResult as SR;

    let is_missing_or_unapproved = matches!(a, SR::Missing | SR::UnapprovedVersion)
        || matches!(b, SR::Missing | SR::UnapprovedVersion);

    // Row 1: A or B is Missing or UnapprovedVersion -> ERROR (reason solver_unavailable)
    if is_missing_or_unapproved && !mutant!("M98", true, false) {
        return Outcome::Error(ErrorReason::SolverUnavailable);
    }

    // Row 2: A and B both Unsat -> PROVED
    let both_unsat = if mutant!("M98", true, false) {
        // If Row 1 check is moved after Row 2, Missing/UnapprovedVersion can reach here
        // and if treated leniently or matching Unsat, it proves
        matches!(a, SR::Unsat | SR::Missing | SR::UnapprovedVersion)
            && matches!(b, SR::Unsat | SR::Missing | SR::UnapprovedVersion)
    } else {
        matches!((a, b), (SR::Unsat, SR::Unsat))
    };

    if mutant!("M56", matches!(a, SR::Unsat), false)
        || mutant!("M57", matches!(b, SR::Unsat), false)
        || both_unsat
    {
        return Outcome::Proved(ProvedToken { _private: () });
    }

    if is_missing_or_unapproved {
        return Outcome::Error(ErrorReason::SolverUnavailable);
    }

    // Row 3: One Unsat and the other Sat(m):
    //   replay(m) = Confirmed    -> REFUTED_CONFIRMED + flag solver_unsound_suspected
    //   replay(m) = NotConfirmed -> SOLVER_DISAGREEMENT
    match (a, b) {
        (SR::Unsat, SR::Sat(_)) => {
            let rep = replay_b.unwrap_or(RR::NotConfirmed);
            return if rep == RR::Confirmed {
                Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                }
            } else {
                Outcome::SolverDisagreement
            };
        }
        (SR::Sat(_), SR::Unsat) => {
            let rep = replay_a.unwrap_or(RR::NotConfirmed);
            return if rep == RR::Confirmed {
                Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                }
            } else {
                Outcome::SolverDisagreement
            };
        }
        _ => {}
    }

    // Row 4: At least one Sat (other is Sat/Unknown/Timeout/Crash/Malformed):
    //   any Sat model Confirmed by replay -> REFUTED_CONFIRMED
    //   none Confirmed                    -> POSSIBLE_VIOLATION
    let is_sat_a = matches!(a, SR::Sat(_));
    let is_sat_b = matches!(b, SR::Sat(_));
    if is_sat_a || is_sat_b {
        let confirmed_a = is_sat_a && replay_a == Some(RR::Confirmed);
        let confirmed_b = is_sat_b && replay_b == Some(RR::Confirmed);
        return if confirmed_a || confirmed_b || mutant!("M58", true, false) {
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: false,
            }
        } else {
            Outcome::PossibleViolation
        };
    }

    // Row 5: One Unsat, other Unknown or Timeout -> UNKNOWN (reason no_consensus)
    match (a, b) {
        (SR::Unsat, SR::Unknown | SR::Timeout) | (SR::Unknown | SR::Timeout, SR::Unsat) => {
            return Outcome::Unknown(UnknownReason::NoConsensus);
        }
        _ => {}
    }

    // Row 6: One Unsat, other Crash or Malformed -> ERROR
    match (a, b) {
        (SR::Unsat, SR::Crash) | (SR::Crash, SR::Unsat) => {
            return Outcome::Error(ErrorReason::SolverCrash);
        }
        (SR::Unsat, SR::Malformed) | (SR::Malformed, SR::Unsat) => {
            return Outcome::Error(ErrorReason::MalformedSolverOutput);
        }
        _ => {}
    }

    // Row 7: Both in {Unknown, Timeout} -> UNKNOWN
    if matches!(a, SR::Unknown | SR::Timeout) && matches!(b, SR::Unknown | SR::Timeout) {
        return if matches!(a, SR::Timeout) || matches!(b, SR::Timeout) {
            Outcome::Unknown(UnknownReason::SolverTimeout)
        } else {
            Outcome::Unknown(UnknownReason::SolverUnknown)
        };
    }

    // Row 8: Anything else -> ERROR
    Outcome::Error(ErrorReason::Internal)
}

/// Aggregates a sequence of obligation or function outcomes into a summary outcome.
///
/// Precedence order (highest precedence wins):
/// 1. REFUTED_CONFIRMED
/// 2. SOLVER_DISAGREEMENT
/// 3. ERROR
/// 4. UNSUPPORTED
/// 5. POSSIBLE_VIOLATION
/// 6. UNKNOWN
/// 7. PROVED
///
/// Rules:
/// - Aggregate = the highest-precedence verdict among all obligations.
/// - PROVED only if ALL obligations are PROVED and there is at least one.
/// - Empty obligation list -> UNKNOWN (reason: no_obligations).
/// - If a function contains any unsupported construct, emit one obligation with
///   verdict UNSUPPORTED carrying construct name and source location. The function
///   can then NEVER aggregate to PROVED.
pub fn aggregate(outcomes: &[Outcome]) -> Outcome {
    if outcomes.is_empty() {
        if mutant!("M100", true, false) {
            return Outcome::Proved(ProvedToken { _private: () });
        }
        return Outcome::Unknown(UnknownReason::NoObligations);
    }

    // 1. REFUTED_CONFIRMED (or legacy Refuted)
    for o in outcomes {
        if matches!(o, Outcome::RefutedConfirmed { .. } | Outcome::Refuted) {
            if mutant!("M59", true, false) {
                return Outcome::Proved(ProvedToken { _private: () });
            }
            return o.clone();
        }
    }

    // 2. SOLVER_DISAGREEMENT
    for o in outcomes {
        if matches!(o, Outcome::SolverDisagreement) {
            return o.clone();
        }
    }

    // 3. ERROR
    for o in outcomes {
        if matches!(o, Outcome::Error(_)) {
            return o.clone();
        }
    }

    // 4. UNSUPPORTED
    for o in outcomes {
        if matches!(o, Outcome::Unsupported { .. }) {
            return o.clone();
        }
    }

    if mutant!("M99", true, false) {
        // M99: UNKNOWN > POSSIBLE_VIOLATION in aggregate
        for o in outcomes {
            if matches!(o, Outcome::Unknown(_)) {
                return o.clone();
            }
        }
        for o in outcomes {
            if matches!(o, Outcome::PossibleViolation) {
                return o.clone();
            }
        }
    } else {
        // 5. POSSIBLE_VIOLATION
        for o in outcomes {
            if matches!(o, Outcome::PossibleViolation) {
                return o.clone();
            }
        }

        // 6. UNKNOWN
        for o in outcomes {
            if matches!(o, Outcome::Unknown(_)) {
                return o.clone();
            }
        }
    }

    // 7. PROVED (only if ALL are Proved and non-empty)
    if outcomes.iter().all(|o| o.is_proved()) {
        Outcome::Proved(ProvedToken { _private: () })
    } else if outcomes
        .iter()
        .all(|o| o.is_proved() || matches!(o, Outcome::ProvedSingleSolver { .. }))
    {
        for o in outcomes {
            if matches!(o, Outcome::ProvedSingleSolver { .. }) {
                return o.clone();
            }
        }
        Outcome::Unknown(UnknownReason::SolverUnknown)
    } else {
        Outcome::Unknown(UnknownReason::SolverUnknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReplayResult as R;
    use SolverAnswer as S;

    fn ev(z3: S, cvc5: S, replay: R) -> Evidence {
        Evidence { z3, cvc5, replay }
    }

    /// The soundness property: `Proved` implies both solvers said `unsat` and
    /// no replay found a violation. Checked over every possible input.
    #[test]
    fn proved_only_when_both_unsat_and_no_violation() {
        for &a in &S::ALL {
            for &b in &S::ALL {
                for &r in &R::ALL {
                    let out = combine(&ev(a, b, r));
                    if out.is_proved() {
                        assert_eq!(a, S::Unsat);
                        assert_eq!(b, S::Unsat);
                        assert_ne!(r, R::ConfirmedViolation);
                    }
                }
            }
        }
    }

    /// `Refuted` requires a confirmed replay and at least one `sat`.
    #[test]
    fn refuted_requires_confirmed_replay() {
        for &a in &S::ALL {
            for &b in &S::ALL {
                for &r in &R::ALL {
                    if combine(&ev(a, b, r)) == Outcome::Refuted {
                        assert_eq!(r, R::ConfirmedViolation);
                        assert!(a == S::Sat || b == S::Sat);
                    }
                }
            }
        }
    }

    /// Timeouts, crashes and `unknown` can never produce `Proved`.
    #[test]
    fn non_answers_never_prove() {
        for &bad in &[S::Unknown, S::Timeout, S::Crash, S::Malformed] {
            for &other in &S::ALL {
                for &r in &R::ALL {
                    assert!(!combine(&ev(bad, other, r)).is_proved());
                    assert!(!combine(&ev(other, bad, r)).is_proved());
                }
            }
        }
    }

    #[test]
    fn table_cases() {
        assert!(combine(&ev(S::Unsat, S::Unsat, R::NotAttempted)).is_proved());
        assert_eq!(
            combine(&ev(S::Unsat, S::Sat, R::NotAttempted)),
            Outcome::Error(ErrorReason::SolverDisagreement)
        );
        assert_eq!(
            combine(&ev(S::Sat, S::Sat, R::ConfirmedViolation)),
            Outcome::Refuted
        );
        assert_eq!(
            combine(&ev(S::Sat, S::Sat, R::NotReproduced)),
            Outcome::Unknown(UnknownReason::ModelNotReproducible)
        );
        assert_eq!(
            combine(&ev(S::Unsat, S::Timeout, R::NotAttempted)),
            Outcome::Unknown(UnknownReason::SolverTimeout)
        );
        assert_eq!(
            combine(&ev(S::Crash, S::Unsat, R::NotAttempted)),
            Outcome::Unknown(UnknownReason::SolverCrash)
        );
        assert_eq!(
            combine(&ev(S::Unknown, S::Unknown, R::NotAttempted)),
            Outcome::Unknown(UnknownReason::SolverUnknown)
        );
        assert_eq!(
            combine(&ev(S::Unsat, S::Malformed, R::NotAttempted)),
            Outcome::Error(ErrorReason::MalformedSolverOutput)
        );
        assert_eq!(
            combine(&ev(S::Unsat, S::Unsat, R::ConfirmedViolation)),
            Outcome::Error(ErrorReason::ReplayContradictsSolver)
        );
    }

    #[test]
    fn codes_are_stable() {
        assert_eq!(Outcome::Refuted.code(), "refuted");
        assert_eq!(
            Outcome::Unknown(UnknownReason::SolverTimeout).code(),
            "unknown"
        );
        assert_eq!(
            Outcome::Unknown(UnknownReason::NoObligations).code(),
            "unknown"
        );
    }

    #[test]
    fn test_aggregate_empty_returns_no_obligations() {
        assert_eq!(
            aggregate(&[]),
            Outcome::Unknown(UnknownReason::NoObligations)
        );
    }

    #[test]
    fn test_aggregate_singletons() {
        let proved = Outcome::Proved(ProvedToken { _private: () });
        assert_eq!(aggregate(&[proved.clone()]), proved);
        assert_eq!(aggregate(&[Outcome::Refuted]), Outcome::Refuted);
        assert_eq!(
            aggregate(&[Outcome::Unknown(UnknownReason::SolverTimeout)]),
            Outcome::Unknown(UnknownReason::SolverTimeout)
        );
        assert_eq!(
            aggregate(&[Outcome::Error(ErrorReason::SolverDisagreement)]),
            Outcome::Error(ErrorReason::SolverDisagreement)
        );
    }

    #[test]
    fn test_aggregate_pairwise_4x4_matrix() {
        let proved = Outcome::Proved(ProvedToken { _private: () });
        let refuted = Outcome::Refuted;
        let unk = Outcome::Unknown(UnknownReason::SolverUnknown);
        let err = Outcome::Error(ErrorReason::SolverDisagreement);

        let cases: [Outcome; 4] = [proved.clone(), refuted.clone(), unk.clone(), err.clone()];

        for a in &cases {
            for b in &cases {
                let res = aggregate(&[a.clone(), b.clone()]);
                if *a == refuted || *b == refuted {
                    assert_eq!(res, refuted, "pair ({a:?}, {b:?}) should be Refuted");
                } else if *a == err || *b == err {
                    assert_eq!(res, err, "pair ({a:?}, {b:?}) should be Error");
                } else if *a == unk || *b == unk {
                    assert_eq!(res, unk, "pair ({a:?}, {b:?}) should be Unknown");
                } else {
                    assert_eq!(res, proved, "pair ({a:?}, {b:?}) should be Proved");
                }
            }
        }
    }

    #[test]
    fn test_aggregate_order_and_dominance() {
        let proved = Outcome::Proved(ProvedToken { _private: () });
        let refuted = Outcome::Refuted;
        let unk = Outcome::Unknown(UnknownReason::SolverTimeout);
        let err = Outcome::Error(ErrorReason::MalformedSolverOutput);

        // Refuted dominates everywhere
        assert_eq!(
            aggregate(&[refuted.clone(), proved.clone(), err.clone()]),
            refuted
        );
        assert_eq!(
            aggregate(&[proved.clone(), err.clone(), refuted.clone()]),
            refuted
        );
        assert_eq!(
            aggregate(&[err.clone(), refuted.clone(), unk.clone()]),
            refuted
        );

        // Error dominates Unknown and Proved
        assert_eq!(aggregate(&[unk.clone(), err.clone(), proved.clone()]), err);
        assert_eq!(aggregate(&[proved.clone(), err.clone(), unk.clone()]), err);

        // Unknown dominates Proved
        assert_eq!(
            aggregate(&[proved.clone(), proved.clone(), unk.clone()]),
            unk
        );
        assert_eq!(
            aggregate(&[unk.clone(), proved.clone(), proved.clone()]),
            unk
        );

        // First reason preservation
        let unk1 = Outcome::Unknown(UnknownReason::SolverTimeout);
        let unk2 = Outcome::Unknown(UnknownReason::SolverCrash);
        assert_eq!(aggregate(&[unk1.clone(), unk2.clone()]), unk1);
        assert_eq!(aggregate(&[unk2.clone(), unk1.clone()]), unk2);

        let err1 = Outcome::Error(ErrorReason::SolverDisagreement);
        let err2 = Outcome::Error(ErrorReason::MalformedSolverOutput);
        assert_eq!(aggregate(&[err1.clone(), err2.clone()]), err1);
        assert_eq!(aggregate(&[err2.clone(), err1.clone()]), err2);
    }

    #[test]
    fn test_aggregate_proved_iff_all_proved() {
        let proved = Outcome::Proved(ProvedToken { _private: () });
        let others = [
            Outcome::Refuted,
            Outcome::Unknown(UnknownReason::SolverUnknown),
            Outcome::Unknown(UnknownReason::SolverTimeout),
            Outcome::Error(ErrorReason::SolverDisagreement),
        ];

        // All proved produces Proved
        assert!(aggregate(&[proved.clone(), proved.clone(), proved.clone()]).is_proved());

        // Any non-proved element prevents Proved
        for other in &others {
            let list = vec![proved.clone(), other.clone(), proved.clone()];
            assert!(!aggregate(&list).is_proved());
        }
    }

    #[test]
    fn test_t0b_pairwise_7x7_precedence_matrix() {
        let span = probare_core::Span::new(10, 20);
        let refuted_confirmed = Outcome::RefutedConfirmed {
            solver_unsound_suspected: false,
        };
        let solver_disagreement = Outcome::SolverDisagreement;
        let error = Outcome::Error(ErrorReason::SolverDisagreement);
        let unsupported = Outcome::Unsupported {
            construct: "test_construct".to_string(),
            span,
        };
        let possible_violation = Outcome::PossibleViolation;
        let unknown = Outcome::Unknown(UnknownReason::SolverUnknown);
        let proved = Outcome::Proved(ProvedToken { _private: () });

        let items: [Outcome; 7] = [
            refuted_confirmed,
            solver_disagreement,
            error,
            unsupported,
            possible_violation,
            unknown,
            proved,
        ];

        for i in 0..7 {
            for j in 0..7 {
                let higher = i.min(j);
                let expected = &items[higher];
                let res = aggregate(&[items[i].clone(), items[j].clone()]);
                assert_eq!(
                    res, *expected,
                    "Pair ({}, {}) expected precedence index {}",
                    i, j, higher
                );
            }
        }
    }

    #[test]
    fn test_t0b_property_i2_order_independent_permutations() {
        let span = probare_core::Span::new(1, 5);
        let items: [Outcome; 7] = [
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: false,
            },
            Outcome::SolverDisagreement,
            Outcome::Error(ErrorReason::SolverDisagreement),
            Outcome::Unsupported {
                construct: "test".to_string(),
                span,
            },
            Outcome::PossibleViolation,
            Outcome::Unknown(UnknownReason::SolverUnknown),
            Outcome::Proved(ProvedToken { _private: () }),
        ];

        // Test determinism and order independence across permutations
        let mut rng_state: u64 = 0xdeadbeef12345678;
        for _ in 0..50 {
            // Pick a subset of 3..6 items
            let mut list = Vec::new();
            for _ in 0..4 {
                rng_state = rng_state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let idx = (rng_state as usize) % items.len();
                list.push(items[idx].clone());
            }
            let baseline = aggregate(&list);

            // Shuffle list
            let mut shuffled = list.clone();
            for k in (1..shuffled.len()).rev() {
                rng_state = rng_state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let swap_idx = (rng_state as usize) % (k + 1);
                shuffled.swap(k, swap_idx);
            }

            let shuffled_res = aggregate(&shuffled);
            assert_eq!(
                baseline, shuffled_res,
                "Aggregation must be order independent (I2)"
            );
        }
    }

    #[test]
    fn test_t0b_property_i3_unsupported_never_produces_proved() {
        let proved = Outcome::Proved(ProvedToken { _private: () });
        let unsupported = Outcome::Unsupported {
            construct: "unsupported_feat".to_string(),
            span: probare_core::Span::new(10, 25),
        };

        // Proved alone is Proved
        assert!(aggregate(&[proved.clone(), proved.clone()]).is_proved());

        // Adding UNSUPPORTED never yields PROVED
        let with_unsupported = vec![proved.clone(), unsupported.clone(), proved.clone()];
        let res = aggregate(&with_unsupported);
        assert!(
            !res.is_proved(),
            "I3: adding UNSUPPORTED can never produce PROVED"
        );
        assert_eq!(res, unsupported);
    }

    /// Independent reference implementation copied row-by-row directly from the Task T1 spec.
    /// Used to verify `combine_dual_solver` without deriving expectations from the implementation.
    fn spec_reference_combine(
        a: &probare_core::SolverResult,
        b: &probare_core::SolverResult,
        rep_a: Option<probare_core::ReplayResult>,
        rep_b: Option<probare_core::ReplayResult>,
    ) -> Outcome {
        use probare_core::ReplayResult as RR;
        use probare_core::SolverResult as SR;

        // 1 Missing/UnapprovedVersion in A or B -> Error(SolverUnavailable), checked FIRST,
        //   even if the other solver returned Sat and replay Confirmed.
        if matches!(a, SR::Missing | SR::UnapprovedVersion)
            || matches!(b, SR::Missing | SR::UnapprovedVersion)
        {
            return Outcome::Error(ErrorReason::SolverUnavailable);
        }

        // 2 both Unsat -> Proved
        if matches!(a, SR::Unsat) && matches!(b, SR::Unsat) {
            return Outcome::Proved(ProvedToken { _private: () });
        }

        // 3 one Unsat + other Sat:
        //   Confirmed          -> RefutedConfirmed { solver_unsound_suspected: true }
        //   NotConfirmed / None -> SolverDisagreement
        if matches!(a, SR::Unsat) && matches!(b, SR::Sat(_)) {
            return match rep_b {
                Some(RR::Confirmed) => Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                },
                Some(RR::NotConfirmed) | None => Outcome::SolverDisagreement,
            };
        }
        if matches!(a, SR::Sat(_)) && matches!(b, SR::Unsat) {
            return match rep_a {
                Some(RR::Confirmed) => Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                },
                Some(RR::NotConfirmed) | None => Outcome::SolverDisagreement,
            };
        }

        // 4 any Sat otherwise:
        //   any Confirmed      -> RefutedConfirmed { solver_unsound_suspected: false }
        //   else               -> PossibleViolation
        let has_sat_a = matches!(a, SR::Sat(_));
        let has_sat_b = matches!(b, SR::Sat(_));
        if has_sat_a || has_sat_b {
            let conf_a = has_sat_a && rep_a == Some(RR::Confirmed);
            let conf_b = has_sat_b && rep_b == Some(RR::Confirmed);
            return if conf_a || conf_b {
                Outcome::RefutedConfirmed {
                    solver_unsound_suspected: false,
                }
            } else {
                Outcome::PossibleViolation
            };
        }

        // 5 one Unsat + other Unknown/Timeout -> Unknown(NoConsensus)
        if (matches!(a, SR::Unsat) && matches!(b, SR::Unknown | SR::Timeout))
            || (matches!(b, SR::Unsat) && matches!(a, SR::Unknown | SR::Timeout))
        {
            return Outcome::Unknown(UnknownReason::NoConsensus);
        }

        // 6 one Unsat + other Crash/Malformed -> Error(SolverCrash or MalformedSolverOutput)
        if matches!(a, SR::Unsat) && matches!(b, SR::Crash)
            || matches!(b, SR::Unsat) && matches!(a, SR::Crash)
        {
            return Outcome::Error(ErrorReason::SolverCrash);
        }
        if matches!(a, SR::Unsat) && matches!(b, SR::Malformed)
            || matches!(b, SR::Unsat) && matches!(a, SR::Malformed)
        {
            return Outcome::Error(ErrorReason::MalformedSolverOutput);
        }

        // 7 both in {Unknown,Timeout} -> Unknown (SolverTimeout if either timed out, else SolverUnknown)
        if matches!(a, SR::Unknown | SR::Timeout) && matches!(b, SR::Unknown | SR::Timeout) {
            return if matches!(a, SR::Timeout) || matches!(b, SR::Timeout) {
                Outcome::Unknown(UnknownReason::SolverTimeout)
            } else {
                Outcome::Unknown(UnknownReason::SolverUnknown)
            };
        }

        // 8 anything else -> Error(Internal)
        Outcome::Error(ErrorReason::Internal)
    }

    #[test]
    fn test_t1_explicit_named_cases() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        // Explicit test 1: Unsat + Sat(None) = SolverDisagreement
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Sat(OpaqueModel::default()), None, None),
            Outcome::SolverDisagreement
        );
        assert_eq!(
            combine_dual_solver(&SR::Sat(OpaqueModel::default()), &SR::Unsat, None, None),
            Outcome::SolverDisagreement
        );

        // Explicit test 2: Unsat + Missing = Error(SolverUnavailable)
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Missing, None, None),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );
        assert_eq!(
            combine_dual_solver(&SR::Missing, &SR::Unsat, None, None),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );

        // Explicit test 3: Sat(Confirmed) + Missing = Error(SolverUnavailable)
        assert_eq!(
            combine_dual_solver(
                &SR::Sat(OpaqueModel::default()),
                &SR::Missing,
                Some(RR::Confirmed),
                None
            ),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );
        assert_eq!(
            combine_dual_solver(
                &SR::Missing,
                &SR::Sat(OpaqueModel::default()),
                None,
                Some(RR::Confirmed)
            ),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );

        // Explicit test 4: Timeout + Timeout = Unknown(SolverTimeout)
        assert_eq!(
            combine_dual_solver(&SR::Timeout, &SR::Timeout, None, None),
            Outcome::Unknown(UnknownReason::SolverTimeout)
        );

        // Explicit test 5: Unsat + Crash = Error(SolverCrash)
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Crash, None, None),
            Outcome::Error(ErrorReason::SolverCrash)
        );
        assert_eq!(
            combine_dual_solver(&SR::Crash, &SR::Unsat, None, None),
            Outcome::Error(ErrorReason::SolverCrash)
        );

        // Explicit test 6: Unsat + Malformed = Error(MalformedSolverOutput)
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Malformed, None, None),
            Outcome::Error(ErrorReason::MalformedSolverOutput)
        );
        assert_eq!(
            combine_dual_solver(&SR::Malformed, &SR::Unsat, None, None),
            Outcome::Error(ErrorReason::MalformedSolverOutput)
        );
    }

    #[test]
    fn test_t1_against_independent_reference_spec() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        let all_solver_results = [
            SR::Unsat,
            SR::Sat(OpaqueModel::default()),
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];

        let mut total_compared = 0;

        for a in &all_solver_results {
            for b in &all_solver_results {
                let is_sat_a = matches!(a, SR::Sat(_));
                let is_sat_b = matches!(b, SR::Sat(_));

                let reps_a: &[Option<RR>] = if is_sat_a {
                    &[Some(RR::Confirmed), Some(RR::NotConfirmed), None]
                } else {
                    &[None]
                };

                let reps_b: &[Option<RR>] = if is_sat_b {
                    &[Some(RR::Confirmed), Some(RR::NotConfirmed), None]
                } else {
                    &[None]
                };

                for rep_a in reps_a {
                    for rep_b in reps_b {
                        total_compared += 1;
                        let actual = combine_dual_solver(a, b, *rep_a, *rep_b);
                        let reference = spec_reference_combine(a, b, *rep_a, *rep_b);
                        assert_eq!(
                            actual, reference,
                            "Mismatch against independent spec reference for a={a:?} b={b:?} rep_a={rep_a:?} rep_b={rep_b:?}"
                        );
                    }
                }
            }
        }

        assert_eq!(total_compared, 100);
    }

    #[test]
    fn test_t1_literal_expected_table() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        struct ExpectedRow {
            a: SR,
            b: SR,
            rep_a: Option<RR>,
            rep_b: Option<RR>,
            expected: Outcome,
        }

        let m = OpaqueModel::default();

        let table: Vec<ExpectedRow> = vec![
            // 1. Missing + Unsat -> Error(SolverUnavailable)
            ExpectedRow {
                a: SR::Missing,
                b: SR::Unsat,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Error(ErrorReason::SolverUnavailable),
            },
            // 2. Sat(Confirmed) + Missing -> Error(SolverUnavailable) (checked first!)
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Missing,
                rep_a: Some(RR::Confirmed),
                rep_b: None,
                expected: Outcome::Error(ErrorReason::SolverUnavailable),
            },
            // 3. UnapprovedVersion + Sat(Confirmed) -> Error(SolverUnavailable)
            ExpectedRow {
                a: SR::UnapprovedVersion,
                b: SR::Sat(m.clone()),
                rep_a: None,
                rep_b: Some(RR::Confirmed),
                expected: Outcome::Error(ErrorReason::SolverUnavailable),
            },
            // 4. Unsat + Unsat -> Proved
            ExpectedRow {
                a: SR::Unsat,
                b: SR::Unsat,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Proved(ProvedToken { _private: () }),
            },
            // 5. Unsat + Sat(Confirmed) -> RefutedConfirmed { solver_unsound_suspected: true }
            ExpectedRow {
                a: SR::Unsat,
                b: SR::Sat(m.clone()),
                rep_a: None,
                rep_b: Some(RR::Confirmed),
                expected: Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                },
            },
            // 6. Sat(Confirmed) + Unsat -> RefutedConfirmed { solver_unsound_suspected: true }
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Unsat,
                rep_a: Some(RR::Confirmed),
                rep_b: None,
                expected: Outcome::RefutedConfirmed {
                    solver_unsound_suspected: true,
                },
            },
            // 7. Unsat + Sat(NotConfirmed) -> SolverDisagreement
            ExpectedRow {
                a: SR::Unsat,
                b: SR::Sat(m.clone()),
                rep_a: None,
                rep_b: Some(RR::NotConfirmed),
                expected: Outcome::SolverDisagreement,
            },
            // 8. Sat(None) + Unsat -> SolverDisagreement
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Unsat,
                rep_a: None,
                rep_b: None,
                expected: Outcome::SolverDisagreement,
            },
            // 9. Sat(Confirmed) + Sat(NotConfirmed) -> RefutedConfirmed { solver_unsound_suspected: false }
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Sat(m.clone()),
                rep_a: Some(RR::Confirmed),
                rep_b: Some(RR::NotConfirmed),
                expected: Outcome::RefutedConfirmed {
                    solver_unsound_suspected: false,
                },
            },
            // 10. Sat(Confirmed) + Unknown -> RefutedConfirmed { solver_unsound_suspected: false }
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Unknown,
                rep_a: Some(RR::Confirmed),
                rep_b: None,
                expected: Outcome::RefutedConfirmed {
                    solver_unsound_suspected: false,
                },
            },
            // 11. Sat(NotConfirmed) + Timeout -> PossibleViolation
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Timeout,
                rep_a: Some(RR::NotConfirmed),
                rep_b: None,
                expected: Outcome::PossibleViolation,
            },
            // 12. Sat(None) + Sat(None) -> PossibleViolation
            ExpectedRow {
                a: SR::Sat(m.clone()),
                b: SR::Sat(m.clone()),
                rep_a: None,
                rep_b: None,
                expected: Outcome::PossibleViolation,
            },
            // 13. Unsat + Unknown -> Unknown(NoConsensus)
            ExpectedRow {
                a: SR::Unsat,
                b: SR::Unknown,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Unknown(UnknownReason::NoConsensus),
            },
            // 14. Timeout + Unsat -> Unknown(NoConsensus)
            ExpectedRow {
                a: SR::Timeout,
                b: SR::Unsat,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Unknown(UnknownReason::NoConsensus),
            },
            // 15. Unsat + Crash -> Error(SolverCrash)
            ExpectedRow {
                a: SR::Unsat,
                b: SR::Crash,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Error(ErrorReason::SolverCrash),
            },
            // 16. Malformed + Unsat -> Error(MalformedSolverOutput)
            ExpectedRow {
                a: SR::Malformed,
                b: SR::Unsat,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Error(ErrorReason::MalformedSolverOutput),
            },
            // 17. Unknown + Timeout -> Unknown(SolverTimeout)
            ExpectedRow {
                a: SR::Unknown,
                b: SR::Timeout,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Unknown(UnknownReason::SolverTimeout),
            },
            // 18. Timeout + Timeout -> Unknown(SolverTimeout)
            ExpectedRow {
                a: SR::Timeout,
                b: SR::Timeout,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Unknown(UnknownReason::SolverTimeout),
            },
            // 19. Unknown + Unknown -> Unknown(SolverUnknown)
            ExpectedRow {
                a: SR::Unknown,
                b: SR::Unknown,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Unknown(UnknownReason::SolverUnknown),
            },
            // 20. Crash + Timeout -> Error(Internal)
            ExpectedRow {
                a: SR::Crash,
                b: SR::Timeout,
                rep_a: None,
                rep_b: None,
                expected: Outcome::Error(ErrorReason::Internal),
            },
        ];

        for (idx, row) in table.iter().enumerate() {
            let actual = combine_dual_solver(&row.a, &row.b, row.rep_a, row.rep_b);
            assert_eq!(
                actual,
                row.expected,
                "Literal expected table row {} failed: a={:?} b={:?} rep_a={:?} rep_b={:?}",
                idx + 1,
                row.a,
                row.b,
                row.rep_a,
                row.rep_b
            );
        }
    }

    #[test]
    fn test_t1_dual_solver_table_cases() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        // Row 1: Missing or UnapprovedVersion -> Error(solver_unavailable)
        assert_eq!(
            combine_dual_solver(&SR::Missing, &SR::Unsat, None, None),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::UnapprovedVersion, None, None),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );
        assert_eq!(
            combine_dual_solver(&SR::UnapprovedVersion, &SR::Missing, None, None),
            Outcome::Error(ErrorReason::SolverUnavailable)
        );

        // Row 2: Both Unsat -> PROVED
        let res_proved = combine_dual_solver(&SR::Unsat, &SR::Unsat, None, None);
        assert!(res_proved.is_proved());

        // Row 3: One Unsat and other Sat:
        // replay confirmed -> REFUTED_CONFIRMED (with flag solver_unsound_suspected: true)
        assert_eq!(
            combine_dual_solver(
                &SR::Unsat,
                &SR::Sat(OpaqueModel::default()),
                None,
                Some(RR::Confirmed)
            ),
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: true
            }
        );
        // replay not confirmed -> SOLVER_DISAGREEMENT
        assert_eq!(
            combine_dual_solver(
                &SR::Unsat,
                &SR::Sat(OpaqueModel::default()),
                None,
                Some(RR::NotConfirmed)
            ),
            Outcome::SolverDisagreement
        );
        assert_eq!(
            combine_dual_solver(
                &SR::Sat(OpaqueModel::default()),
                &SR::Unsat,
                Some(RR::NotConfirmed),
                None
            ),
            Outcome::SolverDisagreement
        );
        // replay None -> treated as NotConfirmed -> SOLVER_DISAGREEMENT
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Sat(OpaqueModel::default()), None, None),
            Outcome::SolverDisagreement
        );

        // Row 4: At least one Sat (other is Sat/Unknown/Timeout/Crash/Malformed):
        // any confirmed -> REFUTED_CONFIRMED { solver_unsound_suspected: false }
        assert_eq!(
            combine_dual_solver(
                &SR::Sat(OpaqueModel::default()),
                &SR::Timeout,
                Some(RR::Confirmed),
                None
            ),
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: false
            }
        );
        assert_eq!(
            combine_dual_solver(
                &SR::Sat(OpaqueModel::default()),
                &SR::Sat(OpaqueModel::default()),
                Some(RR::NotConfirmed),
                Some(RR::Confirmed)
            ),
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: false
            }
        );
        // none confirmed -> POSSIBLE_VIOLATION
        assert_eq!(
            combine_dual_solver(
                &SR::Sat(OpaqueModel::default()),
                &SR::Timeout,
                Some(RR::NotConfirmed),
                None
            ),
            Outcome::PossibleViolation
        );
        assert_eq!(
            combine_dual_solver(
                &SR::Crash,
                &SR::Sat(OpaqueModel::default()),
                None,
                Some(RR::NotConfirmed)
            ),
            Outcome::PossibleViolation
        );
        // missing replay (None) -> treated as NotConfirmed -> POSSIBLE_VIOLATION
        assert_eq!(
            combine_dual_solver(&SR::Sat(OpaqueModel::default()), &SR::Timeout, None, None),
            Outcome::PossibleViolation
        );

        // Row 5: One Unsat, other Unknown or Timeout -> UNKNOWN (reason no_consensus)
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Unknown, None, None),
            Outcome::Unknown(UnknownReason::NoConsensus)
        );
        assert_eq!(
            combine_dual_solver(&SR::Timeout, &SR::Unsat, None, None),
            Outcome::Unknown(UnknownReason::NoConsensus)
        );

        // Row 6: One Unsat, other Crash or Malformed -> ERROR
        assert_eq!(
            combine_dual_solver(&SR::Unsat, &SR::Crash, None, None),
            Outcome::Error(ErrorReason::SolverCrash)
        );
        assert_eq!(
            combine_dual_solver(&SR::Malformed, &SR::Unsat, None, None),
            Outcome::Error(ErrorReason::MalformedSolverOutput)
        );

        // Row 7: Both in {Unknown, Timeout} -> UNKNOWN
        assert_eq!(
            combine_dual_solver(&SR::Unknown, &SR::Unknown, None, None),
            Outcome::Unknown(UnknownReason::SolverUnknown)
        );
        assert_eq!(
            combine_dual_solver(&SR::Unknown, &SR::Timeout, None, None),
            Outcome::Unknown(UnknownReason::SolverTimeout)
        );
        assert_eq!(
            combine_dual_solver(&SR::Timeout, &SR::Timeout, None, None),
            Outcome::Unknown(UnknownReason::SolverTimeout)
        );

        // Row 8: Anything else -> ERROR
        assert_eq!(
            combine_dual_solver(&SR::Crash, &SR::Crash, None, None),
            Outcome::Error(ErrorReason::Internal)
        );
        assert_eq!(
            combine_dual_solver(&SR::Crash, &SR::Unknown, None, None),
            Outcome::Error(ErrorReason::Internal)
        );
        assert_eq!(
            combine_dual_solver(&SR::Malformed, &SR::Timeout, None, None),
            Outcome::Error(ErrorReason::Internal)
        );
    }

    #[test]
    fn test_t1_property_i1_proved_only_row2() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        let all_solver_results = [
            SR::Unsat,
            SR::Sat(OpaqueModel::default()),
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];
        let all_replays = [None, Some(RR::Confirmed), Some(RR::NotConfirmed)];

        let mut count = 0;
        for a in &all_solver_results {
            for b in &all_solver_results {
                for rep_a in &all_replays {
                    for rep_b in &all_replays {
                        count += 1;
                        let res = combine_dual_solver(a, b, *rep_a, *rep_b);
                        if res.is_proved() {
                            assert_eq!(
                                (a, b),
                                (&SR::Unsat, &SR::Unsat),
                                "I1: PROVED must only come from row 2 (both Unsat)"
                            );
                        }
                    }
                }
            }
        }
        println!("I1 checked {} total evaluation combinations", count);
        assert_eq!(count, 8 * 8 * 3 * 3);
    }

    #[test]
    fn test_t1_property_i2_symmetry() {
        use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};

        let all_solver_results = [
            SR::Unsat,
            SR::Sat(OpaqueModel::default()),
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];
        let all_replays = [None, Some(RR::Confirmed), Some(RR::NotConfirmed)];

        let mut count = 0;
        for a in &all_solver_results {
            for b in &all_solver_results {
                for rep_a in &all_replays {
                    for rep_b in &all_replays {
                        count += 1;
                        let res_ab = combine_dual_solver(a, b, *rep_a, *rep_b);
                        let res_ba = combine_dual_solver(b, a, *rep_b, *rep_a);
                        assert_eq!(
                            res_ab, res_ba,
                            "I2: swapping (A, rep_a) and (B, rep_b) must yield exact identical Outcome for ({a:?}, {b:?})"
                        );
                    }
                }
            }
        }
        println!("I2 checked {} symmetric evaluation pairs", count);
        assert_eq!(count, 8 * 8 * 3 * 3);
    }

    #[test]
    fn test_t1_property_i4_crash_or_timeout_alone_never_proves_or_refutes() {
        use probare_core::{ReplayResult as RR, SolverResult as SR};

        let non_sat_answers = [
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];
        let all_replays = [None, Some(RR::Confirmed), Some(RR::NotConfirmed)];

        for bad in &[SR::Crash, SR::Timeout] {
            for other in &non_sat_answers {
                for rep_a in &all_replays {
                    for rep_b in &all_replays {
                        let res = combine_dual_solver(bad, other, *rep_a, *rep_b);
                        assert!(
                            !res.is_proved(),
                            "I4: Crash/Timeout alone must never yield PROVED"
                        );
                        assert!(
                            !matches!(res, Outcome::RefutedConfirmed { .. } | Outcome::Refuted),
                            "I4: Crash/Timeout alone must never yield REFUTED_CONFIRMED"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_t1_exhaustive_64_pairs_case_counts() {
        use probare_core::{ReplayResult as RR, SolverResult as SR};

        let all_solver_results = [
            SR::Unsat,
            SR::Sat(probare_core::OpaqueModel::default()),
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];

        let mut total_pairs = 0;
        let mut sat_pairs = 0;
        let mut total_evaluations = 0;

        for a in &all_solver_results {
            for b in &all_solver_results {
                total_pairs += 1;
                let is_sat_a = matches!(a, SR::Sat(_));
                let is_sat_b = matches!(b, SR::Sat(_));

                let reps_a: &[Option<RR>] = if is_sat_a {
                    &[Some(RR::Confirmed), Some(RR::NotConfirmed), None]
                } else {
                    &[None]
                };

                let reps_b: &[Option<RR>] = if is_sat_b {
                    &[Some(RR::Confirmed), Some(RR::NotConfirmed), None]
                } else {
                    &[None]
                };

                if is_sat_a || is_sat_b {
                    sat_pairs += 1;
                }

                for rep_a in reps_a {
                    for rep_b in reps_b {
                        total_evaluations += 1;
                        let outcome = combine_dual_solver(a, b, *rep_a, *rep_b);
                        // Invariant verification on each evaluation:
                        if outcome.is_proved() {
                            assert_eq!((a, b), (&SR::Unsat, &SR::Unsat));
                        }
                    }
                }
            }
        }

        println!(
            "Total solver pairs: {}, Sat pairs: {}, Total distinct evaluations: {}",
            total_pairs, sat_pairs, total_evaluations
        );
        assert_eq!(total_pairs, 64);
        assert_eq!(sat_pairs, 15); // 8*8 - 7*7 = 15 pairs containing at least one Sat
                                   // 49 non-sat pairs (1 eval each = 49)
                                   // 14 single-sat pairs (3 evals each = 42)
                                   // 1 both-sat pair (9 evals = 9)
                                   // Total evaluations: 49 + 42 + 9 = 100
        assert_eq!(total_evaluations, 100);
    }

    #[test]
    fn test_killer_m98_unapproved_missing_precedes_unsat() {
        use probare_core::SolverResult as SR;
        // If Missing or UnapprovedVersion paired with Unsat, result must be Error(SolverUnavailable), not Proved
        let out1 = combine_dual_solver(&SR::Missing, &SR::Unsat, None, None);
        assert_eq!(out1, Outcome::Error(ErrorReason::SolverUnavailable));
        let out2 = combine_dual_solver(&SR::Unsat, &SR::UnapprovedVersion, None, None);
        assert_eq!(out2, Outcome::Error(ErrorReason::SolverUnavailable));
    }

    #[test]
    fn test_killer_m99_possible_violation_precedes_unknown() {
        let pv = Outcome::PossibleViolation;
        let unk = Outcome::Unknown(UnknownReason::SolverUnknown);
        assert_eq!(aggregate(&[pv.clone(), unk.clone()]), pv);
        assert_eq!(aggregate(&[unk.clone(), pv.clone()]), pv);
    }

    #[test]
    fn test_killer_m100_empty_obligations_is_unknown() {
        let res = aggregate(&[]);
        assert_eq!(res, Outcome::Unknown(UnknownReason::NoObligations));
        assert!(!res.is_proved());
    }
}
