//! Type checker and typed IR (spec section 2.3). Gate 2 / module M2.
//!
//! Input: `probare_syntax::Program`. Output: a typed IR that the interpreter
//! and the VC generator both consume, so they cannot disagree about types.

pub mod ir;

pub use ir::{
    BinOp, Expr, ExprKind, FnDecl, LValue, Param, Program, Stmt, Type, UnOp, VarId, VarInfo,
    VarTable,
};
