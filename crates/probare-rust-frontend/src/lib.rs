//! Rust 2021 frontend for Probare Vector B.
//!
//! Pipeline: `parse_rust_source` → `check_rust_source` → `lower_rust_source`.
//! Trust boundary: everything before `lower` is Trusted-Core-eligible; `lower`'s
//! output is untrusted IR that must be re-verified by VC generation.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod lexer;
pub mod parser;
#[path = "macro.rs"]
pub mod macros;
pub mod typecheck;
pub mod lower;

#[cfg(test)]
mod tests;

pub use lexer::{LexError, LexErrorKind, Span, Token, TokenKind};
pub use lower::{LowerError, LoweredModule};
pub use macros::{MacroError, MacroHost, NullMacroHost};
pub use parser::{Expr, ExprKind, Item, ItemKind, NodeId, RustModule, RustParseError};
pub use typecheck::{TypeError, TypedRustModule, UnsafeOpKind, UnsafeSite};

/// Unified frontend error, one variant per pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub enum FrontendError {
    /// Lexing failed irrecoverably at the given span.
    Lex(LexError),
    /// Parsing failed; AST may contain recovered nodes but is not certifiable.
    Parse(RustParseError),
    /// Macro expansion failed (depth, follow-set, unknown macro, proc-macro refusal).
    Macro(MacroError),
    /// Type inference / borrow / lifetime checking failed.
    Type(TypeError),
    /// Lowering to probare-ir failed.
    Lower(LowerError),
}

impl From<LexError> for FrontendError {
    fn from(e: LexError) -> Self {
        Self::Lex(e)
    }
}
impl From<RustParseError> for FrontendError {
    fn from(e: RustParseError) -> Self {
        Self::Parse(e)
    }
}
impl From<MacroError> for FrontendError {
    fn from(e: MacroError) -> Self {
        Self::Macro(e)
    }
}
impl From<TypeError> for FrontendError {
    fn from(e: TypeError) -> Self {
        Self::Type(e)
    }
}
impl From<LowerError> for FrontendError {
    fn from(e: LowerError) -> Self {
        Self::Lower(e)
    }
}

/// Parse Rust 2021 source into an unexpanded-then-expanded AST.
///
/// Algorithm: tokenize → parse → expand declarative macros → re-parse expanded
/// items. Any hard diagnostic makes the result `Err` (recovery is internal-only,
/// used to produce the *best first* error span, never to certify broken input).
pub fn parse_rust_source(source: &str) -> Result<RustModule, RustParseError> {
    // 1. Tokenize with recovery; retain the first lex error for reporting.
    let (tokens, lex_errors) = lexer::tokenize(source);
    // 2. Parse into a module AST; parser synchronizes on `;` / `}` / item keywords.
    let mut p = parser::Parser::new(tokens);
    let module = p.parse_module();
    // 3. Merge diagnostics: lex errors first (they precede parse errors causally).
    let first_hard = lex_errors
        .into_iter()
        .map(RustParseError::from)
        .chain(p.errors)
        .next();
    if let Some(err) = first_hard {
        return Err(err);
    }
    // 4. Expand macro_rules! definitions and invocations (depth <= 64).
    let host = macros::NullMacroHost;
    let expanded = macros::expand_module(module, &host).map_err(RustParseError::from)?;
    // 5. Re-parse any item-position expansions produced by step 4.
    let reparsed = parser::reparse_expanded_items(expanded)?;
    // 6. Certify: only a diagnostic-free AST may be returned Ok.
    Ok(reparsed)
}

/// Parse + macro-expand + typecheck. Output flags every unsafe operation.
pub fn check_rust_source(source: &str) -> Result<TypedRustModule, FrontendError> {
    let module = parse_rust_source(source)?;
    let mut tc = typecheck::TypeChecker::new(&module);
    tc.infer_module()?;
    tc.elide_and_solve_lifetimes()?;
    tc.collect_unsafe_sites();
    tc.check_moves_and_borrows()?;
    let typed = tc.finish();
    // SECURITY: a TypedRustModule with zero unsafe_sites is NOT a safety proof;
    // it only means no *syntactically* unsafe ops. Safe-code UB (e.g. leaks,
    // logic races via Arc) is still lowered as obligations in lower.rs.
    Ok(typed)
}

/// Full pipeline through the trust boundary into probare-ir.
pub fn lower_rust_source(source: &str) -> Result<LoweredModule, FrontendError> {
    let typed = check_rust_source(source)?;
    let mut lw = lower::Lowerer::new(&typed);
    lw.lower_module()?;
    let out = lw.finish();
    // BENCHMARK: full pipeline <= 40 ms per 1,000 LoC on a 2020-era x86 core.
    Ok(out)
}

#[cfg(test)]
mod smoke {
    use super::*;

    #[test]
    fn pipeline_smoke() {
        let m = parse_rust_source("fn add(a: i32, b: i32) -> i32 { a + b }").unwrap();
        assert_eq!(m.items.len(), 1);
        let t = check_rust_source("fn f() { let x = 1u8; let _y = x + 2u8; }").unwrap();
        assert!(t.unsafe_sites.is_empty());
        let err = parse_rust_source("fn f( {");
        assert!(err.is_err());
    }
}
