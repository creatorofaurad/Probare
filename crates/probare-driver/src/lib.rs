//! Runs external tools as subprocesses with timeouts and pinned versions.

/// Model representation and parser for SMT-LIB 2 model responses.
pub mod model;
/// Solver answer parser for standard output and exit codes.
pub mod parse;
/// Process runner with timeout and process group management.
pub mod runner;

pub use model::{parse_model, Model, ModelParseError, ModelValue};
pub use parse::{parse_answer, SolverAnswer};
pub use runner::{is_available, run_solver, SolverConfig, SolverKind};

/// External programs Probare shells out to.
pub const REQUIRED_TOOLS: [&str; 3] = ["why3", "z3", "cvc5"];
