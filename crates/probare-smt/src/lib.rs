//! SMT-LIB 2 emitter for QF_ABV (spec sections 5 and 7).
//!
//! Standard SMT-LIB only: overflow checks use extend-and-compare, never
//! solver-specific predicates. Used by the test-only cross-check path.

/// SMT-LIB logic used for Probare-core obligations without quantifiers.
pub const LOGIC: &str = "QF_ABV";
