//! Standalone Vector B offline proof checker library (`probare-verify`).
//!
//! Air-gapped verification of refinement proof chains, ISA instruction encodings & CFGs,
//! and verification policy accounting using zero external solver dependencies.

#![forbid(unsafe_code)]

pub mod drat_rup;
pub mod isa_check;
pub mod policy_check;
pub mod refine_check;
#[cfg(test)]
mod tests_v3;
