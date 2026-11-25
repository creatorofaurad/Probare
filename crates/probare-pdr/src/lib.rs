//! Property Directed Reachability (IC3/PDR), polynomial invariant synthesis,
//! well-founded ranking-function termination, and Constrained Horn Clauses (CHC).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod chc;
pub mod pdr;
pub mod polynomial;
pub mod termination;

#[cfg(test)]
mod tests;

pub use pdr::{ic3, Cube, Lit, PdrResult, SatOracle};
