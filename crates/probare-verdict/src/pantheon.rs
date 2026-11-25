//! 5-Solver Pantheon consensus decision engine (32-row exhaustive table).
//!
//! Replaces dual-solver decision logic for Vector B workflows while preserving
//! [`crate::combine_dual_solver`] for backward compatibility.
//!
//! Soundness invariants enforced by construction inside the `#![forbid(unsafe_code)]` TCB:
//! - `Outcome::Proved(ProvedToken)` is minted ONLY on Row 6 (unanimous 5/5 `Unsat`).
//! - `Outcome::RefutedConfirmed` requires `sat_count >= 2` AND concrete replay confirmation
//!   (`PantheonReplayOutcome::Confirmed`), with zero missing/unapproved/faulted solvers.
//! - `Outcome::SolverDisagreement` fires when `sat_count >= 2`, `unsat_count >= 2`, and
//!   concrete replay is `Indeterminate`.
//! - Any missing, unapproved, crashed, or malformed solver produces `Outcome::Error` (exit 20).

use probare_core::{
    PantheonReplayOutcome, PantheonReplayOutcomes, PantheonSolverResults, PantheonVerdict,
    SolverResult, PANTHEON_SOLVER_COUNT,
};

use crate::{ErrorReason, Outcome, ProvedToken, UnknownReason};

/// Total number of mutually exclusive, collectively exhaustive rows in the Pantheon decision table.
pub const PANTHEON_DECISION_ROWS: usize = 32;

/// Identifier of the exact decision-table row (`1..=32`) matched by [`combine_pantheon_with_trace`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PantheonDecisionRow {
    /// Row 1: `M >= 1, F == 0, S == 0` -> `Error(SolverUnavailable)` (exit 20).
    Row01UnavailableNoFaultOrSat = 1,
    /// Row 2: `M >= 1, (F >= 1 || S >= 1)` -> `Error(SolverUnavailable)` (exit 20).
    Row02UnavailableWithFaultOrSat = 2,
    /// Row 3: `M == 0, F >= 1, malformed && !crash` -> `Error(MalformedSolverOutput)` (exit 20).
    Row03MalformedOnly = 3,
    /// Row 4: `M == 0, F >= 1, crash && !malformed` -> `Error(SolverCrash)` (exit 20).
    Row04CrashOnly = 4,
    /// Row 5: `M == 0, F >= 1, crash && malformed` -> `Error(SolverCrash)` (exit 20).
    Row05CrashAndMalformed = 5,
    /// Row 6: `U == 5` (unanimous 5/5 unsat) -> `Proved(ProvedToken)` (exit 0).
    Row06UnanimousUnsatProved = 6,
    /// Row 7: `S == 5, R == Confirmed` -> `RefutedConfirmed { solver_unsound_suspected: false }` (exit 10).
    Row07UnanimousSatConfirmed = 7,
    /// Row 8: `S in 2..=4, U == 0, N >= 1, R == Confirmed` -> `RefutedConfirmed { solver_unsound_suspected: false }` (exit 10).
    Row08MultiSatWithInconclusiveConfirmed = 8,
    /// Row 9: `S in 2..=4, U == 1, R == Confirmed` -> `RefutedConfirmed { solver_unsound_suspected: true }` (exit 10).
    Row09MultiSatVsSingleUnsatConfirmed = 9,
    /// Row 10: `S == 3, U == 2, R == Confirmed` -> `RefutedConfirmed { solver_unsound_suspected: true }` (exit 10).
    Row10ThreeSatVsTwoUnsatConfirmed = 10,
    /// Row 11: `S == 2, U in 2..=3, R == Confirmed` -> `RefutedConfirmed { solver_unsound_suspected: true }` (exit 10).
    Row11TwoSatVsMultiUnsatConfirmed = 11,
    /// Row 12: `S == 3, U == 2, R == Indeterminate` -> `SolverDisagreement` (exit 20).
    Row12ThreeSatVsTwoUnsatIndeterminate = 12,
    /// Row 13: `S == 2, U == 3, R == Indeterminate` -> `SolverDisagreement` (exit 20).
    Row13TwoSatVsThreeUnsatIndeterminate = 13,
    /// Row 14: `S == 2, U == 2, N == 1, R == Indeterminate` -> `SolverDisagreement` (exit 20).
    Row14TwoSatTwoUnsatOneIncIndeterminate = 14,
    /// Row 15: `S >= 2, U >= 2, R == Unconfirmed` -> `PossibleViolation` (exit 11).
    Row15MultiSatVsMultiUnsatUnconfirmed = 15,
    /// Row 16: `S == 5, R == Indeterminate` -> `PossibleViolation` (exit 11).
    Row16UnanimousSatIndeterminate = 16,
    /// Row 17: `S == 5, R == Unconfirmed` -> `PossibleViolation` (exit 11).
    Row17UnanimousSatUnconfirmed = 17,
    /// Row 18: `S in 2..=4, U == 0, N >= 1, R != Confirmed` -> `PossibleViolation` (exit 11).
    Row18MultiSatWithInconclusiveUnconfirmed = 18,
    /// Row 19: `S in 2..=4, U == 1, R == Indeterminate` -> `PossibleViolation` (exit 11).
    Row19MultiSatVsSingleUnsatIndeterminate = 19,
    /// Row 20: `S in 2..=4, U == 1, R == Unconfirmed` -> `PossibleViolation` (exit 11).
    Row20MultiSatVsSingleUnsatUnconfirmed = 20,
    /// Row 21: `S == 1, U == 4, R == Confirmed` -> `Error(ReplayContradictsSolver)` (exit 20).
    Row21SingleSatConfirmedVsFourUnsat = 21,
    /// Row 22: `S == 1, U in 1..=3, N >= 1, R == Confirmed` -> `Error(ReplayContradictsSolver)` (exit 20).
    Row22SingleSatConfirmedVsPartialUnsat = 22,
    /// Row 23: `S == 1, U == 0, N == 4, R == Confirmed` -> `PossibleViolation` (exit 11, below 2-solver quorum).
    Row23SingleSatConfirmedNoUnsat = 23,
    /// Row 24: `S == 1, U == 4, R != Confirmed` -> `PossibleViolation` (exit 11).
    Row24SingleSatUnconfirmedVsFourUnsat = 24,
    /// Row 25: `S == 1, U in 1..=3, N >= 1, R != Confirmed` -> `PossibleViolation` (exit 11).
    Row25SingleSatUnconfirmedVsPartialUnsat = 25,
    /// Row 26: `S == 1, U == 0, N == 4, R != Confirmed` -> `PossibleViolation` (exit 11).
    Row26SingleSatUnconfirmedNoUnsat = 26,
    /// Row 27: `S == 0, U == 4, N == 1` -> `Unknown(NoConsensus)` (exit 11).
    Row27FourUnsatOneInconclusive = 27,
    /// Row 28: `S == 0, U == 3, N == 2` -> `Unknown(NoConsensus)` (exit 11).
    Row28ThreeUnsatTwoInconclusive = 28,
    /// Row 29: `S == 0, U == 2, N == 3` -> `Unknown(NoConsensus)` (exit 11).
    Row29TwoUnsatThreeInconclusive = 29,
    /// Row 30: `S == 0, U == 1, N == 4` -> `Unknown(NoConsensus)` (exit 11).
    Row30OneUnsatFourInconclusive = 30,
    /// Row 31: `S == 0, U == 0, N == 5, any_timeout` -> `Unknown(SolverTimeout)` (exit 11).
    Row31AllInconclusiveWithTimeout = 31,
    /// Row 32: `S == 0, U == 0, N == 5, !any_timeout` -> `Unknown(SolverUnknown)` (exit 11).
    Row32AllUnknown = 32,
}

impl PantheonDecisionRow {
    /// All 32 decision rows in canonical numeric order (`1..=32`).
    pub const ALL: [PantheonDecisionRow; PANTHEON_DECISION_ROWS] = [
        Self::Row01UnavailableNoFaultOrSat,
        Self::Row02UnavailableWithFaultOrSat,
        Self::Row03MalformedOnly,
        Self::Row04CrashOnly,
        Self::Row05CrashAndMalformed,
        Self::Row06UnanimousUnsatProved,
        Self::Row07UnanimousSatConfirmed,
        Self::Row08MultiSatWithInconclusiveConfirmed,
        Self::Row09MultiSatVsSingleUnsatConfirmed,
        Self::Row10ThreeSatVsTwoUnsatConfirmed,
        Self::Row11TwoSatVsMultiUnsatConfirmed,
        Self::Row12ThreeSatVsTwoUnsatIndeterminate,
        Self::Row13TwoSatVsThreeUnsatIndeterminate,
        Self::Row14TwoSatTwoUnsatOneIncIndeterminate,
        Self::Row15MultiSatVsMultiUnsatUnconfirmed,
        Self::Row16UnanimousSatIndeterminate,
        Self::Row17UnanimousSatUnconfirmed,
        Self::Row18MultiSatWithInconclusiveUnconfirmed,
        Self::Row19MultiSatVsSingleUnsatIndeterminate,
        Self::Row20MultiSatVsSingleUnsatUnconfirmed,
        Self::Row21SingleSatConfirmedVsFourUnsat,
        Self::Row22SingleSatConfirmedVsPartialUnsat,
        Self::Row23SingleSatConfirmedNoUnsat,
        Self::Row24SingleSatUnconfirmedVsFourUnsat,
        Self::Row25SingleSatUnconfirmedVsPartialUnsat,
        Self::Row26SingleSatUnconfirmedNoUnsat,
        Self::Row27FourUnsatOneInconclusive,
        Self::Row28ThreeUnsatTwoInconclusive,
        Self::Row29TwoUnsatThreeInconclusive,
        Self::Row30OneUnsatFourInconclusive,
        Self::Row31AllInconclusiveWithTimeout,
        Self::Row32AllUnknown,
    ];

    /// Returns the 1-based decision table row number (`1..=32`).
    pub const fn row_number(self) -> u8 {
        self as u8
    }
}

/// Complete traceable result of the 5-solver Pantheon consensus evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantheonDecision {
    /// Trusted [`Outcome`] (sole owner of `ProvedToken`).
    pub outcome: Outcome,
    /// Canonical [`PantheonVerdict`] carrying CLI exit code semantics.
    pub verdict: PantheonVerdict,
    /// Exact row (`1..=32`) of the Pantheon decision table that fired.
    pub row: PantheonDecisionRow,
    /// Count of solvers returning `Unsat`.
    pub unsat_count: u8,
    /// Count of solvers returning `Sat`.
    pub sat_count: u8,
    /// Count of solvers returning `Unknown` or `Timeout`.
    pub inconclusive_count: u8,
    /// Count of solvers returning `Crash` or `Malformed`.
    pub fault_count: u8,
    /// Count of solvers returning `Missing` or `UnapprovedVersion`.
    pub unavailable_count: u8,
    /// 5-bit bitmask of solvers returning `Unsat`.
    pub unsat_mask: u8,
    /// 5-bit bitmask of solvers returning `Sat`.
    pub sat_mask: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplaySummary {
    Confirmed,
    Indeterminate,
    Unconfirmed,
}

fn summarize_replay(
    solvers: &PantheonSolverResults,
    replays: &PantheonReplayOutcomes,
) -> ReplaySummary {
    if replays.any_sat_confirmed(solvers) {
        ReplaySummary::Confirmed
    } else if replays.any_sat_indeterminate(solvers) {
        ReplaySummary::Indeterminate
    } else {
        ReplaySummary::Unconfirmed
    }
}

/// Evaluates the 32-row 5-solver Pantheon consensus table and returns the trusted [`Outcome`].
///
/// Only unanimous `Unsat` across all 5 solvers (Row 6) produces [`Outcome::Proved`].
pub fn combine_pantheon(
    results: &[SolverResult; PANTHEON_SOLVER_COUNT],
    replays: &PantheonReplayOutcomes,
) -> Outcome {
    combine_pantheon_with_trace(results, replays).outcome
}

/// Evaluates the 32-row 5-solver Pantheon consensus table with full diagnostic trace.
pub fn combine_pantheon_with_trace(
    results: &[SolverResult; PANTHEON_SOLVER_COUNT],
    replays: &PantheonReplayOutcomes,
) -> PantheonDecision {
    let wrapped = PantheonSolverResults::new(results.clone());
    let u = wrapped.count_unsat();
    let s = wrapped.count_sat();
    let n = wrapped.count_inconclusive();
    let f = wrapped.count_faults();
    let m = wrapped.count_unavailable();
    let unsat_mask = wrapped.unsat_bitmask();
    let sat_mask = wrapped.sat_bitmask();

    let (row, outcome, verdict) = if m >= 1 {
        let row = if f == 0 && s == 0 {
            PantheonDecisionRow::Row01UnavailableNoFaultOrSat
        } else {
            PantheonDecisionRow::Row02UnavailableWithFaultOrSat
        };
        (
            row,
            Outcome::Error(ErrorReason::SolverUnavailable),
            PantheonVerdict::Error {
                reason: "solver_unavailable",
            },
        )
    } else if f >= 1 {
        let any_crash = wrapped.any_crash();
        let any_malformed = wrapped.any_malformed();
        match (any_crash, any_malformed) {
            (false, true) => (
                PantheonDecisionRow::Row03MalformedOnly,
                Outcome::Error(ErrorReason::MalformedSolverOutput),
                PantheonVerdict::Error {
                    reason: "malformed_solver_output",
                },
            ),
            (true, false) => (
                PantheonDecisionRow::Row04CrashOnly,
                Outcome::Error(ErrorReason::SolverCrash),
                PantheonVerdict::Error {
                    reason: "solver_crash",
                },
            ),
            (true, true) => (
                PantheonDecisionRow::Row05CrashAndMalformed,
                Outcome::Error(ErrorReason::SolverCrash),
                PantheonVerdict::Error {
                    reason: "solver_crash_and_malformed",
                },
            ),
            (false, false) => (
                PantheonDecisionRow::Row04CrashOnly,
                Outcome::Error(ErrorReason::Internal),
                PantheonVerdict::Error {
                    reason: "internal_fault",
                },
            ),
        }
    } else {
        // From here on: m == 0 && f == 0, so u + s + n == 5.
        let replay = summarize_replay(&wrapped, replays);
        match s {
            0 => match u {
                5 => (
                    PantheonDecisionRow::Row06UnanimousUnsatProved,
                    Outcome::Proved(ProvedToken { _private: () }),
                    PantheonVerdict::Proved,
                ),
                4 => (
                    PantheonDecisionRow::Row27FourUnsatOneInconclusive,
                    Outcome::Unknown(UnknownReason::NoConsensus),
                    PantheonVerdict::Unknown {
                        reason: "no_consensus_4_of_5",
                    },
                ),
                3 => (
                    PantheonDecisionRow::Row28ThreeUnsatTwoInconclusive,
                    Outcome::Unknown(UnknownReason::NoConsensus),
                    PantheonVerdict::Unknown {
                        reason: "no_consensus_3_of_5",
                    },
                ),
                2 => (
                    PantheonDecisionRow::Row29TwoUnsatThreeInconclusive,
                    Outcome::Unknown(UnknownReason::NoConsensus),
                    PantheonVerdict::Unknown {
                        reason: "no_consensus_2_of_5",
                    },
                ),
                1 => (
                    PantheonDecisionRow::Row30OneUnsatFourInconclusive,
                    Outcome::Unknown(UnknownReason::NoConsensus),
                    PantheonVerdict::Unknown {
                        reason: "no_consensus_1_of_5",
                    },
                ),
                _ => {
                    if wrapped.any_timeout() {
                        (
                            PantheonDecisionRow::Row31AllInconclusiveWithTimeout,
                            Outcome::Unknown(UnknownReason::SolverTimeout),
                            PantheonVerdict::Unknown {
                                reason: "solver_timeout",
                            },
                        )
                    } else {
                        (
                            PantheonDecisionRow::Row32AllUnknown,
                            Outcome::Unknown(UnknownReason::SolverUnknown),
                            PantheonVerdict::Unknown {
                                reason: "solver_unknown",
                            },
                        )
                    }
                }
            },
            1 => match (u, replay) {
                (4, ReplaySummary::Confirmed) => (
                    PantheonDecisionRow::Row21SingleSatConfirmedVsFourUnsat,
                    Outcome::Error(ErrorReason::ReplayContradictsSolver),
                    PantheonVerdict::Error {
                        reason: "replay_contradicts_4_unsat",
                    },
                ),
                (1..=3, ReplaySummary::Confirmed) => (
                    PantheonDecisionRow::Row22SingleSatConfirmedVsPartialUnsat,
                    Outcome::Error(ErrorReason::ReplayContradictsSolver),
                    PantheonVerdict::Error {
                        reason: "replay_contradicts_unsat",
                    },
                ),
                (0, ReplaySummary::Confirmed) => (
                    PantheonDecisionRow::Row23SingleSatConfirmedNoUnsat,
                    Outcome::PossibleViolation,
                    PantheonVerdict::PossibleViolation { sat_count: 1 },
                ),
                (4, _) => (
                    PantheonDecisionRow::Row24SingleSatUnconfirmedVsFourUnsat,
                    Outcome::PossibleViolation,
                    PantheonVerdict::PossibleViolation { sat_count: 1 },
                ),
                (1..=3, _) => (
                    PantheonDecisionRow::Row25SingleSatUnconfirmedVsPartialUnsat,
                    Outcome::PossibleViolation,
                    PantheonVerdict::PossibleViolation { sat_count: 1 },
                ),
                _ => (
                    PantheonDecisionRow::Row26SingleSatUnconfirmedNoUnsat,
                    Outcome::PossibleViolation,
                    PantheonVerdict::PossibleViolation { sat_count: 1 },
                ),
            },
            // Multi-solver SAT (s in 2..=5)
            _ => match replay {
                ReplaySummary::Confirmed => match (s, u) {
                    (5, 0) => (
                        PantheonDecisionRow::Row07UnanimousSatConfirmed,
                        Outcome::RefutedConfirmed {
                            solver_unsound_suspected: false,
                        },
                        PantheonVerdict::Refuted {
                            solver_unsound_suspected: false,
                            sat_count: 5,
                        },
                    ),
                    (2..=4, 0) => (
                        PantheonDecisionRow::Row08MultiSatWithInconclusiveConfirmed,
                        Outcome::RefutedConfirmed {
                            solver_unsound_suspected: false,
                        },
                        PantheonVerdict::Refuted {
                            solver_unsound_suspected: false,
                            sat_count: s,
                        },
                    ),
                    (2..=4, 1) => (
                        PantheonDecisionRow::Row09MultiSatVsSingleUnsatConfirmed,
                        Outcome::RefutedConfirmed {
                            solver_unsound_suspected: true,
                        },
                        PantheonVerdict::Refuted {
                            solver_unsound_suspected: true,
                            sat_count: s,
                        },
                    ),
                    (3, 2) => (
                        PantheonDecisionRow::Row10ThreeSatVsTwoUnsatConfirmed,
                        Outcome::RefutedConfirmed {
                            solver_unsound_suspected: true,
                        },
                        PantheonVerdict::Refuted {
                            solver_unsound_suspected: true,
                            sat_count: 3,
                        },
                    ),
                    _ => (
                        PantheonDecisionRow::Row11TwoSatVsMultiUnsatConfirmed,
                        Outcome::RefutedConfirmed {
                            solver_unsound_suspected: true,
                        },
                        PantheonVerdict::Refuted {
                            solver_unsound_suspected: true,
                            sat_count: s,
                        },
                    ),
                },
                ReplaySummary::Indeterminate => match (s, u) {
                    (3, 2) => (
                        PantheonDecisionRow::Row12ThreeSatVsTwoUnsatIndeterminate,
                        Outcome::SolverDisagreement,
                        PantheonVerdict::SolverDisagreement {
                            sat_count: 3,
                            unsat_count: 2,
                        },
                    ),
                    (2, 3) => (
                        PantheonDecisionRow::Row13TwoSatVsThreeUnsatIndeterminate,
                        Outcome::SolverDisagreement,
                        PantheonVerdict::SolverDisagreement {
                            sat_count: 2,
                            unsat_count: 3,
                        },
                    ),
                    (2, 2) => (
                        PantheonDecisionRow::Row14TwoSatTwoUnsatOneIncIndeterminate,
                        Outcome::SolverDisagreement,
                        PantheonVerdict::SolverDisagreement {
                            sat_count: 2,
                            unsat_count: 2,
                        },
                    ),
                    (5, 0) => (
                        PantheonDecisionRow::Row16UnanimousSatIndeterminate,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: 5 },
                    ),
                    (2..=4, 0) => (
                        PantheonDecisionRow::Row18MultiSatWithInconclusiveUnconfirmed,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: s },
                    ),
                    _ => (
                        PantheonDecisionRow::Row19MultiSatVsSingleUnsatIndeterminate,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: s },
                    ),
                },
                ReplaySummary::Unconfirmed => match (s, u) {
                    (_, 2..=3) => (
                        PantheonDecisionRow::Row15MultiSatVsMultiUnsatUnconfirmed,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: s },
                    ),
                    (5, 0) => (
                        PantheonDecisionRow::Row17UnanimousSatUnconfirmed,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: 5 },
                    ),
                    (2..=4, 0) => (
                        PantheonDecisionRow::Row18MultiSatWithInconclusiveUnconfirmed,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: s },
                    ),
                    _ => (
                        PantheonDecisionRow::Row20MultiSatVsSingleUnsatUnconfirmed,
                        Outcome::PossibleViolation,
                        PantheonVerdict::PossibleViolation { sat_count: s },
                    ),
                },
            },
        }
    };

    PantheonDecision {
        outcome,
        verdict,
        row,
        unsat_count: u,
        sat_count: s,
        inconclusive_count: n,
        fault_count: f,
        unavailable_count: m,
        unsat_mask,
        sat_mask,
    }
}

/// Converts a single legacy [`probare_core::ReplayResult`] array into [`PantheonReplayOutcomes`].
pub fn replay_outcomes_from_options(
    replays: [Option<probare_core::ReplayResult>; PANTHEON_SOLVER_COUNT],
) -> PantheonReplayOutcomes {
    let mut out = [PantheonReplayOutcome::NotAttempted; PANTHEON_SOLVER_COUNT];
    for (idx, item) in replays.into_iter().enumerate() {
        if let Some(r) = item {
            out[idx] = PantheonReplayOutcome::from(r);
        }
    }
    PantheonReplayOutcomes::new(out)
}

/// Aggregates a slice of per-obligation [`PantheonDecision`]s into a single summary [`PantheonVerdict`].
///
/// Strict soundness dominance precedence (highest wins):
/// 1. `Refuted` (exit 10)
/// 2. `SolverDisagreement` (exit 20)
/// 3. `Error` (exit 20)
/// 4. `PossibleViolation` (exit 11)
/// 5. `Unknown` (exit 11)
/// 6. `Proved` (exit 0) — ONLY when non-empty AND every obligation is unanimously `Proved`.
pub fn aggregate_pantheon(decisions: &[PantheonDecision]) -> PantheonVerdict {
    if decisions.is_empty() {
        return PantheonVerdict::Unknown {
            reason: "no_obligations",
        };
    }

    for d in decisions {
        if matches!(d.verdict, PantheonVerdict::Refuted { .. }) {
            return d.verdict;
        }
    }
    for d in decisions {
        if matches!(d.verdict, PantheonVerdict::SolverDisagreement { .. }) {
            return d.verdict;
        }
    }
    for d in decisions {
        if matches!(d.verdict, PantheonVerdict::Error { .. }) {
            return d.verdict;
        }
    }
    for d in decisions {
        if matches!(d.verdict, PantheonVerdict::PossibleViolation { .. }) {
            return d.verdict;
        }
    }
    for d in decisions {
        if matches!(d.verdict, PantheonVerdict::Unknown { .. }) {
            return d.verdict;
        }
    }

    if decisions
        .iter()
        .all(|d| d.outcome.is_proved() && d.verdict.is_proved())
    {
        PantheonVerdict::Proved
    } else {
        PantheonVerdict::Unknown {
            reason: "non_unanimous_aggregate",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use probare_core::OpaqueModel;

    use super::*;

    fn sat() -> SolverResult {
        SolverResult::Sat(OpaqueModel::new("x=42"))
    }

    fn all_variants() -> [SolverResult; 8] {
        [
            SolverResult::Unsat,
            sat(),
            SolverResult::Unknown,
            SolverResult::Timeout,
            SolverResult::Crash,
            SolverResult::Malformed,
            SolverResult::Missing,
            SolverResult::UnapprovedVersion,
        ]
    }

    fn replays_all(o: PantheonReplayOutcome) -> PantheonReplayOutcomes {
        PantheonReplayOutcomes::new([o; PANTHEON_SOLVER_COUNT])
    }

    /// Verifies every single one of the 32 rows directly via a concrete witness vector.
    #[test]
    fn test_all_32_decision_rows_individually() {
        use PantheonDecisionRow as R;
        use PantheonReplayOutcome as Rep;
        use SolverResult as SR;

        let cases: [(R, [SR; 5], PantheonReplayOutcomes, u8); PANTHEON_DECISION_ROWS] = [
            (
                R::Row01UnavailableNoFaultOrSat,
                [SR::Missing, SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotAttempted),
                20,
            ),
            (
                R::Row02UnavailableWithFaultOrSat,
                [
                    SR::UnapprovedVersion,
                    sat(),
                    SR::Unsat,
                    SR::Unsat,
                    SR::Unsat,
                ],
                replays_all(Rep::Confirmed),
                20,
            ),
            (
                R::Row03MalformedOnly,
                [SR::Malformed, SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotAttempted),
                20,
            ),
            (
                R::Row04CrashOnly,
                [SR::Crash, SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotAttempted),
                20,
            ),
            (
                R::Row05CrashAndMalformed,
                [SR::Crash, SR::Malformed, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotAttempted),
                20,
            ),
            (
                R::Row06UnanimousUnsatProved,
                [SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotAttempted),
                0,
            ),
            (
                R::Row07UnanimousSatConfirmed,
                [sat(), sat(), sat(), sat(), sat()],
                replays_all(Rep::Confirmed),
                10,
            ),
            (
                R::Row08MultiSatWithInconclusiveConfirmed,
                [sat(), sat(), SR::Timeout, SR::Unknown, SR::Unknown],
                replays_all(Rep::Confirmed),
                10,
            ),
            (
                R::Row09MultiSatVsSingleUnsatConfirmed,
                [sat(), sat(), sat(), SR::Unsat, SR::Unknown],
                replays_all(Rep::Confirmed),
                10,
            ),
            (
                R::Row10ThreeSatVsTwoUnsatConfirmed,
                [sat(), sat(), sat(), SR::Unsat, SR::Unsat],
                replays_all(Rep::Confirmed),
                10,
            ),
            (
                R::Row11TwoSatVsMultiUnsatConfirmed,
                [sat(), sat(), SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::Confirmed),
                10,
            ),
            (
                R::Row12ThreeSatVsTwoUnsatIndeterminate,
                [sat(), sat(), sat(), SR::Unsat, SR::Unsat],
                replays_all(Rep::Indeterminate),
                20,
            ),
            (
                R::Row13TwoSatVsThreeUnsatIndeterminate,
                [sat(), sat(), SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::Indeterminate),
                20,
            ),
            (
                R::Row14TwoSatTwoUnsatOneIncIndeterminate,
                [sat(), sat(), SR::Unsat, SR::Unsat, SR::Timeout],
                replays_all(Rep::Indeterminate),
                20,
            ),
            (
                R::Row15MultiSatVsMultiUnsatUnconfirmed,
                [sat(), sat(), SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row16UnanimousSatIndeterminate,
                [sat(), sat(), sat(), sat(), sat()],
                replays_all(Rep::Indeterminate),
                11,
            ),
            (
                R::Row17UnanimousSatUnconfirmed,
                [sat(), sat(), sat(), sat(), sat()],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row18MultiSatWithInconclusiveUnconfirmed,
                [sat(), sat(), SR::Timeout, SR::Unknown, SR::Unknown],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row19MultiSatVsSingleUnsatIndeterminate,
                [sat(), sat(), SR::Unsat, SR::Unknown, SR::Unknown],
                replays_all(Rep::Indeterminate),
                11,
            ),
            (
                R::Row20MultiSatVsSingleUnsatUnconfirmed,
                [sat(), sat(), SR::Unsat, SR::Unknown, SR::Unknown],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row21SingleSatConfirmedVsFourUnsat,
                [sat(), SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::Confirmed),
                20,
            ),
            (
                R::Row22SingleSatConfirmedVsPartialUnsat,
                [sat(), SR::Unsat, SR::Unsat, SR::Timeout, SR::Unknown],
                replays_all(Rep::Confirmed),
                20,
            ),
            (
                R::Row23SingleSatConfirmedNoUnsat,
                [sat(), SR::Timeout, SR::Unknown, SR::Unknown, SR::Unknown],
                replays_all(Rep::Confirmed),
                11,
            ),
            (
                R::Row24SingleSatUnconfirmedVsFourUnsat,
                [sat(), SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row25SingleSatUnconfirmedVsPartialUnsat,
                [sat(), SR::Unsat, SR::Timeout, SR::Unknown, SR::Unknown],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row26SingleSatUnconfirmedNoUnsat,
                [sat(), SR::Timeout, SR::Unknown, SR::Unknown, SR::Unknown],
                replays_all(Rep::NotConfirmed),
                11,
            ),
            (
                R::Row27FourUnsatOneInconclusive,
                [SR::Unsat, SR::Unsat, SR::Unsat, SR::Unsat, SR::Timeout],
                replays_all(Rep::NotAttempted),
                11,
            ),
            (
                R::Row28ThreeUnsatTwoInconclusive,
                [SR::Unsat, SR::Unsat, SR::Unsat, SR::Timeout, SR::Unknown],
                replays_all(Rep::NotAttempted),
                11,
            ),
            (
                R::Row29TwoUnsatThreeInconclusive,
                [SR::Unsat, SR::Unsat, SR::Timeout, SR::Unknown, SR::Unknown],
                replays_all(Rep::NotAttempted),
                11,
            ),
            (
                R::Row30OneUnsatFourInconclusive,
                [
                    SR::Unsat,
                    SR::Timeout,
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                ],
                replays_all(Rep::NotAttempted),
                11,
            ),
            (
                R::Row31AllInconclusiveWithTimeout,
                [
                    SR::Timeout,
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                ],
                replays_all(Rep::NotAttempted),
                11,
            ),
            (
                R::Row32AllUnknown,
                [
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                    SR::Unknown,
                ],
                replays_all(Rep::NotAttempted),
                11,
            ),
        ];

        for (expected_row, inputs, rep, expected_exit) in cases {
            let dec = combine_pantheon_with_trace(&inputs, &rep);
            assert_eq!(dec.row, expected_row, "row mismatch for {expected_row:?}");
            assert_eq!(
                dec.verdict.exit_code(),
                expected_exit,
                "exit code mismatch for {expected_row:?}"
            );
            assert_eq!(
                combine_pantheon(&inputs, &rep),
                dec.outcome,
                "combine_pantheon diverged from trace for {expected_row:?}"
            );
        }
    }

    /// Exhaustive soundness proof over all 8^5 * 3 = 98,304 solver/replay combinations.
    #[test]
    fn test_exhaustive_98304_soundness_and_row_coverage() {
        let variants = all_variants();
        let replay_modes = [
            PantheonReplayOutcome::Confirmed,
            PantheonReplayOutcome::Indeterminate,
            PantheonReplayOutcome::NotConfirmed,
        ];

        let mut rows_hit = BTreeSet::new();

        for a in &variants {
            for b in &variants {
                for c in &variants {
                    for d in &variants {
                        for e in &variants {
                            let arr = [a.clone(), b.clone(), c.clone(), d.clone(), e.clone()];
                            let all_unsat = arr.iter().all(SolverResult::is_unsat);
                            let any_unavail = arr.iter().any(SolverResult::is_unavailable);
                            let any_fault = arr.iter().any(SolverResult::is_fault);
                            let sat_count = arr.iter().filter(|r| r.is_sat()).count();
                            let unsat_count = arr.iter().filter(|r| r.is_unsat()).count();

                            for &rep_mode in &replay_modes {
                                let rep = replays_all(rep_mode);
                                let dec = combine_pantheon_with_trace(&arr, &rep);
                                rows_hit.insert(dec.row);

                                // Soundness Invariant 1: PROVED iff all 5 solvers Unsat.
                                assert_eq!(dec.outcome.is_proved(), all_unsat);
                                assert_eq!(dec.verdict.is_proved(), all_unsat);
                                if all_unsat {
                                    assert_eq!(
                                        dec.row,
                                        PantheonDecisionRow::Row06UnanimousUnsatProved
                                    );
                                    assert_eq!(dec.verdict.exit_code(), 0);
                                }

                                // Soundness Invariant 2: REFUTED iff no errors, >= 2 sat, confirmed replay.
                                let expected_refuted = !any_unavail
                                    && !any_fault
                                    && sat_count >= 2
                                    && rep_mode == PantheonReplayOutcome::Confirmed;
                                assert_eq!(
                                    matches!(dec.outcome, Outcome::RefutedConfirmed { .. }),
                                    expected_refuted
                                );
                                if expected_refuted {
                                    assert_eq!(dec.verdict.exit_code(), 10);
                                }

                                // Soundness Invariant 3: SOLVER_DISAGREEMENT iff >=2 sat, >=2 unsat, Indeterminate.
                                let expected_disagreement = !any_unavail
                                    && !any_fault
                                    && sat_count >= 2
                                    && unsat_count >= 2
                                    && rep_mode == PantheonReplayOutcome::Indeterminate;
                                assert_eq!(
                                    matches!(dec.outcome, Outcome::SolverDisagreement),
                                    expected_disagreement
                                );
                                if expected_disagreement {
                                    assert_eq!(dec.verdict.exit_code(), 20);
                                }

                                // Soundness Invariant 4: Any missing/unapproved/crash/malformed => Error (exit 20).
                                if any_unavail || any_fault {
                                    assert!(matches!(dec.outcome, Outcome::Error(_)));
                                    assert_eq!(dec.verdict.exit_code(), 20);
                                }
                            }
                        }
                    }
                }
            }
        }

        assert_eq!(
            rows_hit.len(),
            PANTHEON_DECISION_ROWS,
            "every single one of the 32 Pantheon rows must be reachable"
        );
    }

    #[test]
    fn test_permutation_symmetry() {
        let base = [
            SolverResult::Unsat,
            sat(),
            SolverResult::Unsat,
            sat(),
            SolverResult::Timeout,
        ];
        let rotated = [
            SolverResult::Timeout,
            SolverResult::Unsat,
            sat(),
            SolverResult::Unsat,
            sat(),
        ];
        let rep = replays_all(PantheonReplayOutcome::Indeterminate);
        let d1 = combine_pantheon_with_trace(&base, &rep);
        let d2 = combine_pantheon_with_trace(&rotated, &rep);
        assert_eq!(d1.row, d2.row);
        assert_eq!(d1.outcome, d2.outcome);
        assert_eq!(d1.verdict, d2.verdict);
    }

    #[test]
    fn test_aggregate_pantheon_dominance() {
        assert_eq!(
            aggregate_pantheon(&[]),
            PantheonVerdict::Unknown {
                reason: "no_obligations"
            }
        );

        let proved = combine_pantheon_with_trace(
            &[
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
            ],
            &PantheonReplayOutcomes::none_attempted(),
        );
        let unknown = combine_pantheon_with_trace(
            &[
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Timeout,
            ],
            &PantheonReplayOutcomes::none_attempted(),
        );
        let disagreement = combine_pantheon_with_trace(
            &[
                sat(),
                sat(),
                SolverResult::Unsat,
                SolverResult::Unsat,
                SolverResult::Unsat,
            ],
            &replays_all(PantheonReplayOutcome::Indeterminate),
        );
        let refuted = combine_pantheon_with_trace(
            &[sat(), sat(), sat(), sat(), sat()],
            &replays_all(PantheonReplayOutcome::Confirmed),
        );

        assert_eq!(
            aggregate_pantheon(&[proved.clone(), proved.clone()]),
            PantheonVerdict::Proved
        );
        assert_eq!(
            aggregate_pantheon(&[proved.clone(), unknown.clone()]).exit_code(),
            11
        );
        assert_eq!(
            aggregate_pantheon(&[proved.clone(), disagreement.clone()]).exit_code(),
            20
        );
        assert_eq!(
            aggregate_pantheon(&[proved, unknown, disagreement, refuted]).exit_code(),
            10
        );
    }
}
