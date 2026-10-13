//! Machine-readable output: JSON and SARIF (spec section 6).
//!
//! The JSON schema is a public, versioned contract. Changing a field's
//! meaning requires a new schema version, never an in-place edit.

/// JSON emitter implementation.
pub mod json;
/// SARIF 2.1.0 emitter implementation.
pub mod sarif;

pub use json::{emit_json, escape_json};
pub use sarif::emit_sarif;

/// Version of the JSON report schema.
pub const REPORT_SCHEMA_VERSION: &str = "1";

/// Recorded solver information for the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolverReportInfo {
    /// Solver binary name.
    pub name: String,
    /// Detected solver version string, if available.
    pub version: Option<String>,
    /// Whether the solver version is in the approved manifest.
    pub approved: bool,
}

/// Top-level report data for serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportData {
    /// Probare-core spec version implemented.
    pub spec_version: String,
    /// Schema version for the JSON output.
    pub schema_version: String,
    /// Overall verification outcome.
    pub outcome: String,
    /// Optional failure reason if not Proved.
    pub reason: Option<String>,
    /// Whether any function precondition was vacuous (unsatisfiable).
    pub vacuous: bool,
    /// Solvers inspected and their manifest approval status.
    pub solvers: Vec<SolverReportInfo>,
    /// Function-level verification results.
    pub functions: Vec<FunctionData>,
}

/// Function verification data for serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionData {
    /// Function name.
    pub name: String,
    /// Outcome of verifying this function.
    pub outcome: String,
    /// Whether preconditions were vacuous (unsatisfiable).
    pub vacuous: bool,
    /// List of verification obligations.
    pub obligations: Vec<ObligationData>,
}

/// Single obligation verification data for serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObligationData {
    /// Obligation numeric id.
    pub id: usize,
    /// Label identifying rule and construct.
    pub label: String,
    /// Byte start offset of span.
    pub span_start: usize,
    /// Byte end offset of span.
    pub span_end: usize,
    /// Verdict outcome for this obligation.
    pub outcome: String,
    /// Optional failure reason if not Proved.
    pub reason: Option<String>,
    /// Z3 solver answer.
    pub z3_answer: String,
    /// cvc5 solver answer.
    pub cvc5_answer: String,
    /// Model replay outcome.
    pub replay_result: String,
    /// SMT-LIB query or transcript.
    pub solver_text: String,
    /// Optional counter-model JSON.
    pub model_json: Option<String>,
    /// Whether a solver unsoundness is suspected (Row 3: one Unsat, other Sat confirmed by replay).
    pub solver_unsound_suspected: bool,
    /// Parameter names defaulted during replay because they were absent from the obligation's formula.
    pub replay_defaulted_params: Vec<String>,
}
