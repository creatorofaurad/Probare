//! Hand-written zero-dependency ISO C11/C17 + GNU/Clang + Linux kernel frontend for Vector B.
//!
//! Replaces `clang -emit-llvm` on the verification path with a deterministic Rust 2021
//! pipeline:
//! `raw C source -> trigraph/line-splice -> C11 lexer -> C11 macro preprocessor ->`
//! `scope-aware recursive-descent/Pratt AST parser -> Clang-parity LLVM IR lowerer`.

/// Complete C11/C17 + GNU/kernel AST definitions.
pub mod ast;
/// Registry of 85+ GCC/Clang `__builtin_*` compiler intrinsics.
pub mod builtins;
/// Complete 121-keyword C11/C17/GNU/Linux-kernel keyword table.
pub mod keywords;
/// C11/C17 lexer supporting trigraphs, digraphs, line-splicing, and UCNs.
pub mod lexer;
/// Clang `-O0`-parity C AST to textual LLVM IR lowerer and structural analyzer.
pub mod llvm_lower;
/// Scope-aware C11/C17 recursive-descent and Pratt expression parser.
pub mod parser;
/// Full ISO C11/C17 preprocessor (`#include`, `#define`, variadic macros, `#if`, `#pragma`).
pub mod preproc;
/// Built-in deterministic ISO C11/C17 standard library, POSIX, and Linux kernel headers.
pub mod stdheaders;

use std::fmt;
use std::fs;
use std::path::Path;

pub use ast::{
    AsmOperand, AsmStmt, Attribute, BinaryOp, BlockItem, CType, DeclSpec, Declaration, Designator,
    EnumDef, EnumVariant, Expr, ExprKind, ExternalDecl, ForInit, FunctionDef, GenericAssoc,
    InitDeclarator, Initializer, InitializerItem, ParamDecl, PragmaDirective, PragmaKind,
    RecordDef, RecordField, Stmt, StorageClass, TranslationUnit, TypeQuals, UnaryOp,
};
pub use builtins::{builtin_registry, lookup_builtin, BuiltinCategory, BuiltinSpec, BUILTIN_TABLE};
pub use keywords::Keyword;
pub use lexer::{
    lex_c, FloatSuffix, IntSuffix, LexError, Punct, SourceSpan, StrPrefix, Token, TokenKind,
};
pub use llvm_lower::{
    lower_to_llvm_ir, measure_llvm_ir_structure, FunctionMetrics, LowerError, LoweredModule,
    StructuralMetrics,
};
pub use parser::{eval_const_int_expr, parse_tokens, ParseError};
pub use preproc::{preprocess_source, PreprocConfig, PreprocError, PreprocOutput};
pub use stdheaders::{lookup_builtin_header, STANDARD_C11_HEADERS};

/// Unified frontend diagnostic error across preprocessing, parsing, and IR lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontendError {
    /// I/O error reading source file.
    Io(String),
    /// Lexing or preprocessing error.
    Preproc(PreprocError),
    /// Syntax error in the C11/C17 parser.
    Parse(ParseError),
    /// Error lowering AST to LLVM IR.
    Lower(LowerError),
}

impl fmt::Display for FrontendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Preproc(e) => write!(f, "{e}"),
            Self::Parse(e) => write!(f, "{e}"),
            Self::Lower(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FrontendError {}

impl From<PreprocError> for FrontendError {
    fn from(e: PreprocError) -> Self {
        Self::Preproc(e)
    }
}

impl From<ParseError> for FrontendError {
    fn from(e: ParseError) -> Self {
        Self::Parse(e)
    }
}

impl From<LowerError> for FrontendError {
    fn from(e: LowerError) -> Self {
        Self::Lower(e)
    }
}

/// Preprocesses and parses a C source string into a [`TranslationUnit`].
pub fn parse_c_source(
    source: &str,
    filename: &str,
    config: &PreprocConfig,
) -> Result<TranslationUnit, FrontendError> {
    let pp = preprocess_source(source, filename, config)?;
    let tu = parse_tokens(&pp.tokens, filename)?;
    Ok(tu)
}

/// Reads, preprocesses, and parses a `.c` file on disk into a [`TranslationUnit`].
pub fn parse_c_file(path: &Path, config: &PreprocConfig) -> Result<TranslationUnit, FrontendError> {
    let src = fs::read_to_string(path).map_err(|e| FrontendError::Io(e.to_string()))?;
    let fname = path.to_string_lossy();
    parse_c_source(&src, &fname, config)
}

/// End-to-end native C11/C17 compilation: preprocess -> parse -> lower to LLVM IR (no `clang`).
pub fn compile_c_to_llvm_ir(
    source: &str,
    filename: &str,
    config: &PreprocConfig,
) -> Result<LoweredModule, FrontendError> {
    let tu = parse_c_source(source, filename, config)?;
    let lowered = lower_to_llvm_ir(&tu)?;
    Ok(lowered)
}
