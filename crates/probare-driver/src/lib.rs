//! Runs external tools as subprocesses with timeouts and pinned versions.

/// External programs Probare shells out to.
pub const REQUIRED_TOOLS: [&str; 3] = ["why3", "z3", "cvc5"];
