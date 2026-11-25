//! Translation validation: every optimization step carries a cryptographic refinement proof.
#![forbid(unsafe_code)]

pub mod certificate;
pub mod chain;
pub mod refinement;
#[cfg(test)]
mod tests;

pub use chain::{build_chain, verify_chain, RefinementChain};
pub use refinement::{from_pass_proof, refine_pass, Refinement, RefinementError, RefinementProof};
