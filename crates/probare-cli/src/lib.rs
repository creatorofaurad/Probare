//! Probare pipeline and CLI library.

pub mod isa_check;
pub mod kernel;
pub mod pch;
pub mod pipeline;
pub mod repro;
pub mod synthesize;
pub mod verify;

pub use pipeline::{
    driver_to_verdict_answer, model_value_to_interp_value, report_to_data, verify_function,
    verify_function_with_assumptions, verify_program, verify_program_with_assumptions,
    verify_source, verify_source_with_assumptions, FunctionResult, MockRunner, ObligationResult,
    PipelineConfig, PipelineError, SolverBackend, VerificationReport,
};
pub use probare_driver::{Model, ModelValue, SolverAnswer};

/// Public CLI exit codes and outcome mapping.
pub mod exit {
    use probare_verdict::Outcome;

    /// Property holds; all obligations proved.
    pub const PROVED: u8 = 0;
    /// Counter-example confirmed; property refuted.
    pub const REFUTED: u8 = 10;
    /// Solver or verification inconclusive.
    pub const UNKNOWN: u8 = 11;
    /// Semantic, solver disagreement, or pipeline error.
    pub const ERROR: u8 = 20;
    /// Usage or invocation error.
    pub const USAGE: u8 = 64;

    /// Maps a verification Outcome to its standard CLI exit code.
    /// Exposes no wildcard arm so new variants trigger a compile error.
    pub fn exit_code_for(outcome: &Outcome) -> u8 {
        match outcome {
            Outcome::Proved(_) => PROVED,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted => REFUTED,
            Outcome::Unknown(_)
            | Outcome::PossibleViolation
            | Outcome::ProvedSingleSolver { .. } => UNKNOWN,
            Outcome::Error(_) | Outcome::Unsupported { .. } | Outcome::SolverDisagreement => ERROR,
        }
    }
}
