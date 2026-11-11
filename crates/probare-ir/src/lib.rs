//! Logic IR for verification conditions: sorts, terms, formulas.
//!
//! Backend-neutral. The SMT-LIB and WhyML emitters both consume this IR, which
//! is what lets tests compare the two paths.

pub mod bigint;
pub mod c_path;
pub mod eval;
pub mod formula;
pub mod memory;
pub mod predicates;
pub mod sort;
pub mod term;

pub use bigint::BigBv;
pub use c_path::*;
pub use eval::{eval_formula, eval_term, EvalError, ModelValue};
pub use formula::Formula;
pub use predicates::*;
pub use sort::Sort;
pub use term::Term;
