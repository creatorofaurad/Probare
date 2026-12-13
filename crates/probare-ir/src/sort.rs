//! Sorts (types) in the logic IR (spec section 5).

use core::fmt;

/// A sort in the multi-sorted first-order logic IR.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    /// Boolean truth values.
    Bool,
    /// Fixed-width bit-vectors of the exact width.
    BitVec(u32),
    /// Uninterpreted arrays mapping index sort to element sort.
    Array(Box<Sort>, Box<Sort>),
}

impl Sort {
    /// Constructs a bit-vector sort of given width.
    pub fn bitvec(width: u32) -> Self {
        Sort::BitVec(width)
    }

    /// Constructs an array sort `index -> element`.
    pub fn array(index: Sort, elem: Sort) -> Self {
        Sort::Array(Box::new(index), Box::new(elem))
    }

    /// Returns the bit-width if this sort is a bit-vector.
    pub fn bit_width(&self) -> Option<u32> {
        match self {
            Sort::BitVec(w) => Some(*w),
            _ => None,
        }
    }
}

impl fmt::Display for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sort::Bool => write!(f, "Bool"),
            Sort::BitVec(w) => write!(f, "(_ BitVec {})", w),
            Sort::Array(idx, elem) => write!(f, "(Array {} {})", idx, elem),
        }
    }
}
