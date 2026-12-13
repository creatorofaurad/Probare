//! Foundation types for solver results and concrete replay outcomes.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opaque_model_constructors() {
        assert_eq!(OpaqueModel::default().raw, "");
        assert_eq!(OpaqueModel::new("x = 42").raw, "x = 42");
    }

    #[test]
    fn test_solver_result_predicates_partition_variants() {
        let cases = [
            (SolverResult::Unsat, (true, false, false, false, false)),
            (
                SolverResult::Sat(OpaqueModel::new("x=1")),
                (false, true, false, false, false),
            ),
            (SolverResult::Unknown, (false, false, false, false, true)),
            (SolverResult::Timeout, (false, false, false, false, true)),
            (SolverResult::Crash, (false, false, false, true, false)),
            (SolverResult::Malformed, (false, false, false, true, false)),
            (SolverResult::Missing, (false, false, true, false, false)),
            (
                SolverResult::UnapprovedVersion,
                (false, false, true, false, false),
            ),
        ];

        for (res, expected) in cases {
            assert_eq!(
                (
                    res.is_unsat(),
                    res.is_sat(),
                    res.is_unavailable(),
                    res.is_fault(),
                    res.is_inconclusive(),
                ),
                expected,
                "predicate mismatch for {res:?}"
            );
        }
    }

    #[test]
    fn test_replay_result_variants() {
        assert_ne!(ReplayResult::Confirmed, ReplayResult::NotConfirmed);
        assert_eq!(ReplayResult::Confirmed, ReplayResult::Confirmed);
    }
}
