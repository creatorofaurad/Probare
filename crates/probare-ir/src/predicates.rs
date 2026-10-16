//! Standard extend-and-compare safety predicates (spec section 4.3.5).

use probare_core::mutant;

use crate::formula::Formula;
use crate::term::Term;

/// Converts a signed integer to two's complement bit-vector representation of given width.
pub fn to_twos_complement(val: i128, width: u32) -> u128 {
    let mask = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    (val as u128) & mask
}

/// Converts a two's complement bit-vector representation to signed integer.
pub fn from_twos_complement(val: u128, width: u32) -> i128 {
    let mask = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let v = val & mask;
    if width < 128 && (v & (1u128 << (width - 1))) != 0 {
        let sign_ext = !mask;
        (v | sign_ext) as i128
    } else {
        v as i128
    }
}

/// Computes safety predicate for addition `a + b`.
pub fn safe_add(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M28", true, false) {
        return Formula::True;
    }
    let ext_w = mutant!("M91", w, w + 1);
    if is_signed {
        let a_ext = Term::SignExtend(1, Box::new(a));
        let b_ext = Term::SignExtend(1, Box::new(b));
        let sum = Term::BVAdd(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(sum.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(sum), Box::new(max_term)),
        ])
    } else {
        let a_ext = Term::ZeroExtend(1, Box::new(a));
        let b_ext = Term::ZeroExtend(1, Box::new(b));
        let sum = Term::BVAdd(Box::new(a_ext), Box::new(b_ext));

        let max_val = (1u128 << w) - 1;
        let max_term = Term::bv_lit(max_val, ext_w);

        Formula::BvULe(Box::new(sum), Box::new(max_term))
    }
}

/// Computes safety predicate for subtraction `a - b`.
pub fn safe_sub(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M29", true, false) {
        return Formula::True;
    }
    if is_signed {
        let ext_w = w + 1;
        let a_ext = Term::SignExtend(1, Box::new(a));
        let b_ext = Term::SignExtend(1, Box::new(b));
        let diff = Term::BVSub(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(diff.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(diff), Box::new(max_term)),
        ])
    } else {
        Formula::BvUGe(Box::new(a), Box::new(b))
    }
}

/// Computes safety predicate for multiplication `a * b`.
pub fn safe_mul(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M30", true, false) {
        return Formula::True;
    }
    let ext_w = 2 * w;
    if is_signed {
        let a_ext = Term::SignExtend(w, Box::new(a));
        let b_ext = Term::SignExtend(w, Box::new(b));
        let prod = Term::BVMul(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(prod.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(prod), Box::new(max_term)),
        ])
    } else {
        let a_ext = Term::ZeroExtend(w, Box::new(a));
        let b_ext = Term::ZeroExtend(w, Box::new(b));
        let prod = Term::BVMul(Box::new(a_ext), Box::new(b_ext));

        let max_val = (1u128 << w) - 1;
        let max_term = Term::bv_lit(max_val, ext_w);

        Formula::BvULe(Box::new(prod), Box::new(max_term))
    }
}

/// Computes safety predicate for unary minus `-a`.
pub fn safe_neg(a: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M31", true, false) {
        return Formula::True;
    }
    if is_signed {
        let min_val = mutant!("M94", (1u128 << (w - 1)) + 1, 1u128 << (w - 1));
        Formula::negate(Formula::eq(a, Term::bv_lit(min_val, w)))
    } else {
        Formula::False
    }
}

/// Computes safety predicate for division `a / b`.
pub fn safe_div(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    let div_zero = if mutant!("M24", true, false) {
        Formula::True
    } else {
        Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, w)))
    };
    if is_signed {
        let min_val = 1u128 << (w - 1);
        let minus_one = to_twos_complement(-1, w);
        let overflow = if mutant!("M26", true, false) {
            Formula::False
        } else {
            Formula::and(vec![
                Formula::eq(a, Term::bv_lit(min_val, w)),
                Formula::eq(b, Term::bv_lit(minus_one, w)),
            ])
        };
        Formula::and(vec![div_zero, Formula::negate(overflow)])
    } else {
        div_zero
    }
}

/// Computes safety predicate for remainder `a % b`.
pub fn safe_rem(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    let div_zero = if mutant!("M25", true, false) {
        Formula::True
    } else {
        Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, w)))
    };
    if is_signed {
        let min_val = 1u128 << (w - 1);
        let minus_one = to_twos_complement(-1, w);
        let overflow = if mutant!("M27", true, false) {
            Formula::False
        } else {
            Formula::and(vec![
                Formula::eq(a, Term::bv_lit(min_val, w)),
                Formula::eq(b, Term::bv_lit(minus_one, w)),
            ])
        };
        Formula::and(vec![div_zero, Formula::negate(overflow)])
    } else {
        div_zero
    }
}

/// Computes safety predicate for bitwise shift `a << amount` or `a >> amount`.
pub fn safe_shift(amount: Term, is_signed: bool, w: u32) -> Formula {
    let limit = Term::bv_lit(w as u128, w);
    if is_signed {
        let ge_zero = if mutant!("M34", true, false) {
            Formula::True
        } else {
            Formula::BvSGe(Box::new(amount.clone()), Box::new(Term::bv_lit(0, w)))
        };
        let lt_limit = if mutant!("M33", true, false) {
            Formula::True
        } else {
            Formula::BvSLt(Box::new(amount), Box::new(limit))
        };
        Formula::and(vec![ge_zero, lt_limit])
    } else if mutant!("M33", true, false) {
        Formula::True
    } else {
        Formula::BvULt(Box::new(amount), Box::new(limit))
    }
}

/// Computes safety predicate for array index `a[idx]`.
pub fn safe_index(idx: Term, bound_n: u64, idx_signed: bool, idx_w: u32) -> Formula {
    let ext_w = idx_w + 1;
    let idx_ext = if idx_signed {
        Term::SignExtend(1, Box::new(idx))
    } else {
        Term::ZeroExtend(1, Box::new(idx))
    };
    let zero_term = Term::bv_lit(0, ext_w);
    let bound_term = Term::bv_lit(bound_n as u128, ext_w);

    let ge_check = if mutant!("M23", true, false) {
        Formula::True
    } else {
        Formula::BvSGe(Box::new(idx_ext.clone()), Box::new(zero_term))
    };

    let lt_check = if mutant!("M22", true, false) {
        Formula::BvSLe(Box::new(idx_ext), Box::new(bound_term))
    } else {
        Formula::BvSLt(Box::new(idx_ext), Box::new(bound_term))
    };

    Formula::and(vec![ge_check, lt_check])
}

/// Computes safety predicate for cast `e as T`.
pub fn safe_cast(e: Term, src_signed: bool, src_w: u32, dst_signed: bool, dst_w: u32) -> Formula {
    let ext_w = src_w.max(dst_w) + 1;
    let e_ext = if mutant!("M95", !src_signed, src_signed) {
        Term::SignExtend(ext_w - src_w, Box::new(e))
    } else {
        Term::ZeroExtend(ext_w - src_w, Box::new(e))
    };

    let (dst_min, dst_max) = if dst_signed {
        (-(1i128 << (dst_w - 1)), (1i128 << (dst_w - 1)) - 1)
    } else {
        (0i128, (1i128 << dst_w) - 1)
    };

    let min_term = Term::bv_lit(to_twos_complement(dst_min, ext_w), ext_w);
    let max_term = Term::bv_lit(to_twos_complement(dst_max, ext_w), ext_w);

    let ge_check = if mutant!("M36", true, false) {
        Formula::True
    } else {
        Formula::BvSGe(Box::new(e_ext.clone()), Box::new(min_term))
    };

    let le_check = if mutant!("M35", true, false) {
        Formula::True
    } else {
        Formula::BvSLe(Box::new(e_ext), Box::new(max_term))
    };

    Formula::and(vec![ge_check, le_check])
}
