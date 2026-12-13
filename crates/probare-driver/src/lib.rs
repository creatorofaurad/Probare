//! Runs external SMT solvers (Z3 and cvc5) as subprocesses with timeouts,
//! version pinning, and optional SHA-256 verification.

#![forbid(unsafe_code)]

/// Solver version and optional binary SHA-256 manifest validation.
pub mod manifest;
/// Model representation and parser for SMT-LIB 2 model responses.
pub mod model;
/// Solver answer parser for standard output and exit codes.
pub mod parse;
/// Process runner with timeout, output caps, and process group isolation.
pub mod runner;

pub use manifest::{
    compute_file_sha256_hex, get_solver_version_info, is_version_approved, is_version_approved_in,
    parse_manifest_entries, resolve_executable_path, ManifestEntry, APPROVED_SOLVER_VERSIONS,
    SOLVER_MANIFEST_ENV,
};
pub use model::{parse_model, Model, ModelParseError, ModelValue};
pub use parse::{parse_answer, SolverAnswer};
pub use runner::{
    is_available, run_solver, SolverConfig, SolverKind, MAX_OUTPUT_BYTES, MAX_QUERY_BYTES,
};

/// External dual-solver executables required for consensus verification.
pub const REQUIRED_TOOLS: [&str; 2] = ["z3", "cvc5"];
