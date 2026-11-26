//! Compositional inter-procedural reachability analyzer (`probare-compose`).
//!
//! Summarizes each refuted `SAT` obligation as a formal state-transition tuple
//! `(Precondition P, PostconditionEffect E, Scope S)` across memory-bounds, lifetime,
//! and state-integrity classes, then executes deterministic A* search gated by live SMT
//! satisfiability checks `SAT(Effect(D_A) /\ Precondition(D_B))` to emit [`ComposedTrace`]
//! witnesses of multi-step invariant violations.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero external dependencies, deterministic `BTreeMap`/`BTreeSet`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod reach;
pub mod summary;

use std::fmt;

pub use reach::{
    check_edge_smt_sat, check_path_joint_sat, search_composed_traces, ComposedStep, ComposedTrace,
    EdgeSmtWitness,
};
pub use summary::{
    classify_obligation_kind, summarize_refuted_obligation, DefectClass, DefectSummary, Scope,
};

/// Configuration controlling deterministic A* reachability search and live SMT edge checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposeConfig {
    /// Minimum number of defects in a reported composed trace (default `2`).
    pub min_trace_len: usize,
    /// Maximum number of defects in a single composed trace (default `5`).
    pub max_trace_len: usize,
    /// Maximum A* state expansions to bound runtime deterministically (default `256`).
    pub max_expansions: usize,
    /// Per-edge live Z3 timeout in seconds (default `10`).
    pub smt_timeout_secs: u64,
    /// Per-edge Z3 memory limit in MiB (`-memory:<MB>`, default `512`).
    pub solver_mem_mb: u64,
}

impl Default for ComposeConfig {
    fn default() -> Self {
        Self {
            min_trace_len: 2,
            max_trace_len: 5,
            max_expansions: 256,
            smt_timeout_secs: 10,
            solver_mem_mb: 512,
        }
    }
}

/// Unified error type for `probare-compose`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeError {
    /// Invalid defect summary or configuration.
    InvalidInput(String),
    /// Live SMT solver invocation error.
    Solver(String),
}

impl fmt::Display for ComposeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "compose invalid input: {msg}"),
            Self::Solver(msg) => write!(f, "compose SMT error: {msg}"),
        }
    }
}

impl std::error::Error for ComposeError {}
