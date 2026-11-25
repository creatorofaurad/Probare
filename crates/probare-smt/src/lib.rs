//! SMT-LIB 2 emitter for QF_ABV / QF_BV, 5-solver Pantheon, Craig interpolation, and CHC/HORN.
//!
//! Standard SMT-LIB only: overflow checks use extend-and-compare, never
//! solver-specific predicates.

/// Constrained Horn Clause (`HORN`) emitter for Z3 Spacer, cvc5 CHC, and PDR pipelines.
pub mod chc;
/// SMT-LIB 2 emitter implementation for sorts, terms, formulas, and queries.
pub mod emitter;
/// Floating-point SMT-LIB 2 emitter for QF_FPBV.
pub mod fp_emitter;
/// Craig interpolation SMT-LIB 2 emitter for MathSAT5 and OpenSMT.
pub mod interpolation;
/// 5-solver Pantheon dialect emitter including OpenSMT `QF_UF` bit-blasting.
pub mod pantheon;
/// S-expression syntax and balance validator.
pub mod validate;

pub use chc::{
    emit_chc_query, ChcDialect, ChcEmitError, ChcHead, ChcPredApp, ChcPredicate, ChcRule, ChcSystem,
};
pub use emitter::{
    detect_logic, emit_formula, emit_get_value, emit_query, emit_sort, emit_term, format_symbol,
    is_simple_symbol,
};
pub use interpolation::{
    emit_binary_interpolation_query, emit_interpolation_query, emit_lia_interpolation_query,
    InterpolationEmitError, InterpolationLogic, InterpolationPartition, InterpolatorDialect,
    LiaExpr, LiaFormula,
};
pub use pantheon::{
    try_emit_pantheon_bundle, try_emit_query_for_dialect, PantheonEmitError, PantheonEmitOptions,
    SolverDialect,
};
pub use validate::{validate_smtlib, ValidationError};

/// SMT-LIB logic used for Probare-core obligations without quantifiers.
pub const LOGIC: &str = "QF_ABV";
