//! Dependency-free foundation types shared by every Probare crate.
//!
//! This crate is part of the trusted base (see `TRUST.md`). It must stay tiny,
//! must not gain dependencies, and must never contain `unsafe` code.

#![forbid(unsafe_code)]

pub mod error;
pub mod int;
pub mod pch;
pub mod sha256;
pub mod solver;
pub mod span;

pub use error::RuntimeError;
pub use int::IntTy;
pub use pch::{PchBugType, PchError, PchHeaderV2, PchVerdict};
pub use sha256::{encode_hex_32, sha256, sha256_hex, Sha256};
pub use solver::{OpaqueModel, ReplayResult, SolverResult};
pub use span::Span;

/// Version of the Probare-core specification.
/// Appears in every machine-readable output. See `spec/`.
pub const SPEC_VERSION: &str = "0.1.3-draft";
