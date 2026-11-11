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
    /// Arbitrary wide bit-vector literal up to 1026 bits.
    BigBitVecLit(crate::bigint::BigBv, u32),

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

    /// Bit-vector concatenation `concat`.
    BVConcat(Box<Term>, Box<Term>),

    /// If-then-else term `ite(cond, then, else)`.
    Ite(Box<Formula>, Box<Term>, Box<Term>),

    /// Floating-point Fused Multiply-Add `(fp.fma roundNearestEven a b c)`.
    Fma(Box<Term>, Box<Term>, Box<Term>),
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

    /// Constructs an arbitrary wide bit-vector literal up to 1026 bits.
    pub fn big_bv_lit(bv: crate::bigint::BigBv, width: u32) -> Self {
        let mut b = bv;
        b.mask_to_width(width);
        Term::BigBitVecLit(b, width)
    }

    /// Returns the sort of the term if easily determined without context.
    pub fn sort(&self) -> Option<Sort> {
        match self {
            Term::Var(_, sort) => Some(sort.clone()),
            Term::BoolLit(_) => Some(Sort::Bool),
            Term::BitVecLit(_, w) | Term::BigBitVecLit(_, w) => Some(Sort::BitVec(*w)),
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
            Term::BVConcat(a, b) => {
                let wa = a.sort()?.bit_width()?;
                let wb = b.sort()?.bit_width()?;
                Some(Sort::BitVec(wa + wb))
            }
            Term::Ite(_, a, _) => a.sort(),
            Term::Fma(a, _, _) => a.sort(),
        }
    }

    /// Returns the bit width if this term evaluates to a bit-vector.
    pub fn bit_width(&self) -> Option<u32> {
        self.sort()?.bit_width()
    }

    /// Collects all free variable names occurring in the term.
    pub fn free_vars(&self, set: &mut std::collections::HashSet<String>) {
        match self {
            Term::Var(name, _) => {
                set.insert(name.clone());
            }
            Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) => {}
            Term::BVAdd(a, b)
            | Term::BVSub(a, b)
            | Term::BVMul(a, b)
            | Term::BVUDiv(a, b)
            | Term::BVSDiv(a, b)
            | Term::BVURem(a, b)
            | Term::BVSRem(a, b)
            | Term::BVAnd(a, b)
            | Term::BVOr(a, b)
            | Term::BVXor(a, b)
            | Term::BVShl(a, b)
            | Term::BVLshr(a, b)
            | Term::BVAshr(a, b)
            | Term::Select(a, b)
            | Term::BVConcat(a, b) => {
                a.free_vars(set);
                b.free_vars(set);
            }
            Term::BVNeg(a)
            | Term::BVNot(a)
            | Term::ZeroExtend(_, a)
            | Term::SignExtend(_, a)
            | Term::Extract(_, _, a) => {
                a.free_vars(set);
            }
            Term::Store(a, b, c) | Term::Fma(a, b, c) => {
                a.free_vars(set);
                b.free_vars(set);
                c.free_vars(set);
            }
            Term::Ite(c, a, b) => {
                c.free_vars(set);
                a.free_vars(set);
                b.free_vars(set);
            }
        }
    }

    /// Substitutes free occurrences of `target_var` with `replacement`.
    pub fn substitute(&self, target_var: &str, replacement: &Term) -> Term {
        match self {
            Term::Var(name, _) => {
                if name == target_var {
                    replacement.clone()
                } else {
                    self.clone()
                }
            }
            Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) => self.clone(),
            Term::BVAdd(a, b) => Term::BVAdd(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVSub(a, b) => Term::BVSub(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVMul(a, b) => Term::BVMul(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVUDiv(a, b) => Term::BVUDiv(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVSDiv(a, b) => Term::BVSDiv(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVURem(a, b) => Term::BVURem(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVSRem(a, b) => Term::BVSRem(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVNeg(a) => Term::BVNeg(Box::new(a.substitute(target_var, replacement))),
            Term::BVAnd(a, b) => Term::BVAnd(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVOr(a, b) => Term::BVOr(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVXor(a, b) => Term::BVXor(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVNot(a) => Term::BVNot(Box::new(a.substitute(target_var, replacement))),
            Term::BVShl(a, b) => Term::BVShl(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVLshr(a, b) => Term::BVLshr(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::BVAshr(a, b) => Term::BVAshr(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::ZeroExtend(k, a) => {
                Term::ZeroExtend(*k, Box::new(a.substitute(target_var, replacement)))
            }
            Term::SignExtend(k, a) => {
                Term::SignExtend(*k, Box::new(a.substitute(target_var, replacement)))
            }
            Term::Extract(hi, lo, a) => {
                Term::Extract(*hi, *lo, Box::new(a.substitute(target_var, replacement)))
            }
            Term::Select(a, b) => Term::Select(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::Store(a, b, c) => Term::Store(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
                Box::new(c.substitute(target_var, replacement)),
            ),
            Term::BVConcat(a, b) => Term::BVConcat(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::Ite(c, a, b) => Term::Ite(
                Box::new(c.substitute(target_var, replacement)),
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Term::Fma(a, b, c) => Term::Fma(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
                Box::new(c.substitute(target_var, replacement)),
            ),
        }
    }
}
