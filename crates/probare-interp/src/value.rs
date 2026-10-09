//! Value domain for the Probare-core reference interpreter (spec section 3.1).

use probare_core::{IntTy, RuntimeError};
use probare_sema::Type;

/// Runtime value representation.
///
/// Invariants:
/// - Integers are within the exact bounds of their `IntTy`.
/// - Arrays copy by value (no aliasing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Boolean value (`bool`).
    Bool(bool),
    /// Fixed-width integer (`u8`..`u64`, `i8`..`i64`).
    Int(IntTy, i128),
    /// Fixed array with copy-on-write / value semantics.
    Array(Vec<Value>),
    /// Unit value (void returns).
    Unit,
}

impl Value {
    /// Creates a verified integer value. Returns `Err(RuntimeError::Overflow)`
    /// if `val` is out of bounds for `ty`.
    pub fn new_int(ty: IntTy, val: i128) -> Result<Self, RuntimeError> {
        if ty.contains(val) {
            Ok(Value::Int(ty, val))
        } else {
            Err(RuntimeError::Overflow)
        }
    }

    /// Returns boolean content or an error if type mismatch.
    pub fn as_bool(&self) -> Result<bool, RuntimeError> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => Err(RuntimeError::Overflow),
        }
    }

    /// Returns integer type and raw mathematical value.
    pub fn as_int(&self) -> Result<(IntTy, i128), RuntimeError> {
        match self {
            Value::Int(ty, v) => Ok((*ty, *v)),
            _ => Err(RuntimeError::Overflow),
        }
    }

    /// Checks if this value conforms to the expected type.
    pub fn check_type(&self, ty: &Type) -> bool {
        match (self, ty) {
            (Value::Bool(_), Type::Bool) => true,
            (Value::Int(ity, _), Type::Int(expected_ity)) => ity == expected_ity,
            (Value::Array(elems), Type::Array(elem_ty, len)) => {
                elems.len() == *len && elems.iter().all(|e| e.check_type(elem_ty))
            }
            (Value::Unit, _) => false,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_bounds_enforced_at_creation() {
        assert_eq!(
            Value::new_int(IntTy::U8, 255),
            Ok(Value::Int(IntTy::U8, 255))
        );
        assert_eq!(Value::new_int(IntTy::U8, 256), Err(RuntimeError::Overflow));
        assert_eq!(
            Value::new_int(IntTy::I8, -128),
            Ok(Value::Int(IntTy::I8, -128))
        );
        assert_eq!(Value::new_int(IntTy::I8, -129), Err(RuntimeError::Overflow));
    }
}
