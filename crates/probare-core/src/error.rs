//! Runtime error kinds of Probare-core (spec section 3.2).

use core::fmt;

/// The ways execution can reach an error state. Stable string codes are part
/// of the machine-readable output format; never rename them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RuntimeError {
    /// Arithmetic result does not fit the type, or `MIN / -1`, or a bad cast.
    Overflow,
    /// Division or remainder by zero.
    DivZero,
    /// Shift amount negative or not below the bit width.
    ShiftRange,
    /// Array index outside `0..N`.
    OutOfBounds,
    /// An `assert` evaluated to false.
    AssertFail,
    /// A function or callee precondition evaluated to false.
    PreconditionFailed,
    /// A loop invariant evaluated to false.
    InvariantFailed,
    /// Temporal memory safety violation: dereference of freed or zero-refcount object.
    UseAfterFree,
    /// Reference count decremented when already zero or freed.
    RefcountUnderflow,
    /// Unsynchronized conflicting concurrent memory access across threads.
    DataRace,
    /// Write or free corrupting heap/slab allocator chunk metadata or freelist invariants.
    HeapCorruption,
    /// An internal interpreter lookup or resolution failure.
    Internal(&'static str),
}

impl RuntimeError {
    /// Stable machine-readable code.
    pub const fn code(self) -> &'static str {
        match self {
            RuntimeError::Overflow => "overflow",
            RuntimeError::DivZero => "div_zero",
            RuntimeError::ShiftRange => "shift_range",
            RuntimeError::OutOfBounds => "out_of_bounds",
            RuntimeError::AssertFail => "assert_fail",
            RuntimeError::PreconditionFailed => "precondition_failed",
            RuntimeError::InvariantFailed => "invariant_failed",
            RuntimeError::UseAfterFree => "use_after_free",
            RuntimeError::RefcountUnderflow => "refcount_underflow",
            RuntimeError::DataRace => "data_race",
            RuntimeError::HeapCorruption => "heap_corruption",
            RuntimeError::Internal(_) => "internal_error",
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(RuntimeError::Overflow.code(), "overflow");
        assert_eq!(RuntimeError::OutOfBounds.to_string(), "out_of_bounds");
    }
}
