//! C-path definedness predicates and concrete evaluator (playbook T4, D3/D4).
//!
//! These model the LLVM/C integer semantics: operations with `nsw`/`nuw` flags
//! and signed division/remainder/shift produce a definedness obligation. The
//! `.prb` language safety predicates live in [`crate::predicates`] and are
//! unchanged; this module is the separate C-path IR (D3).

use crate::formula::Formula;
use crate::predicates::{from_twos_complement, to_twos_complement};
use crate::term::Term;

/// Undefined-behaviour kind for a C-path operation (playbook T4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UbKind {
    /// Signed addition overflow (`add nsw`).
    AddNsw,
    /// Unsigned addition overflow (`add nuw`).
    AddNuw,
    /// Signed subtraction overflow (`sub nsw`).
    SubNsw,
    /// Unsigned subtraction underflow (`sub nuw`).
    SubNuw,
    /// Signed multiplication overflow (`mul nsw`).
    MulNsw,
    /// Unsigned multiplication overflow (`mul nuw`).
    MulNuw,
    /// Division or remainder by zero.
    DivZero,
    /// Signed division/remainder overflow (`MIN / -1` or `MIN % -1`).
    DivOverflow,
    /// Shift amount not in `0..w`.
    ShiftRange,
    /// Negation of the signed minimum (`neg` = `sub 0, a nsw`).
    NegMin,
}

fn mask(w: u32) -> u128 {
    if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    }
}

fn min_signed(w: u32) -> i128 {
    -(1i128 << (w - 1))
}

fn max_signed(w: u32) -> i128 {
    (1i128 << (w - 1)) - 1
}

// ===== Definedness predicates (SMT, widening encodings) =====

/// `add nsw`: defined iff `bvadd(sext1 a, sext1 b) == sext1(bvadd a b)`.
pub fn c_add_nsw(a: Term, b: Term, _w: u32) -> Formula {
    let s = Term::BVAdd(
        Box::new(Term::SignExtend(1, Box::new(a.clone()))),
        Box::new(Term::SignExtend(1, Box::new(b.clone()))),
    );
    let wrapped = Term::SignExtend(1, Box::new(Term::BVAdd(Box::new(a), Box::new(b))));
    Formula::eq(s, wrapped)
}

/// `add nuw`: defined iff top bit of `bvadd(zext1 a, zext1 b)` is 0.
pub fn c_add_nuw(a: Term, b: Term, w: u32) -> Formula {
    let s = Term::BVAdd(
        Box::new(Term::ZeroExtend(1, Box::new(a))),
        Box::new(Term::ZeroExtend(1, Box::new(b))),
    );
    Formula::eq(Term::Extract(w, w, Box::new(s)), Term::bv_lit(0, 1))
}

/// `sub nsw`: defined iff `bvsub(sext1 a, sext1 b) == sext1(bvsub a b)`.
pub fn c_sub_nsw(a: Term, b: Term, _w: u32) -> Formula {
    let s = Term::BVSub(
        Box::new(Term::SignExtend(1, Box::new(a.clone()))),
        Box::new(Term::SignExtend(1, Box::new(b.clone()))),
    );
    let wrapped = Term::SignExtend(1, Box::new(Term::BVSub(Box::new(a), Box::new(b))));
    Formula::eq(s, wrapped)
}

/// `sub nuw`: defined iff `bvuge a b`.
pub fn c_sub_nuw(a: Term, b: Term, _w: u32) -> Formula {
    Formula::BvUGe(Box::new(a), Box::new(b))
}

/// `mul nsw`: defined iff `bvmul(sext_w a, sext_w b) == sext_w(bvmul a b)`.
pub fn c_mul_nsw(a: Term, b: Term, w: u32) -> Formula {
    let p = Term::BVMul(
        Box::new(Term::SignExtend(w, Box::new(a.clone()))),
        Box::new(Term::SignExtend(w, Box::new(b.clone()))),
    );
    let wrapped = Term::SignExtend(w, Box::new(Term::BVMul(Box::new(a), Box::new(b))));
    Formula::eq(p, wrapped)
}

/// `mul nuw`: defined iff upper `w` bits of `bvmul(zext_w a, zext_w b)` are 0.
pub fn c_mul_nuw(a: Term, b: Term, w: u32) -> Formula {
    let p = Term::BVMul(
        Box::new(Term::ZeroExtend(w, Box::new(a))),
        Box::new(Term::ZeroExtend(w, Box::new(b))),
    );
    Formula::eq(Term::Extract(2 * w - 1, w, Box::new(p)), Term::bv_lit(0, w))
}

/// `sdiv`/`srem`: defined iff `b != 0` and not (`a == MINs` and `b == -1`).
pub fn c_sdiv(a: Term, b: Term, w: u32) -> Formula {
    let not_zero = Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, w)));
    let min_term = Term::bv_lit(1u128 << (w - 1), w);
    let minus_one = Term::bv_lit(to_twos_complement(-1, w), w);
    let overflow = Formula::and(vec![Formula::eq(a, min_term), Formula::eq(b, minus_one)]);
    Formula::and(vec![not_zero, Formula::negate(overflow)])
}

/// `srem`: same definedness condition as `sdiv` (LLVM: `INT_MIN % -1` is UB).
pub fn c_srem(a: Term, b: Term, w: u32) -> Formula {
    c_sdiv(a, b, w)
}

/// `udiv`/`urem`: defined iff `b != 0`.
pub fn c_udiv(_a: Term, b: Term, w: u32) -> Formula {
    Formula::negate(Formula::eq(b, Term::bv_lit(0, w)))
}

/// `urem`: defined iff `b != 0`.
pub fn c_urem(_a: Term, b: Term, w: u32) -> Formula {
    Formula::negate(Formula::eq(b, Term::bv_lit(0, w)))
}

/// `shl`/`lshr`/`ashr`: defined iff `bvult b w`.
pub fn c_shl(_a: Term, b: Term, w: u32) -> Formula {
    Formula::BvULt(Box::new(b), Box::new(Term::bv_lit(w as u128, w)))
}

/// `lshr`: defined iff `bvult b w`.
pub fn c_lshr(_a: Term, b: Term, w: u32) -> Formula {
    Formula::BvULt(Box::new(b), Box::new(Term::bv_lit(w as u128, w)))
}

/// `ashr`: defined iff `bvult b w`.
pub fn c_ashr(_a: Term, b: Term, w: u32) -> Formula {
    Formula::BvULt(Box::new(b), Box::new(Term::bv_lit(w as u128, w)))
}

/// `neg` (= `sub 0, a nsw`): defined iff `a != MINs`.
pub fn c_neg(a: Term, w: u32) -> Formula {
    Formula::negate(Formula::eq(a, Term::bv_lit(1u128 << (w - 1), w)))
}

// ===== Concrete evaluator (returns result, or the Ub kind) =====

fn sv(a: u128, w: u32) -> i128 {
    from_twos_complement(a, w)
}

/// Evaluates `add nsw` concretely.
pub fn eval_c_add_nsw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let s = sv(a, w) + sv(b, w);
    if s < min_signed(w) || s > max_signed(w) {
        return Err(UbKind::AddNsw);
    }
    Ok(to_twos_complement(s, w))
}

/// Evaluates `add nuw` concretely.
pub fn eval_c_add_nuw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let s = (a & mask(w)) + (b & mask(w));
    if s > mask(w) {
        return Err(UbKind::AddNuw);
    }
    Ok(s & mask(w))
}

/// Evaluates `sub nsw` concretely.
pub fn eval_c_sub_nsw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let d = sv(a, w) - sv(b, w);
    if d < min_signed(w) || d > max_signed(w) {
        return Err(UbKind::SubNsw);
    }
    Ok(to_twos_complement(d, w))
}

/// Evaluates `sub nuw` concretely.
pub fn eval_c_sub_nuw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let (a, b) = (a & mask(w), b & mask(w));
    if a < b {
        return Err(UbKind::SubNuw);
    }
    Ok(a - b)
}

/// Evaluates `mul nsw` concretely.
pub fn eval_c_mul_nsw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let p = sv(a, w) * sv(b, w);
    if p < min_signed(w) || p > max_signed(w) {
        return Err(UbKind::MulNsw);
    }
    Ok(to_twos_complement(p, w))
}

/// Evaluates `mul nuw` concretely.
pub fn eval_c_mul_nuw(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let p = (a & mask(w)) * (b & mask(w));
    if p > mask(w) {
        return Err(UbKind::MulNuw);
    }
    Ok(p & mask(w))
}

/// Evaluates `sdiv` concretely.
pub fn eval_c_sdiv(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let (sa, sb) = (sv(a, w), sv(b, w));
    if sb == 0 {
        return Err(UbKind::DivZero);
    }
    if sa == min_signed(w) && sb == -1 {
        return Err(UbKind::DivOverflow);
    }
    Ok(to_twos_complement(sa / sb, w))
}

/// Evaluates `srem` concretely.
pub fn eval_c_srem(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let (sa, sb) = (sv(a, w), sv(b, w));
    if sb == 0 {
        return Err(UbKind::DivZero);
    }
    if sa == min_signed(w) && sb == -1 {
        return Err(UbKind::DivOverflow);
    }
    Ok(to_twos_complement(sa % sb, w))
}

/// Evaluates `udiv` concretely.
pub fn eval_c_udiv(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let (a, b) = (a & mask(w), b & mask(w));
    if b == 0 {
        return Err(UbKind::DivZero);
    }
    Ok(a / b)
}

/// Evaluates `urem` concretely.
pub fn eval_c_urem(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    let (a, b) = (a & mask(w), b & mask(w));
    if b == 0 {
        return Err(UbKind::DivZero);
    }
    Ok(a % b)
}

/// Evaluates `shl` concretely.
pub fn eval_c_shl(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    if b >= w as u128 {
        return Err(UbKind::ShiftRange);
    }
    Ok(((a & mask(w)) << (b as u32)) & mask(w))
}

/// Evaluates `lshr` concretely.
pub fn eval_c_lshr(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    if b >= w as u128 {
        return Err(UbKind::ShiftRange);
    }
    Ok((a & mask(w)) >> (b as u32))
}

/// Evaluates `ashr` concretely.
pub fn eval_c_ashr(a: u128, b: u128, w: u32) -> Result<u128, UbKind> {
    if b >= w as u128 {
        return Err(UbKind::ShiftRange);
    }
    let s = sv(a, w) >> (b as u32);
    Ok(to_twos_complement(s, w))
}

/// Evaluates `neg` concretely.
pub fn eval_c_neg(a: u128, w: u32) -> Result<u128, UbKind> {
    let s = sv(a, w);
    if s == min_signed(w) {
        return Err(UbKind::NegMin);
    }
    Ok(to_twos_complement(-s, w))
}
