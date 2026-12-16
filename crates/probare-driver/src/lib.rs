//! Runs external tools as subprocesses with timeouts, version pinning, and SHA-256 verification.

/// Solver version and binary SHA-256 manifest validation.
pub mod manifest;
/// Model representation and parser for SMT-LIB 2 model responses.
pub mod model;
/// Solver answer parser for standard output, exit codes, and Craig interpolants.
pub mod parse;
/// Process runner with timeout, process group management, and 5-solver Pantheon execution.
pub mod runner;

pub use manifest::{
    compute_file_sha256_hex, get_solver_version_info, is_version_approved, is_version_approved_in,
    resolve_executable_path, verify_pinned_solver, PinnedSolverSpec, SolverPinStatus,
    APPROVED_SOLVER_VERSIONS, PINNED_BITWUZLA, PINNED_CVC5, PINNED_MATHSAT5, PINNED_OPENSMT,
    PINNED_PANTHEON_LOCAL, PINNED_PANTHEON_MATHSAT, PINNED_YICES2, PINNED_Z3,
};
pub use model::{parse_model, Model, ModelParseError, ModelValue};
pub use parse::{parse_answer, parse_interpolation_answer, InterpolationAnswer, SolverAnswer};
pub use runner::{
    is_available, run_interpolator, run_pantheon, run_solver, run_solver_pinned, ChildGroupGuard,
    PantheonRunReport, PantheonRunnerConfig, SolverConfig, SolverKind, MAX_OUTPUT_BYTES,
    MAX_QUERY_BYTES,
};

/// Legacy dual-solver external programs retained for v1 compatibility.
pub const REQUIRED_TOOLS: [&str; 2] = ["z3", "cvc5"];

/// Canonical 5-solver Pantheon executables for the local host (OpenSMT interpolator).
pub const PANTHEON_TOOLS_LOCAL: [&str; 5] = ["z3", "cvc5", "bitwuzla", "opensmt", "yices-smt2"];

/// Alternate 5-solver Pantheon executables using MathSAT5 as interpolator.
pub const PANTHEON_TOOLS_MATHSAT: [&str; 5] = ["z3", "cvc5", "bitwuzla", "mathsat", "yices-smt2"];
