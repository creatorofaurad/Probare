//! Lexer, parser and AST for Probare-core (spec section 2).
//!
//! Gate 2 / module M1. Implement exactly the grammar in `spec/v0/SPEC.md`.
//! Parsing never panics: every failure is a [`SyntaxError`].

pub use probare_core::{IntTy, Span};

/// A Probare-core type (spec section 2.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    /// `bool`
    Bool,
    /// Fixed-width integer.
    Int(IntTy),
    /// `[T; N]`
    Array(Box<Ty>, u64),
}

/// A parsed source file. Fields are filled in by module M1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Function declarations in source order.
    pub fns: Vec<FnDecl>,
}

/// A function declaration (placeholder; M1 adds params, contracts, body).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnDecl {
    /// Function name.
    pub name: String,
    /// Location of the whole declaration.
    pub span: Span,
}

/// Why parsing failed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyntaxError {
    /// The parser is not implemented yet.
    NotImplemented,
}

/// Parses source text into a [`Program`].
pub fn parse(_source: &str) -> Result<Program, SyntaxError> {
    Err(SyntaxError::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_parse_is_explicitly_unimplemented() {
        assert_eq!(parse(""), Err(SyntaxError::NotImplemented));
    }
}
