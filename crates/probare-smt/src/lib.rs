//! SMT-LIB 2 emitter for QF_ABV / QF_BV (spec sections 5 and 7).
//!
//! Standard SMT-LIB only: overflow checks use extend-and-compare, never
//! solver-specific predicates. Used by the test-only cross-check path.

/// SMT-LIB 2 emitter implementation for sorts, terms, formulas, and queries.
pub mod emitter;
/// Floating-point SMT-LIB 2 emitter for QF_FPBV.
pub mod fp_emitter;
/// S-expression syntax and balance validator.
pub mod validate;

pub use emitter::{
    detect_logic, emit_formula, emit_get_value, emit_query, emit_sort, emit_term, format_symbol,
    is_simple_symbol,
};
pub use validate::{validate_smtlib, ValidationError};

/// SMT-LIB logic used for Probare-core obligations without quantifiers.
pub const LOGIC: &str = "QF_ABV";
