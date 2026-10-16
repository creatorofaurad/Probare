//! Error types for the LLVM IR frontend.

use std::fmt;

/// Errors produced while parsing or lowering an LLVM IR module.
///
/// Any of these is reported as `Unsupported`/`Error` at the verdict layer, never
/// as `Proved`. There is deliberately no path that turns a parse or lowering
/// failure into a successful verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlvmError {
    /// The file could not be parsed (malformed text for the supported subset).
    Parse {
        /// 1-based line number where the error occurred.
        line: usize,
        /// Human-readable description.
        msg: String,
    },
    /// A construct outside the supported subset was encountered.
    Unsupported {
        /// Name of the unsupported construct.
        construct: String,
        /// 1-based line number where it occurred.
        line: usize,
    },
    /// A semantic problem during lowering (e.g. use before definition).
    Lowering {
        /// Human-readable description.
        msg: String,
    },
    /// An internal invariant was violated; reported as Error, never Proved.
    Internal {
        /// Human-readable description.
        msg: String,
    },
}

impl LlvmError {
    /// The construct name for an `Unsupported` error, if applicable.
    pub fn construct(&self) -> Option<&str> {
        match self {
            LlvmError::Unsupported { construct, .. } => Some(construct),
            _ => None,
        }
    }

    /// The source line (1-based) the error points at, if applicable.
    pub fn line(&self) -> Option<usize> {
        match self {
            LlvmError::Parse { line, .. } | LlvmError::Unsupported { line, .. } => Some(*line),
            _ => None,
        }
    }
}

impl fmt::Display for LlvmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlvmError::Parse { line, msg } => write!(f, "parse error at line {line}: {msg}"),
            LlvmError::Unsupported { construct, line } => {
                write!(f, "unsupported construct '{construct}' at line {line}")
            }
            LlvmError::Lowering { msg } => write!(f, "lowering error: {msg}"),
            LlvmError::Internal { msg } => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for LlvmError {}

/// Result alias for the frontend.
pub type LlvmResult<T> = Result<T, LlvmError>;
