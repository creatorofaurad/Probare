//! Mathematical formal invariant verification engines (`probare-math`):
//! - [`wrap_cancel`]: `QF_BV` modular-cancellation bounds errors, signed/unsigned promotion
//!   mismatches, and allocation-size truncations before `malloc`/`calloc`.
//! - [`self_compose`]: automated 2-safety self-composition (`f(pub, sec_1)` vs `f(pub, sec_2)`)
//!   for constant-time execution and non-interference.
//! - [`crypto_inv`]: non-canonical encodings, modular inverse zero-divisors, and field arithmetic
//!   overflows.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero external dependencies, deterministic `BTreeMap`/`BTreeSet`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod crypto_inv;
pub mod self_compose;
pub mod wrap_cancel;

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use probare_driver::{run_solver, SolverAnswer, SolverConfig};

pub use crypto_inv::{
    check_field_arithmetic_overflow, check_modular_inverse_zero_divisor,
    check_non_canonical_encoding, FieldArithSpec,
};
pub use self_compose::{
    verify_llvm_two_safety, verify_two_safety, TwoSafetyExpr, TwoSafetyFunction, TwoSafetyStmt,
};
pub use wrap_cancel::{
    check_alloc_size_truncation, check_modular_cancellation, check_signed_unsigned_promotion,
    scan_llvm_wrap_defects, AllocTruncationSpec, ModularCancelSpec, SignedPromoSpec,
};

/// Configuration for live SMT queries issued by `probare-math`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathConfig {
    /// Per-query solver timeout in seconds.
    pub timeout_secs: u64,
    /// Memory cap passed to Z3 via `-memory:<MB>`.
    pub solver_mem_mb: u64,
}

impl Default for MathConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 15,
            solver_mem_mb: 512,
        }
    }
}

/// Errors produced by `probare-math` verification routines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathError {
    /// Invalid bit-width or mathematical parameter.
    InvalidSpec(String),
    /// Solver execution or I/O failure.
    Solver(String),
}

impl fmt::Display for MathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec(msg) => write!(f, "invalid math spec: {msg}"),
            Self::Solver(msg) => write!(f, "math solver error: {msg}"),
        }
    }
}

impl std::error::Error for MathError {}

/// Classification of mathematical invariant defects verified by live SMT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MathDefectKind {
    /// Modular-cancellation wraparound bounds error (`a + (b - a) == b mod 2^W` with underflow/wrap).
    ModularCancellation,
    /// Signed-to-unsigned integer promotion mismatch turning negative values into large unsigned values.
    SignedUnsignedPromotion,
    /// Allocation size arithmetic overflow or narrowing truncation prior to `malloc`/`calloc`.
    AllocSizeTruncation,
    /// Secret-dependent branch condition violating constant-time 2-safety.
    SecretDependentBranch,
    /// Secret-dependent memory access address/index violating constant-time 2-safety.
    SecretDependentMemoryIndex,
    /// Secret-dependent public output violating non-interference 2-safety.
    SecretDependentOutput,
    /// Non-canonical cryptographic encoding accepted by parser/decoder (`x >= p` or aliasing mod `p`).
    NonCanonicalEncoding,
    /// Modular inverse invoked with a zero or non-coprime divisor (`gcd(a, m) > 1` or `a mod m == 0`).
    ModularInverseZeroDivisor,
    /// Unreduced field arithmetic limb expression overflowing limb bit-width.
    FieldArithmeticOverflow,
}

impl MathDefectKind {
    /// Stable canonical identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModularCancellation => "ModularCancellation",
            Self::SignedUnsignedPromotion => "SignedUnsignedPromotion",
            Self::AllocSizeTruncation => "AllocSizeTruncation",
            Self::SecretDependentBranch => "SecretDependentBranch",
            Self::SecretDependentMemoryIndex => "SecretDependentMemoryIndex",
            Self::SecretDependentOutput => "SecretDependentOutput",
            Self::NonCanonicalEncoding => "NonCanonicalEncoding",
            Self::ModularInverseZeroDivisor => "ModularInverseZeroDivisor",
            Self::FieldArithmeticOverflow => "FieldArithmeticOverflow",
        }
    }
}

/// Verified mathematical invariant violation with live SMT counterexample witness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathFinding {
    /// Enclosing function or specification name.
    pub func_name: String,
    /// Instruction, block, or site label.
    pub location: String,
    /// Classified defect kind.
    pub kind: MathDefectKind,
    /// Complete SMT-LIB2 query that produced `sat`.
    pub smt_script: String,
    /// Concrete counterexample witness extracted directly from live Z3.
    pub counterexample: BTreeMap<String, i128>,
    /// Concise deterministic mathematical explanation.
    pub explanation: String,
}

/// Outcome of a live `QF_BV`/`QF_LIA` SMT check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmtOutcome {
    /// Property proved (`unsat`).
    Proved,
    /// Violation confirmed (`sat`) with extracted concrete variable bindings.
    Counterexample {
        /// Concrete integer/bitvector/bool (0/1) witness bindings.
        model: BTreeMap<String, i128>,
        /// Complete SMT-LIB2 script that was solved.
        script: String,
    },
    /// Solver returned `unknown`, `timeout`, or was inconclusive.
    Inconclusive(String),
}

/// Executes a live Z3 SMT-LIB2 query (without `(check-sat)` appended) and extracts a concrete
/// witness model when satisfiable.
pub fn solve_smt_with_witness(
    smt_body: &str,
    witness_vars: &[String],
    config: &MathConfig,
) -> Result<SmtOutcome, MathError> {
    let mut cfg = SolverConfig::z3(Duration::from_secs(config.timeout_secs.max(1)));
    cfg.extra_args.push(format!("-memory:{}", config.solver_mem_mb));

    let check_script = format!("{smt_body}\n(check-sat)\n");
    let ans = run_solver(&cfg, &check_script).map_err(|e| MathError::Solver(e.to_string()))?;

    match ans {
        SolverAnswer::Unsat => Ok(SmtOutcome::Proved),
        SolverAnswer::Sat(_) => {
            if witness_vars.is_empty() {
                return Ok(SmtOutcome::Counterexample {
                    model: BTreeMap::new(),
                    script: check_script,
                });
            }
            let get_val = format!("(get-value ({}))", witness_vars.join(" "));
            let full_script = format!("{smt_body}\n(check-sat)\n{get_val}\n");
            let ans2 =
                run_solver(&cfg, &full_script).map_err(|e| MathError::Solver(e.to_string()))?;
            let mut extracted = BTreeMap::new();
            if let SolverAnswer::Sat(m) = ans2 {
                for (k, v) in m.bindings {
                    if let Some(n) = v.as_i128() {
                        extracted.insert(k, n);
                    } else if let Some(b) = v.as_bool() {
                        extracted.insert(k, i128::from(b));
                    }
                }
            }
            Ok(SmtOutcome::Counterexample {
                model: extracted,
                script: full_script,
            })
        }
        other => Ok(SmtOutcome::Inconclusive(format!("{other:?}"))),
    }
}
