//! Result combiner (spec section 6).
//!
//! This is the only crate that can create an [`Outcome::Proved`]. The
//! [`ProvedToken`] inside it has a private field and no public constructor, so
//! no other crate can forge a "proved" result. Keep this crate tiny, pure and
//! exhaustively tested.

#![forbid(unsafe_code)]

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

/// Proof that [`combine_dual_solver`] produced a `Proved` outcome. Cannot be built
/// outside this crate.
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
    if a == S::Unsat && b == S::Unsat {
        return Outcome::Proved(ProvedToken { _private: () });
    }
    if any(S::Sat) {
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

    // Row 1: A or B is Missing or UnapprovedVersion -> ERROR (reason solver_unavailable)
    if matches!(a, SR::Missing | SR::UnapprovedVersion)
        || matches!(b, SR::Missing | SR::UnapprovedVersion)
    {
        return Outcome::Error(ErrorReason::SolverUnavailable);
    }

    // Row 2: A and B both Unsat -> PROVED
    if matches!((a, b), (SR::Unsat, SR::Unsat)) {
        return Outcome::Proved(ProvedToken { _private: () });
    }

    // Row 3: One Unsat and the other Sat(m):
    //   replay(m) = Confirmed    -> REFUTED_CONFIRMED + flag solver_unsound_suspected
    //   replay(m) = NotConfirmed -> SOLVER_DISAGREEMENT
    let split_replay = match (a, b) {
        (SR::Unsat, SR::Sat(_)) => Some(replay_b),
        (SR::Sat(_), SR::Unsat) => Some(replay_a),
        _ => None,
    };
    if let Some(rep) = split_replay {
        return if rep == Some(RR::Confirmed) {
            Outcome::RefutedConfirmed {
                solver_unsound_suspected: true,
            }
        } else {
            Outcome::SolverDisagreement
        };
    }

    // Row 4: At least one Sat (other is Sat/Unknown/Timeout/Crash/Malformed):
    //   any Sat model Confirmed by replay -> REFUTED_CONFIRMED
    //   none Confirmed                    -> POSSIBLE_VIOLATION
    let is_sat_a = matches!(a, SR::Sat(_));
    let is_sat_b = matches!(b, SR::Sat(_));
    if is_sat_a || is_sat_b {
        let confirmed_a = is_sat_a && replay_a == Some(RR::Confirmed);
        let confirmed_b = is_sat_b && replay_b == Some(RR::Confirmed);
        return if confirmed_a || confirmed_b {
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
        return Outcome::Unknown(UnknownReason::NoObligations);
    }

    let preds: [fn(&Outcome) -> bool; 6] = [
        |o| matches!(o, Outcome::RefutedConfirmed { .. } | Outcome::Refuted),
        |o| matches!(o, Outcome::SolverDisagreement),
        |o| matches!(o, Outcome::Error(_)),
        |o| matches!(o, Outcome::Unsupported { .. }),
        |o| matches!(o, Outcome::PossibleViolation),
        |o| matches!(o, Outcome::Unknown(_)),
    ];
    for pred in preds {
        if let Some(o) = outcomes.iter().find(|o| pred(o)) {
            return o.clone();
        }
    }

    // 7. PROVED (only if ALL are Proved and non-empty); otherwise first ProvedSingleSolver.
    if outcomes.iter().all(Outcome::is_proved) {
        Outcome::Proved(ProvedToken { _private: () })
    } else if let Some(single) = outcomes
        .iter()
        .find(|o| matches!(o, Outcome::ProvedSingleSolver { .. }))
    {
        single.clone()
    } else {
        Outcome::Unknown(UnknownReason::SolverUnknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_core::{OpaqueModel, ReplayResult as RR, SolverResult as SR};
    use {
        ErrorReason as E, Outcome as O, ReplayResult as R, SolverAnswer as S, UnknownReason as U,
    };

    fn ev(z3: S, cvc5: S, replay: R) -> Evidence {
        Evidence { z3, cvc5, replay }
    }

    /// Exhaustively checks `combine` over all 6 * 6 * 3 = 108 inputs plus key rows.
    #[test]
    fn combine_exhaustive_soundness_and_table() {
        for &a in &S::ALL {
            for &b in &S::ALL {
                for &r in &R::ALL {
                    let out = combine(&ev(a, b, r));
                    let expect_proved =
                        a == S::Unsat && b == S::Unsat && r != R::ConfirmedViolation;
                    assert_eq!(out.is_proved(), expect_proved, "a={a:?} b={b:?} r={r:?}");
                    if out == O::Refuted {
                        assert_eq!(r, R::ConfirmedViolation);
                        assert!(a == S::Sat || b == S::Sat);
                    }
                    if matches!(a, S::Unknown | S::Timeout | S::Crash | S::Malformed)
                        || matches!(b, S::Unknown | S::Timeout | S::Crash | S::Malformed)
                    {
                        assert!(!out.is_proved());
                    }
                }
            }
        }

        let na = R::NotAttempted;
        let cv = R::ConfirmedViolation;
        let c = |a, b, r, exp| assert_eq!(combine(&ev(a, b, r)), exp);
        c(S::Unsat, S::Sat, na, O::Error(E::SolverDisagreement));
        c(
            S::Unsat,
            S::Malformed,
            na,
            O::Error(E::MalformedSolverOutput),
        );
        c(S::Unsat, S::Unsat, cv, O::Error(E::ReplayContradictsSolver));
        c(S::Sat, S::Sat, cv, O::Refuted);
        c(
            S::Sat,
            S::Sat,
            R::NotReproduced,
            O::Unknown(U::ModelNotReproducible),
        );
        c(S::Unsat, S::Timeout, na, O::Unknown(U::SolverTimeout));
        c(S::Crash, S::Unsat, na, O::Unknown(U::SolverCrash));
        c(S::Unknown, S::Unknown, na, O::Unknown(U::SolverUnknown));
    }

    /// Exhaustively verifies all 8 * 8 * 3 * 3 = 576 dual-solver inputs:
    /// `Proved` requires BOTH Z3 and cvc5 `Unsat` and approved versions; `Missing`/
    /// `UnapprovedVersion` always returns `SolverUnavailable`; exact symmetry holds.
    #[test]
    fn dual_solver_exhaustive_invariants_and_symmetry() {
        let results = [
            SR::Unsat,
            SR::Sat(OpaqueModel::default()),
            SR::Unknown,
            SR::Timeout,
            SR::Crash,
            SR::Malformed,
            SR::Missing,
            SR::UnapprovedVersion,
        ];
        let replays = [None, Some(RR::Confirmed), Some(RR::NotConfirmed)];
        let mut count = 0;

        for a in &results {
            for b in &results {
                for &rep_a in &replays {
                    for &rep_b in &replays {
                        count += 1;
                        let out = combine_dual_solver(a, b, rep_a, rep_b);
                        assert_eq!(out, combine_dual_solver(b, a, rep_b, rep_a));
                        assert_eq!(out.is_proved(), matches!((a, b), (SR::Unsat, SR::Unsat)));
                        if a.is_unavailable() || b.is_unavailable() {
                            assert_eq!(out, O::Error(E::SolverUnavailable));
                        }
                        if !a.is_sat() && !b.is_sat() {
                            assert!(!matches!(out, O::RefutedConfirmed { .. } | O::Refuted));
                        }
                    }
                }
            }
        }
        assert_eq!(count, 576);
    }

    /// Verifies every row (1..=8) of the dual-solver consensus decision table.
    #[test]
    fn dual_solver_decision_table_rows() {
        let sat = || SR::Sat(OpaqueModel::default());
        let ok = Some(RR::Confirmed);
        let no = Some(RR::NotConfirmed);
        let c0 = |a: SR, b: SR, exp| assert_eq!(combine_dual_solver(&a, &b, None, None), exp);
        let cr = |a: SR, b: SR, ra, rb, exp| assert_eq!(combine_dual_solver(&a, &b, ra, rb), exp);
        let refuted = |unsound| O::RefutedConfirmed {
            solver_unsound_suspected: unsound,
        };

        // Row 1: Missing / UnapprovedVersion precedes Unsat and confirmed Sat
        c0(SR::Missing, SR::Unsat, O::Error(E::SolverUnavailable));
        c0(
            SR::Unsat,
            SR::UnapprovedVersion,
            O::Error(E::SolverUnavailable),
        );
        cr(sat(), SR::Missing, ok, None, O::Error(E::SolverUnavailable));
        // Row 2: Both Unsat -> Proved
        assert!(combine_dual_solver(&SR::Unsat, &SR::Unsat, None, None).is_proved());
        // Row 3: Unsat vs Sat
        cr(SR::Unsat, sat(), None, ok, refuted(true));
        cr(SR::Unsat, sat(), None, no, O::SolverDisagreement);
        c0(sat(), SR::Unsat, O::SolverDisagreement);
        // Row 4: Any Sat (no Unsat)
        cr(sat(), SR::Timeout, ok, None, refuted(false));
        cr(sat(), sat(), no, ok, refuted(false));
        cr(sat(), SR::Timeout, no, None, O::PossibleViolation);
        c0(sat(), SR::Crash, O::PossibleViolation);
        // Row 5: Unsat + Unknown/Timeout -> NoConsensus
        c0(SR::Unsat, SR::Unknown, O::Unknown(U::NoConsensus));
        c0(SR::Timeout, SR::Unsat, O::Unknown(U::NoConsensus));
        // Row 6: Unsat + Crash/Malformed -> Error
        c0(SR::Unsat, SR::Crash, O::Error(E::SolverCrash));
        c0(SR::Malformed, SR::Unsat, O::Error(E::MalformedSolverOutput));
        // Row 7: Both Unknown/Timeout -> Unknown
        c0(SR::Unknown, SR::Unknown, O::Unknown(U::SolverUnknown));
        c0(SR::Unknown, SR::Timeout, O::Unknown(U::SolverTimeout));
        c0(SR::Timeout, SR::Timeout, O::Unknown(U::SolverTimeout));
        // Row 8: Anything else -> Error(Internal)
        c0(SR::Crash, SR::Timeout, O::Error(E::Internal));
        c0(SR::Crash, SR::Crash, O::Error(E::Internal));
    }

    #[test]
    fn aggregate_precedence_matrix_single_solver_and_order_independence() {
        assert_eq!(aggregate(&[]), O::Unknown(U::NoObligations));
        assert!(!aggregate(&[]).is_proved());

        let proved = O::Proved(ProvedToken { _private: () });
        let single = O::ProvedSingleSolver {
            solver: "z3-spacer".to_string(),
            detail: None,
        };
        assert!(!single.is_proved());
        assert_eq!(single.precedence_rank(), 6);
        assert_eq!(single.code(), "proved_single_solver");
        assert_eq!(aggregate(&[proved.clone(), single.clone()]), single);

        let items = [
            O::RefutedConfirmed {
                solver_unsound_suspected: false,
            },
            O::SolverDisagreement,
            O::Error(E::SolverDisagreement),
            O::Unsupported {
                construct: "inline_asm".to_string(),
                span: probare_core::Span::new(10, 20),
            },
            O::PossibleViolation,
            O::Unknown(U::SolverUnknown),
            proved.clone(),
        ];
        for (i, a) in items.iter().enumerate() {
            assert_eq!(a.precedence_rank(), (i + 1) as u8);
            for (j, b) in items.iter().enumerate() {
                assert_eq!(aggregate(&[a.clone(), b.clone()]), items[i.min(j)]);
            }
        }

        // Proved iff all proved; any non-proved outcome prevents Proved.
        assert!(aggregate(&[proved.clone(), proved.clone()]).is_proved());
        for other in &items[..6] {
            assert!(!aggregate(&[proved.clone(), other.clone(), proved.clone()]).is_proved());
        }

        // Order independence across deterministic shuffles + first-reason preservation.
        let mut rng: u64 = 0xdead_beef_1234_5678;
        for _ in 0..40 {
            let mut list = Vec::with_capacity(4);
            for _ in 0..4 {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                list.push(items[(rng as usize) % items.len()].clone());
            }
            let baseline = aggregate(&list);
            let mut shuffled = list;
            for k in (1..shuffled.len()).rev() {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                shuffled.swap(k, (rng as usize) % (k + 1));
            }
            assert_eq!(baseline, aggregate(&shuffled));
        }

        let u1 = O::Unknown(U::SolverTimeout);
        let u2 = O::Unknown(U::SolverCrash);
        assert_eq!(aggregate(&[u1.clone(), u2.clone()]), u1);
        assert_eq!(aggregate(&[u2, u1]), O::Unknown(U::SolverCrash));
        assert_eq!(O::Refuted.code(), "refuted");
        assert_eq!(proved.code(), "proved");
    }
}
