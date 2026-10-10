//! Errors during verification condition generation.

/// Errors occurring during VC generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VcError {
    /// Function called was not found in declarations.
    UnknownFunction(String),
    /// Sort or type mismatch during lowering.
    TypeMismatch(String),
}

impl std::fmt::Display for VcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VcError::UnknownFunction(name) => {
                write!(f, "unknown function '{name}' in VC generation")
            }
            VcError::TypeMismatch(msg) => write!(f, "type mismatch in VC generation: {msg}"),
        }
    }
}

impl std::error::Error for VcError {}
