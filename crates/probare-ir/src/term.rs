//! Terms in the logic IR.

use crate::formula::Formula;
use crate::sort::Sort;

/// Representation of logic terms (bit-vectors, booleans, arrays).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Term {
    /// Free or bound variable reference.
    Var(String, Sort),
    /// Boolean constant.
    BoolLit(bool),
    /// Bit-vector constant with exact bit width (value masked to width).
    BitVecLit(u128, u32),

    /// Bit-vector addition `bvadd`.
    BVAdd(Box<Term>, Box<Term>),
    /// Bit-vector subtraction `bvsub`.
    BVSub(Box<Term>, Box<Term>),
    /// Bit-vector multiplication `bvmul`.
    BVMul(Box<Term>, Box<Term>),
    /// Unsigned division `bvudiv`.
    BVUDiv(Box<Term>, Box<Term>),
    /// Signed division `bvsdiv`.
    BVSDiv(Box<Term>, Box<Term>),
    /// Unsigned remainder `bvurem`.
    BVURem(Box<Term>, Box<Term>),
    /// Signed remainder `bvsrem`.
    BVSRem(Box<Term>, Box<Term>),
    /// Bit-vector two's complement negation `bvneg`.
    BVNeg(Box<Term>),

    /// Bitwise AND `bvand`.
    BVAnd(Box<Term>, Box<Term>),
    /// Bitwise OR `bvor`.
    BVOr(Box<Term>, Box<Term>),
    /// Bitwise XOR `bvxor`.
    BVXor(Box<Term>, Box<Term>),
    /// Bitwise NOT `bvnot`.
    BVNot(Box<Term>),
    /// Bitwise shift left `bvshl`.
    BVShl(Box<Term>, Box<Term>),
    /// Logical shift right `bvlshr`.
    BVLshr(Box<Term>, Box<Term>),
    /// Arithmetic shift right `bvashr`.
    BVAshr(Box<Term>, Box<Term>),

    /// Zero-extension by `k` bits `(_ zero_extend k)`.
    ZeroExtend(u32, Box<Term>),
    /// Sign-extension by `k` bits `(_ sign_extend k)`.
    SignExtend(u32, Box<Term>),
    /// Bit extraction `(_ extract hi lo)`.
    Extract(u32, u32, Box<Term>),

    /// Array select `select(arr, idx)`.
    Select(Box<Term>, Box<Term>),
    /// Array store `store(arr, idx, val)`.
    Store(Box<Term>, Box<Term>, Box<Term>),

    /// If-then-else term `ite(cond, then, else)`.
    Ite(Box<Formula>, Box<Term>, Box<Term>),
}

impl Term {
    /// Constructs a variable term.
    pub fn var(name: impl Into<String>, sort: Sort) -> Self {
        Term::Var(name.into(), sort)
    }

    /// Constructs a bit-vector literal with value masked to width.
    pub fn bv_lit(val: u128, width: u32) -> Self {
        let mask = if width >= 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        };
        Term::BitVecLit(val & mask, width)
    }

    /// Returns the sort of the term if easily determined without context.
    pub fn sort(&self) -> Option<Sort> {
        match self {
            Term::Var(_, sort) => Some(sort.clone()),
            Term::BoolLit(_) => Some(Sort::Bool),
            Term::BitVecLit(_, w) => Some(Sort::BitVec(*w)),
            Term::BVAdd(a, _)
            | Term::BVSub(a, _)
            | Term::BVMul(a, _)
            | Term::BVUDiv(a, _)
            | Term::BVSDiv(a, _)
            | Term::BVURem(a, _)
            | Term::BVSRem(a, _)
            | Term::BVNeg(a)
            | Term::BVAnd(a, _)
            | Term::BVOr(a, _)
            | Term::BVXor(a, _)
            | Term::BVNot(a)
            | Term::BVShl(a, _)
            | Term::BVLshr(a, _)
            | Term::BVAshr(a, _) => a.sort(),
            Term::ZeroExtend(k, a) | Term::SignExtend(k, a) => {
                let w = a.sort()?.bit_width()?;
                Some(Sort::BitVec(w + k))
            }
            Term::Extract(hi, lo, _) => Some(Sort::BitVec(hi - lo + 1)),
            Term::Select(arr, _) => match arr.sort()? {
                Sort::Array(_, elem) => Some(*elem),
                _ => None,
            },
            Term::Store(arr, _, _) => arr.sort(),
            Term::Ite(_, a, _) => a.sort(),
        }
    }

    /// Returns the bit width if this term evaluates to a bit-vector.
    pub fn bit_width(&self) -> Option<u32> {
        self.sort()?.bit_width()
    }
}
