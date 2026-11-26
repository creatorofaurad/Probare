//! Logical invariant verification engines (`probare-logic`):
//! - [`invariant_miner`]: Cross-caller Houdini invariant mining extracting preconditions satisfied
//!   by `>= 90%` of callers of sensitive sinks and proving missing-check defects on outlier callers
//!   via live SMT.
//! - [`state_chc`]: Constrained Horn Clause (CHC) verification of object lifecycles
//!   (`INIT -> ACTIVE -> FREED`), reference counts, and lock-order state machines wired directly
//!   into `probare-solver/src/spacer.rs`.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero external dependencies, deterministic `BTreeMap`/`BTreeSet`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod invariant_miner;
pub mod state_chc;

use std::fmt;

pub use invariant_miner::{
    mine_invariants_from_callsites, mine_invariants_from_llvm, CallSiteEvidence, MinedInvariant,
    MissingCheckFinding, PreconditionKind, DEFAULT_MIN_SUPPORT_PCT,
};
pub use state_chc::{
    emit_state_machine_horn, lock_order_machine, object_lifecycle_machine, refcount_machine,
    verify_state_machine_chc, ChcSort, ChcTransition, ChcVar, ChcVerificationResult,
    StateMachineSpec,
};

/// Configuration for `probare-logic` SMT and Spacer CHC engines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicConfig {
    /// Per-query timeout in seconds.
    pub timeout_secs: u64,
    /// Memory cap passed to Z3 via `-memory:<MB>`.
    pub solver_mem_mb: u64,
}

impl Default for LogicConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 15,
            solver_mem_mb: 512,
        }
    }
}

/// Unified error type for `probare-logic`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogicError {
    /// Invalid specification or threshold.
    InvalidSpec(String),
    /// Solver invocation error.
    Solver(String),
}

impl fmt::Display for LogicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec(msg) => write!(f, "invalid logic spec: {msg}"),
            Self::Solver(msg) => write!(f, "logic solver error: {msg}"),
        }
    }
}

impl std::error::Error for LogicError {}
