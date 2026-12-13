//! Probare CLI support library: `.pch` v2 sealing, reproducer helpers, and exit codes.

#![forbid(unsafe_code)]

pub mod pch;
pub mod repro;

pub use probare_driver::{Model, ModelValue, SolverAnswer};

/// Public CLI exit codes and outcome mapping.
pub mod exit {
    use probare_verdict::Outcome;

    /// Property holds; all obligations proved.
    pub const PROVED: u8 = 0;
    /// Counter-example confirmed; property refuted.
    pub const REFUTED: u8 = 10;
    /// Solver or verification inconclusive.
    pub const UNKNOWN: u8 = 11;
    /// Semantic, solver disagreement, or pipeline error.
    pub const ERROR: u8 = 20;
    /// Usage or invocation error.
    pub const USAGE: u8 = 64;

    /// Maps a verification Outcome to its standard CLI exit code.
    /// Exposes no wildcard arm so new variants trigger a compile error.
    pub fn exit_code_for(outcome: &Outcome) -> u8 {
        match outcome {
            Outcome::Proved(_) => PROVED,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted => REFUTED,
            Outcome::Unknown(_)
            | Outcome::PossibleViolation
            | Outcome::ProvedSingleSolver { .. } => UNKNOWN,
            Outcome::Error(_) | Outcome::Unsupported { .. } | Outcome::SolverDisagreement => ERROR,
        }
    }
}
