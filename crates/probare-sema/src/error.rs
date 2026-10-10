//! Semantic analysis error definitions.

use probare_core::Span;

/// An error detected during semantic analysis or type checking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemaError {
    /// Stable machine-readable error code.
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
    /// Source location.
    pub span: Span,
}

impl SemaError {
    /// Constructs a new semantic analysis error.
    pub fn new(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            code,
            message: message.into(),
            span,
        }
    }

    /// Returns the stable error code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns the error message.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the source span.
    pub fn span(&self) -> Span {
        self.span
    }
}

impl std::fmt::Display for SemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}: {}", self.code, self.span, self.message)
    }
}

impl std::error::Error for SemaError {}
