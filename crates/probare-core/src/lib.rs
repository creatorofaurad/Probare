//! Dependency-free foundation types shared by every Probare crate.
//!
//! This crate is part of the trusted base (see `TRUST.md`). It must stay tiny,
//! must not gain dependencies, and must never contain `unsafe` code.

#![forbid(unsafe_code)]

pub mod error;
pub mod int;
pub mod isa;
pub mod mutation;
pub mod mutation_g;
pub mod pch;
pub mod refinement;
pub mod sha256;
pub mod solver;
pub mod span;

pub use error::RuntimeError;
pub use int::IntTy;
pub use isa::{
    ArchState, IsaDecodeError, IsaInstruction, IsaOperand, IsaSemantics, IsaTarget,
    MemoryAccessKind, MemoryEffect, MemoryOrdering, RegisterClass, RegisterId, SideEffect,
    SymbolicExpr,
};
pub use mutation::{all_mutants, is_mutant_active, MutantInfo, MUTANTS};
pub use mutation_g::MUTANTS_G;
pub use pch::{PchBugType, PchError, PchHeaderV2, PchHeaderV3, PchVerdict, PCH_VERSION_3};
pub use refinement::{
    CertificateFormat, RefinementChainError, RefinementProof, RefinementStage, RefinementStep,
};
pub use sha256::{encode_hex_32, sha256, sha256_hex, Sha256};
pub use solver::{
    OpaqueModel, PantheonReplayOutcome, PantheonReplayOutcomes, PantheonSlot,
    PantheonSolverResults, PantheonVerdict, ReplayResult, SolverResult, PANTHEON_SOLVER_COUNT,
};
pub use span::Span;

/// Version of the Probare-core v0/v1 specification preserved for backward-compatible reports.
/// Appears in every machine-readable output. See `spec/`.
pub const SPEC_VERSION: &str = "0.1.3-draft";

/// Version of the Probare Vector B (Compiler-Enforced Formal Verification Engine) specification.
pub const VECTOR_B_SPEC_VERSION: &str = "2.0.0-vector-b";
