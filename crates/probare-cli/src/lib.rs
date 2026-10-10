//! Probare pipeline and CLI library.

pub mod pipeline;

pub use pipeline::{
    driver_to_verdict_answer, model_value_to_interp_value, report_to_data, verify_function,
    verify_program, verify_source, FunctionResult, MockRunner, ObligationResult, PipelineConfig,
    PipelineError, SolverBackend, VerificationReport,
};
pub use probare_driver::{Model, ModelValue, SolverAnswer};
