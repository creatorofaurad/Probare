//! Lexer, parser, AST and canonical pretty-printer for Probare-core (spec section 2).
//!
//! Gate 2 / module M1. Implements exactly the grammar in `spec/v0/SPEC.md`.
//! Parsing never panics on any input: every failure returns a [`SyntaxError`]
//! carrying an exact [`Span`]. Standard library only (ADR 0005).

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod pretty;

pub use ast::{
    BinOp, Expr, FnDecl, LValue, Literal, Param, Program, Spanned, Spec, Stmt, Ty, UnOp,
};
pub use lexer::{lex, LexError, Token, TokenKind};
pub use parser::{parse, SyntaxError};
pub use pretty::print_program;
pub use probare_core::{IntTy, Span};
