//! Weakest-precondition VC generator (spec section 4). Gate 2 / module M4.
//!
//! Implements the wp table and the loop rule exactly as written in the spec.
//! Every goal carries a label (rule + source span) so diagnostics can point at
//! the failing check. Any change here needs explicit human review.

/// Errors occurring during verification condition generation.
pub mod error;
/// Expression lowering and extend-and-compare safety predicates.
pub mod expr;
/// Weakest-precondition generation and obligation extraction engine.
pub mod generator;
/// Verification obligations and strongly typed identifiers.
pub mod obligation;

pub use error::VcError;
pub use expr::{
    expr_to_formula, expr_to_term, extend_to_64, safe_expr, type_to_sort, var_symbol, TypeExt,
};
pub use generator::{
    compute_post_f, compute_pre_f, find_modified_outer_vars, generate_vc, LabeledCheck,
    VcGenContext,
};
pub use obligation::{Obligation, ObligationId};
