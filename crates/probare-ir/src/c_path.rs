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

fn signed_bounds(w: u32) -> (i128, i128) {
    if w >= 128 {
        (i128::MIN, i128::MAX)
    } else {
        (-(1i128 << (w - 1)), ((1u128 << (w - 1)) - 1) as i128)
    }
}

fn min_signed(w: u32) -> i128 {
    signed_bounds(w).0
}

fn max_signed(w: u32) -> i128 {
    signed_bounds(w).1
}

fn split_const_commutative<'a>(a: &'a Term, b: &'a Term, w: u32) -> Option<(&'a Term, u128)> {
    if !(1..=128).contains(&w) {
        return None;
    }
    match (a, b) {
        (_, Term::BitVecLit(val, bw)) if *bw == w => Some((a, *val & mask(w))),
        (Term::BitVecLit(val, bw), _) if *bw == w => Some((b, *val & mask(w))),
        _ => None,
    }
}

fn signed_interval_formula(x: &Term, lo: i128, hi: i128, w: u32) -> Formula {
    Formula::and(vec![
        Formula::BvSGe(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(to_twos_complement(lo, w), w)),
        ),
        Formula::BvSLe(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(to_twos_complement(hi, w), w)),
        ),
    ])
}

// ===== Definedness predicates (SMT, widening encodings) =====

/// `add nsw`: defined iff `bvadd(sext1 a, sext1 b) == sext1(bvadd a b)`.
pub fn c_add_nsw(a: Term, b: Term, w: u32) -> Formula {
    if let Some((x, bits)) = split_const_commutative(&a, &b, w) {
        let c = sv(bits, w);
        let (min_s, max_s) = signed_bounds(w);
        match c.cmp(&0) {
            std::cmp::Ordering::Equal => return Formula::True,
            std::cmp::Ordering::Greater => {
                return Formula::BvSLe(
                    Box::new(x.clone()),
                    Box::new(Term::bv_lit(to_twos_complement(max_s - c, w), w)),
                );
            }
            std::cmp::Ordering::Less => {
                return Formula::BvSGe(
                    Box::new(x.clone()),
                    Box::new(Term::bv_lit(to_twos_complement(min_s - c, w), w)),
                );
            }
        }
    }
    let s = Term::BVAdd(
        Box::new(Term::SignExtend(1, Box::new(a.clone()))),
        Box::new(Term::SignExtend(1, Box::new(b.clone()))),
    );
    let wrapped = Term::SignExtend(1, Box::new(Term::BVAdd(Box::new(a), Box::new(b))));
    Formula::eq(s, wrapped)
}

/// `add nuw`: defined iff top bit of `bvadd(zext1 a, zext1 b)` is 0.
pub fn c_add_nuw(a: Term, b: Term, w: u32) -> Formula {
    if let Some((x, bits)) = split_const_commutative(&a, &b, w) {
        if bits == 0 {
            return Formula::True;
        }
        return Formula::BvULe(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(mask(w) - bits, w)),
        );
    }
    let s = Term::BVAdd(
        Box::new(Term::ZeroExtend(1, Box::new(a))),
        Box::new(Term::ZeroExtend(1, Box::new(b))),
    );
    Formula::eq(Term::Extract(w, w, Box::new(s)), Term::bv_lit(0, 1))
}

/// `sub nsw`: defined iff `bvsub(sext1 a, sext1 b) == sext1(bvsub a b)`.
pub fn c_sub_nsw(a: Term, b: Term, w: u32) -> Formula {
    if (1..=128).contains(&w) {
        let (min_s, max_s) = signed_bounds(w);
        if let Term::BitVecLit(bits, bw) = &b {
            if *bw == w {
                let c = sv(*bits, w);
                match c.cmp(&0) {
                    std::cmp::Ordering::Equal => return Formula::True,
                    std::cmp::Ordering::Greater => {
                        return Formula::BvSGe(
                            Box::new(a),
                            Box::new(Term::bv_lit(to_twos_complement(min_s + c, w), w)),
                        );
                    }
                    std::cmp::Ordering::Less => {
                        return Formula::BvSLe(
                            Box::new(a),
                            Box::new(Term::bv_lit(to_twos_complement(max_s + c, w), w)),
                        );
                    }
                }
            }
        }
        if let Term::BitVecLit(bits, bw) = &a {
            if *bw == w {
                let c = sv(*bits, w);
                if c == -1 {
                    return Formula::True;
                } else if c >= 0 {
                    return Formula::BvSGe(
                        Box::new(b),
                        Box::new(Term::bv_lit(to_twos_complement(c - max_s, w), w)),
                    );
                } else {
                    let hi = c.wrapping_sub(min_s);
                    return Formula::BvSLe(
                        Box::new(b),
                        Box::new(Term::bv_lit(to_twos_complement(hi, w), w)),
                    );
                }
            }
        }
    }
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

/// Proven bit-width bounds `(u_bits, s_bits)` on a term of bit-width `w`:
/// - `0 <= uval(t) < 2^{u_bits}` when `u_bits < 128`
/// - `-2^{s_bits - 1} <= sval(t) <= 2^{s_bits - 1} - 1` (with `1 <= s_bits <= w`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitBounds {
    /// Tight unsigned bit-width upper bound (`0..=w`).
    pub u_bits: u32,
    /// Tight signed bit-width upper bound (`1..=w`).
    pub s_bits: u32,
}

impl BitBounds {
    /// Returns full-width unconstrained bounds for a `w`-bit term.
    pub fn unconstrained(w: u32) -> Self {
        Self {
            u_bits: w,
            s_bits: w.max(1),
        }
    }
}

/// Structurally infers sound bit-width bounds on `term` of bit-width `w`,
/// resolving named Tseitin / SSA variables through `lookup`.
pub fn infer_term_bit_bounds(
    term: &Term,
    w: u32,
    lookup: &dyn Fn(&str) -> Option<BitBounds>,
) -> BitBounds {
    infer_term_bit_bounds_depth(term, w, lookup, 16)
}

fn literal_shift_u32(t: &Term) -> Option<u32> {
    if let Term::BitVecLit(k, _) = t {
        u32::try_from(*k).ok()
    } else {
        None
    }
}

fn infer_term_bit_bounds_depth(
    term: &Term,
    w: u32,
    lookup: &dyn Fn(&str) -> Option<BitBounds>,
    depth: u8,
) -> BitBounds {
    if w == 0 {
        return BitBounds {
            u_bits: 0,
            s_bits: 1,
        };
    }
    if depth == 0 {
        return BitBounds::unconstrained(w);
    }
    match term {
        Term::Var(name, _) => lookup(name)
            .map(|b| BitBounds {
                u_bits: b.u_bits.min(w),
                s_bits: b.s_bits.clamp(1, w),
            })
            .unwrap_or_else(|| BitBounds::unconstrained(w)),
        Term::BoolLit(b) => BitBounds {
            u_bits: u32::from(*b),
            s_bits: if w == 1 { 1 } else { u32::from(*b) + 1 },
        },
        Term::BitVecLit(v, bw) => {
            if *bw == 0 || *bw > 128 {
                return BitBounds::unconstrained(w);
            }
            let val = *v & mask(*bw);
            let u_bits = if val == 0 {
                0
            } else {
                128 - val.leading_zeros()
            };
            let sval = sv(val, *bw);
            let s_bits = if sval >= 0 {
                (u_bits + 1).min(*bw)
            } else {
                let mag_minus_1 = sval.unsigned_abs() - 1;
                let mag_bits = if mag_minus_1 == 0 {
                    0
                } else {
                    128 - mag_minus_1.leading_zeros()
                };
                (mag_bits + 1).min(*bw)
            };
            BitBounds {
                u_bits: u_bits.min(w),
                s_bits: s_bits.clamp(1, w),
            }
        }
        Term::ZeroExtend(k, inner) => {
            let iw = w.saturating_sub(*k).max(1);
            let ib = infer_term_bit_bounds_depth(inner, iw, lookup, depth - 1);
            let u_bits = ib.u_bits.min(iw);
            let s_bits = if u_bits < w { u_bits + 1 } else { w };
            BitBounds { u_bits, s_bits }
        }
        Term::SignExtend(k, inner) => {
            let iw = w.saturating_sub(*k).max(1);
            let ib = infer_term_bit_bounds_depth(inner, iw, lookup, depth - 1);
            let s_bits = ib.s_bits.min(iw).max(1);
            let u_bits = if ib.u_bits < iw { ib.u_bits } else { w };
            BitBounds { u_bits, s_bits }
        }
        Term::Extract(hi, lo, _) => {
            let ew = hi.saturating_sub(*lo).saturating_add(1).min(w);
            let s_bits = if ew < w { ew + 1 } else { w };
            BitBounds { u_bits: ew, s_bits }
        }
        Term::BVAnd(a, b) => {
            let ba = infer_term_bit_bounds_depth(a, w, lookup, depth - 1);
            let bb = infer_term_bit_bounds_depth(b, w, lookup, depth - 1);
            let u_bits = ba.u_bits.min(bb.u_bits);
            let s_bits = if u_bits < w {
                u_bits + 1
            } else {
                ba.s_bits.max(bb.s_bits)
            };
            BitBounds { u_bits, s_bits }
        }
        Term::BVOr(a, b) | Term::BVXor(a, b) => {
            let ba = infer_term_bit_bounds_depth(a, w, lookup, depth - 1);
            let bb = infer_term_bit_bounds_depth(b, w, lookup, depth - 1);
            BitBounds {
                u_bits: ba.u_bits.max(bb.u_bits),
                s_bits: ba.s_bits.max(bb.s_bits),
            }
        }
        Term::BVLshr(a, b) => {
            if let Some(k) = literal_shift_u32(b) {
                if k < w {
                    let ba = infer_term_bit_bounds_depth(a, w, lookup, depth - 1);
                    let u_bits = ba.u_bits.saturating_sub(k);
                    let s_bits = if u_bits < w { u_bits + 1 } else { w };
                    return BitBounds { u_bits, s_bits };
                }
            }
            BitBounds::unconstrained(w)
        }
        Term::BVAshr(a, b) => {
            if let Some(k) = literal_shift_u32(b) {
                if k < w {
                    let ba = infer_term_bit_bounds_depth(a, w, lookup, depth - 1);
                    let s_bits = ba.s_bits.saturating_sub(k).max(1);
                    let u_bits = if ba.u_bits < w {
                        ba.u_bits.saturating_sub(k)
                    } else {
                        w
                    };
                    return BitBounds { u_bits, s_bits };
                }
            }
            BitBounds::unconstrained(w)
        }
        Term::Ite(_, t, f) => {
            let bt = infer_term_bit_bounds_depth(t, w, lookup, depth - 1);
            let bf = infer_term_bit_bounds_depth(f, w, lookup, depth - 1);
            BitBounds {
                u_bits: bt.u_bits.max(bf.u_bits),
                s_bits: bt.s_bits.max(bf.s_bits),
            }
        }
        _ => BitBounds::unconstrained(w),
    }
}

/// `mul nsw`: defined iff `bvmul(sext_w a, sext_w b) == sext_w(bvmul a b)`.
///
/// Uses bit-width bounds (e.g. `sext(i32) * zext(i32)` in `i64`) and exact
/// constant-multiplier intervals to fold algebraically non-overflowing
/// products without emitting a `2*w`-bit multiplier.
pub fn c_mul_nsw(a: Term, b: Term, w: u32) -> Formula {
    c_mul_nsw_with_bounds(a, b, w, &|_| None)
}

/// Like [`c_mul_nsw`], resolving SSA/Tseitin variable bit-width bounds via `lookup`.
pub fn c_mul_nsw_with_bounds(
    a: Term,
    b: Term,
    w: u32,
    lookup: &dyn Fn(&str) -> Option<BitBounds>,
) -> Formula {
    if let Some((x, bits)) = split_const_commutative(&a, &b, w) {
        let c = sv(bits, w);
        if c == 0 || c == 1 {
            return Formula::True;
        }
        if c == -1 {
            return Formula::negate(Formula::eq(x.clone(), Term::bv_lit(1u128 << (w - 1), w)));
        }
        let (min_s, max_s) = signed_bounds(w);
        let (lo, hi) = if c > 0 {
            (min_s / c, max_s / c)
        } else {
            (max_s / c, min_s / c)
        };
        return signed_interval_formula(x, lo, hi, w);
    }
    if (1..=128).contains(&w) {
        let ba = infer_term_bit_bounds(&a, w, lookup);
        let bb = infer_term_bit_bounds(&b, w, lookup);
        let safe = ba.u_bits == 0
            || bb.u_bits == 0
            || (ba.u_bits < w && bb.u_bits < w && ba.u_bits + bb.u_bits <= w - 1)
            || (ba.u_bits < w && bb.s_bits + ba.u_bits <= w)
            || (bb.u_bits < w && ba.s_bits + bb.u_bits <= w)
            || (ba.s_bits + bb.s_bits <= w);
        if safe {
            return Formula::True;
        }
    }
    let p = Term::BVMul(
        Box::new(Term::SignExtend(w, Box::new(a.clone()))),
        Box::new(Term::SignExtend(w, Box::new(b.clone()))),
    );
    let wrapped = Term::SignExtend(w, Box::new(Term::BVMul(Box::new(a), Box::new(b))));
    Formula::eq(p, wrapped)
}

/// `mul nuw`: defined iff upper `w` bits of `bvmul(zext_w a, zext_w b)` are 0.
///
/// Uses bit-width bounds (`zext(i64) * zext(i64)` in `i128`) and exact
/// constant-multiplier bounds (`x <= UMAX_w / c`) to avoid `2*w`-bit multipliers.
pub fn c_mul_nuw(a: Term, b: Term, w: u32) -> Formula {
    c_mul_nuw_with_bounds(a, b, w, &|_| None)
}

/// Like [`c_mul_nuw`], resolving SSA/Tseitin variable bit-width bounds via `lookup`.
pub fn c_mul_nuw_with_bounds(
    a: Term,
    b: Term,
    w: u32,
    lookup: &dyn Fn(&str) -> Option<BitBounds>,
) -> Formula {
    if let Some((x, bits)) = split_const_commutative(&a, &b, w) {
        if bits <= 1 {
            return Formula::True;
        }
        return Formula::BvULe(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(mask(w) / bits, w)),
        );
    }
    if (1..=128).contains(&w) {
        let ba = infer_term_bit_bounds(&a, w, lookup);
        let bb = infer_term_bit_bounds(&b, w, lookup);
        if ba.u_bits == 0 || bb.u_bits == 0 || ba.u_bits + bb.u_bits <= w {
            return Formula::True;
        }
    }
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
