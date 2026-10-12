//! Foundation types for solver results and replay outcomes (T1).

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
    /// Solver version does not match the approved manifest.
    UnapprovedVersion,
}

/// Result of replaying a solver model in the reference interpreter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplayResult {
    /// Concrete execution reached an error state or violated specification.
    Confirmed,
    /// Concrete execution did not reproduce a violation.
    NotConfirmed,
}
