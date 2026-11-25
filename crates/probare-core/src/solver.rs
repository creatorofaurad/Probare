//! Foundation types for solver results, replay outcomes, and the 5-solver Pantheon.

use std::fmt;

/// Number of independent solvers in the Probare Vector B Pantheon.
pub const PANTHEON_SOLVER_COUNT: usize = 5;

/// Opaque counterexample model holder in core.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpaqueModel {
    /// Raw representation or identifier of the counter-model bindings.
    pub raw: String,
}

impl OpaqueModel {
    /// Creates a new opaque model with the given raw string representation.
    pub fn new(raw: impl Into<String>) -> Self {
        Self { raw: raw.into() }
    }
}

/// What one solver returned for a verification query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverResult {
    /// Negated VC unsatisfiable (the property holds).
    Unsat,
    /// Counter-example found with extracted variable assignments.
    Sat(OpaqueModel),
    /// Solver gave up with `unknown`.
    Unknown,
    /// Solver execution timed out.
    Timeout,
    /// Solver process crashed or exited abnormally.
    Crash,
    /// Solver output could not be understood or parsed.
    Malformed,
    /// Required solver executable is not found.
    Missing,
    /// Solver version or binary hash does not match the approved manifest.
    UnapprovedVersion,
}

impl SolverResult {
    /// Returns `true` if this solver proved the obligation (`Unsat`).
    pub const fn is_unsat(&self) -> bool {
        matches!(self, Self::Unsat)
    }

    /// Returns `true` if this solver produced a counterexample (`Sat`).
    pub const fn is_sat(&self) -> bool {
        matches!(self, Self::Sat(_))
    }

    /// Returns `true` if the solver was unavailable (`Missing` or `UnapprovedVersion`).
    pub const fn is_unavailable(&self) -> bool {
        matches!(self, Self::Missing | Self::UnapprovedVersion)
    }

    /// Returns `true` if the solver faulted (`Crash` or `Malformed`).
    pub const fn is_fault(&self) -> bool {
        matches!(self, Self::Crash | Self::Malformed)
    }

    /// Returns `true` if the solver was inconclusive (`Unknown` or `Timeout`).
    pub const fn is_inconclusive(&self) -> bool {
        matches!(self, Self::Unknown | Self::Timeout)
    }
}

/// Result of replaying a solver model in the reference interpreter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplayResult {
    /// Concrete execution reached an error state or violated specification.
    Confirmed,
    /// Concrete execution did not reproduce a violation.
    NotConfirmed,
}

/// Canonical solver slot in the 5-solver Pantheon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PantheonSlot {
    /// Slot 0: Z3 (primary QF_BV / QF_ABV / HORN + Spacer).
    Z3 = 0,
    /// Slot 1: cvc5 (primary QF_BV / QF_ABV / quantifiers / CHC).
    Cvc5 = 1,
    /// Slot 2: Bitwuzla (QF_BV / QF_ABV bit-vector specialist).
    Bitwuzla = 2,
    /// Slot 3: Craig interpolator backend (OpenSMT local default or MathSAT5).
    Interpolator = 3,
    /// Slot 4: Yices 2 (high-speed QF_BV and linear arithmetic SMT-LIB2 solver).
    Yices2 = 4,
}

impl PantheonSlot {
    /// All 5 Pantheon solver slots in deterministic canonical order.
    pub const ALL: [PantheonSlot; PANTHEON_SOLVER_COUNT] = [
        PantheonSlot::Z3,
        PantheonSlot::Cvc5,
        PantheonSlot::Bitwuzla,
        PantheonSlot::Interpolator,
        PantheonSlot::Yices2,
    ];

    /// Zero-based array index of this solver slot (`0..5`).
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Canonical lowercase identifier for this slot.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Z3 => "z3",
            Self::Cvc5 => "cvc5",
            Self::Bitwuzla => "bitwuzla",
            Self::Interpolator => "opensmt",
            Self::Yices2 => "yices-smt2",
        }
    }

    /// Short description of this solver's role in the Pantheon.
    pub const fn role(self) -> &'static str {
        match self {
            Self::Z3 => "Primary QF_BV/QF_ABV/HORN (Spacer)",
            Self::Cvc5 => "Primary QF_BV/QF_ABV + Quantifiers/CHC",
            Self::Bitwuzla => "QF_BV/QF_ABV Bitvector Specialist",
            Self::Interpolator => "Craig Interpolation (OpenSMT / MathSAT5)",
            Self::Yices2 => "QF_BV + Linear Arithmetic Speed Specialist",
        }
    }
}

impl fmt::Display for PantheonSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

/// Fixed-size array of results from all 5 Pantheon solvers in canonical slot order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantheonSolverResults {
    /// Results indexed by [`PantheonSlot::index`].
    pub results: [SolverResult; PANTHEON_SOLVER_COUNT],
}

impl PantheonSolverResults {
    /// Wraps a 5-element `[SolverResult; 5]` array into a [`PantheonSolverResults`].
    pub fn new(results: [SolverResult; PANTHEON_SOLVER_COUNT]) -> Self {
        Self { results }
    }

    /// Returns the result for a specific [`PantheonSlot`].
    pub fn get(&self, slot: PantheonSlot) -> &SolverResult {
        &self.results[slot.index()]
    }

    /// Returns a slice of all 5 solver results in canonical order.
    pub fn as_slice(&self) -> &[SolverResult; PANTHEON_SOLVER_COUNT] {
        &self.results
    }

    /// Counts how many solvers returned `Unsat`.
    pub fn count_unsat(&self) -> u8 {
        self.results.iter().filter(|r| r.is_unsat()).count() as u8
    }

    /// Counts how many solvers returned `Sat(_)`.
    pub fn count_sat(&self) -> u8 {
        self.results.iter().filter(|r| r.is_sat()).count() as u8
    }

    /// Counts how many solvers returned `Unknown` or `Timeout`.
    pub fn count_inconclusive(&self) -> u8 {
        self.results.iter().filter(|r| r.is_inconclusive()).count() as u8
    }

    /// Counts how many solvers returned `Crash` or `Malformed`.
    pub fn count_faults(&self) -> u8 {
        self.results.iter().filter(|r| r.is_fault()).count() as u8
    }

    /// Counts how many solvers returned `Missing` or `UnapprovedVersion`.
    pub fn count_unavailable(&self) -> u8 {
        self.results.iter().filter(|r| r.is_unavailable()).count() as u8
    }

    /// Returns `true` if at least one solver returned `Timeout`.
    pub fn any_timeout(&self) -> bool {
        self.results
            .iter()
            .any(|r| matches!(r, SolverResult::Timeout))
    }

    /// Returns `true` if at least one solver returned `Crash`.
    pub fn any_crash(&self) -> bool {
        self.results
            .iter()
            .any(|r| matches!(r, SolverResult::Crash))
    }

    /// Returns `true` if at least one solver returned `Malformed`.
    pub fn any_malformed(&self) -> bool {
        self.results
            .iter()
            .any(|r| matches!(r, SolverResult::Malformed))
    }

    /// Returns the canonical list of slots that returned `Sat`.
    pub fn sat_slots(&self) -> Vec<PantheonSlot> {
        let mut out = Vec::new();
        for slot in PantheonSlot::ALL {
            if self.get(slot).is_sat() {
                out.push(slot);
            }
        }
        out
    }

    /// Computes a 5-bit mask where bit `i` is set iff solver `i` returned `Unsat`.
    pub fn unsat_bitmask(&self) -> u8 {
        let mut mask = 0u8;
        for slot in PantheonSlot::ALL {
            if self.get(slot).is_unsat() {
                mask |= 1u8 << (slot as u8);
            }
        }
        mask
    }

    /// Computes a 5-bit mask where bit `i` is set iff solver `i` returned `Sat`.
    pub fn sat_bitmask(&self) -> u8 {
        let mut mask = 0u8;
        for slot in PantheonSlot::ALL {
            if self.get(slot).is_sat() {
                mask |= 1u8 << (slot as u8);
            }
        }
        mask
    }
}

/// Concrete replay outcome for a single Pantheon solver slot's counterexample model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PantheonReplayOutcome {
    /// Concrete execution confirmed the counterexample violates the property.
    Confirmed,
    /// Concrete execution completed without reproducing a violation.
    NotConfirmed,
    /// Concrete replay could not decide (e.g. unmodeled external state or step budget).
    Indeterminate,
    /// No replay was attempted for this slot.
    NotAttempted,
}

impl PantheonReplayOutcome {
    /// All 4 variants for exhaustive tests.
    pub const ALL: [PantheonReplayOutcome; 4] = [
        PantheonReplayOutcome::Confirmed,
        PantheonReplayOutcome::NotConfirmed,
        PantheonReplayOutcome::Indeterminate,
        PantheonReplayOutcome::NotAttempted,
    ];
}

impl From<ReplayResult> for PantheonReplayOutcome {
    fn from(r: ReplayResult) -> Self {
        match r {
            ReplayResult::Confirmed => Self::Confirmed,
            ReplayResult::NotConfirmed => Self::NotConfirmed,
        }
    }
}

/// Fixed-size array of replay outcomes corresponding to each of the 5 Pantheon slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PantheonReplayOutcomes {
    /// Replay outcomes indexed by [`PantheonSlot::index`].
    pub outcomes: [PantheonReplayOutcome; PANTHEON_SOLVER_COUNT],
}

impl Default for PantheonReplayOutcomes {
    fn default() -> Self {
        Self {
            outcomes: [PantheonReplayOutcome::NotAttempted; PANTHEON_SOLVER_COUNT],
        }
    }
}

impl PantheonReplayOutcomes {
    /// Wraps a 5-element replay outcome array.
    pub const fn new(outcomes: [PantheonReplayOutcome; PANTHEON_SOLVER_COUNT]) -> Self {
        Self { outcomes }
    }

    /// Creates replay outcomes with all 5 slots set to `NotAttempted`.
    pub const fn none_attempted() -> Self {
        Self {
            outcomes: [PantheonReplayOutcome::NotAttempted; PANTHEON_SOLVER_COUNT],
        }
    }

    /// Returns `true` if any slot that returned `Sat` has a `Confirmed` replay.
    pub fn any_sat_confirmed(&self, solvers: &PantheonSolverResults) -> bool {
        for slot in PantheonSlot::ALL {
            if solvers.get(slot).is_sat()
                && self.outcomes[slot.index()] == PantheonReplayOutcome::Confirmed
            {
                return true;
            }
        }
        false
    }

    /// Returns `true` if any slot that returned `Sat` has an `Indeterminate` replay.
    pub fn any_sat_indeterminate(&self, solvers: &PantheonSolverResults) -> bool {
        for slot in PantheonSlot::ALL {
            if solvers.get(slot).is_sat()
                && self.outcomes[slot.index()] == PantheonReplayOutcome::Indeterminate
            {
                return true;
            }
        }
        false
    }
}

/// High-level 5-solver Pantheon consensus verdict with canonical CLI exit codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PantheonVerdict {
    /// Unanimous 5/5 `unsat` across all Pantheon solvers (exit 0).
    Proved,
    /// At least 2 solvers returned `sat` and concrete replay confirmed a violation (exit 10).
    Refuted {
        /// True when one or more solvers returned `unsat` despite confirmed concrete refutation.
        solver_unsound_suspected: bool,
        /// Number of solvers returning `sat` (`2..=5`).
        sat_count: u8,
    },
    /// Exactly 1 `sat`, unconfirmed `sat` models, or solver split without replay (exit 11).
    PossibleViolation {
        /// Number of solvers returning `sat`.
        sat_count: u8,
    },
    /// 2+ solvers returned `sat`, 2+ returned `unsat`, and replay is `Indeterminate` (exit 20).
    SolverDisagreement {
        /// Number of solvers returning `sat` (`2..=3`).
        sat_count: u8,
        /// Number of solvers returning `unsat` (`2..=3`).
        unsat_count: u8,
    },
    /// Inconclusive due to timeout, `unknown`, or non-unanimous `unsat` without `sat` (exit 11).
    Unknown {
        /// Machine-readable reason identifier.
        reason: &'static str,
    },
    /// Solver crash, malformed output, missing/unapproved binary, or replay contradiction (exit 20).
    Error {
        /// Machine-readable reason identifier.
        reason: &'static str,
    },
}

impl PantheonVerdict {
    /// Canonical Probare Vector B process exit code for this verdict.
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Proved => 0,
            Self::Refuted { .. } => 10,
            Self::PossibleViolation { .. } | Self::Unknown { .. } => 11,
            Self::SolverDisagreement { .. } | Self::Error { .. } => 20,
        }
    }

    /// Stable machine-readable verdict code string.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Proved => "proved",
            Self::Refuted { .. } => "refuted",
            Self::PossibleViolation { .. } => "possible_violation",
            Self::SolverDisagreement { .. } => "solver_disagreement",
            Self::Unknown { .. } => "unknown",
            Self::Error { .. } => "error",
        }
    }

    /// Returns `true` iff this verdict is unanimous 5-solver [`PantheonVerdict::Proved`].
    pub const fn is_proved(self) -> bool {
        matches!(self, Self::Proved)
    }
}

impl fmt::Display for PantheonVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pantheon_slot_order_and_masks() {
        assert_eq!(PantheonSlot::ALL.len(), PANTHEON_SOLVER_COUNT);
        for (idx, slot) in PantheonSlot::ALL.iter().enumerate() {
            assert_eq!(slot.index(), idx);
        }

        let res = PantheonSolverResults::new([
            SolverResult::Unsat,
            SolverResult::Sat(OpaqueModel::new("x=1")),
            SolverResult::Unsat,
            SolverResult::Timeout,
            SolverResult::Sat(OpaqueModel::new("x=2")),
        ]);
        assert_eq!(res.count_unsat(), 2);
        assert_eq!(res.count_sat(), 2);
        assert_eq!(res.count_inconclusive(), 1);
        assert_eq!(res.count_faults(), 0);
        assert_eq!(res.count_unavailable(), 0);
        assert_eq!(res.unsat_bitmask(), 0b00101);
        assert_eq!(res.sat_bitmask(), 0b10010);
        assert_eq!(
            res.sat_slots(),
            vec![PantheonSlot::Cvc5, PantheonSlot::Yices2]
        );
    }

    #[test]
    fn test_pantheon_verdict_exit_codes() {
        assert_eq!(PantheonVerdict::Proved.exit_code(), 0);
        assert_eq!(
            PantheonVerdict::Refuted {
                solver_unsound_suspected: false,
                sat_count: 2
            }
            .exit_code(),
            10
        );
        assert_eq!(
            PantheonVerdict::PossibleViolation { sat_count: 1 }.exit_code(),
            11
        );
        assert_eq!(
            PantheonVerdict::Unknown {
                reason: "solver_timeout"
            }
            .exit_code(),
            11
        );
        assert_eq!(
            PantheonVerdict::SolverDisagreement {
                sat_count: 2,
                unsat_count: 2
            }
            .exit_code(),
            20
        );
        assert_eq!(
            PantheonVerdict::Error {
                reason: "solver_crash"
            }
            .exit_code(),
            20
        );
    }
}
