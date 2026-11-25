//! H-Houdini: compositional invariant inference by greatest fixed point.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod compose;
pub mod decompose;

#[cfg(test)]
mod tests;

pub use compose::{compose_proofs, verify_composition, ComponentProof, Composition};
pub use decompose::{
    generate_candidates, houdini, houdini_with_candidates, Candidate, Component, HoudiniResult,
    Oracle, Verdict,
};
