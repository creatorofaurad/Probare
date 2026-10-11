//! Result combiner (spec section 6).
//!
//! This is the only crate that can create an [`Outcome::Proved`]. The
//! [`ProvedToken`] inside it has a private field and no public constructor, so
//! no other crate can forge a "proved" result. Keep this crate tiny, pure and
//! exhaustively tested.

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
}

/// Final result for one obligation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// Proven: both solvers said `unsat` and nothing contradicts it.
    Proved(ProvedToken),
    /// A concrete failing execution exists.
    Refuted,
    /// Not proven; see the reason.
    Unknown(UnknownReason),
    /// Internal inconsistency; see the reason.
    Error(ErrorReason),
}

impl Outcome {
    /// True only for `Proved`.
    pub fn is_proved(&self) -> bool {
        matches!(self, Outcome::Proved(_))
    }

    /// Stable machine-readable code for reports.
    pub fn code(&self) -> &'static str {
        match self {
            Outcome::Proved(_) => "proved",
            Outcome::Refuted => "refuted",
            Outcome::Unknown(_) => "unknown",
            Outcome::Error(_) => "error",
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

/// Aggregates a sequence of obligation or function outcomes into a summary outcome.
///
/// Precedence rule:
/// 1. Any `Refuted` -> `Refuted`
/// 2. Else any `Error` -> first `Error`
/// 3. Else any `Unknown` -> first `Unknown`
/// 4. Else if empty -> `Unknown(UnknownReason::NoObligations)`
/// 5. Else if all are `Proved` -> `Proved`
/// 6. Else -> `Unknown(UnknownReason::SolverUnknown)`
pub fn aggregate(outcomes: &[Outcome]) -> Outcome {
    if outcomes.is_empty() {
        return Outcome::Unknown(UnknownReason::NoObligations);
    }
    for o in outcomes {
        if matches!(o, Outcome::Refuted) {
            return Outcome::Refuted;
        }
    }
    for o in outcomes {
        if let Outcome::Error(e) = o {
            return Outcome::Error(*e);
        }
    }
    for o in outcomes {
        if let Outcome::Unknown(u) = o {
            return Outcome::Unknown(*u);
        }
    }
    if outcomes.iter().all(|o| o.is_proved()) {
        Outcome::Proved(ProvedToken { _private: () })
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
}
