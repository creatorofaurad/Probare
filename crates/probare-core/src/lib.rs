//! Dependency-free foundation types shared by every Probare crate.
//!
//! This crate is part of the trusted base (see `TRUST.md`). It must stay tiny,
//! must not gain dependencies, and must never contain `unsafe` code.

pub mod error;
pub mod int;
pub mod mutation;
pub mod mutation_g;
pub mod pch;
pub mod solver;
pub mod span;

pub use error::RuntimeError;
pub use int::IntTy;
pub use mutation::{all_mutants, is_mutant_active, MutantInfo, MUTANTS};
pub use mutation_g::MUTANTS_G;
pub use solver::{OpaqueModel, ReplayResult, SolverResult};
pub use span::Span;

/// Version of the Probare-core specification this build implements.
/// Appears in every machine-readable output. See `spec/`.
pub const SPEC_VERSION: &str = "0.1.3-draft";
