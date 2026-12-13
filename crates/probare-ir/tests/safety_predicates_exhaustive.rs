//! Exhaustive unit tests for all safety predicates against mathematical i128 arithmetic
//! over all values for 8-bit types (spec section 4.3.5 and step S2).

use std::collections::HashMap;

use probare_ir::{
    eval_formula, safe_add, safe_cast, safe_div, safe_index, safe_mul, safe_neg, safe_rem,
    safe_shift, safe_sub, to_twos_complement, EvalError, Term,
};

fn eval_ok(res: Result<bool, EvalError>) -> bool {
    if let Ok(val) = res {
        val
    } else {
        assert!(res.is_ok());
        false
    }
}

#[test]
fn test_exhaustive_safe_add_u8() {
    let empty_env = HashMap::new();
    for a in 0u128..=255 {
        for b in 0u128..=255 {
            let formula = safe_add(Term::bv_lit(a, 8), Term::bv_lit(b, 8), false, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let expected = (a + b) <= 255;
            assert_eq!(
                result, expected,
                "safe_add(u8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_add_i8() {
    let empty_env = HashMap::new();
    for a in -128i128..=127 {
        for b in -128i128..=127 {
            let ta = Term::bv_lit(to_twos_complement(a, 8), 8);
            let tb = Term::bv_lit(to_twos_complement(b, 8), 8);
            let formula = safe_add(ta, tb, true, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let math_sum = a + b;
            let expected = (-128..=127).contains(&math_sum);
            assert_eq!(
                result, expected,
                "safe_add(i8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_sub_u8() {
    let empty_env = HashMap::new();
    for a in 0u128..=255 {
        for b in 0u128..=255 {
            let formula = safe_sub(Term::bv_lit(a, 8), Term::bv_lit(b, 8), false, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let expected = a >= b;
            assert_eq!(
                result, expected,
                "safe_sub(u8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_sub_i8() {
    let empty_env = HashMap::new();
    for a in -128i128..=127 {
        for b in -128i128..=127 {
            let ta = Term::bv_lit(to_twos_complement(a, 8), 8);
            let tb = Term::bv_lit(to_twos_complement(b, 8), 8);
            let formula = safe_sub(ta, tb, true, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let math_diff = a - b;
            let expected = (-128..=127).contains(&math_diff);
            assert_eq!(
                result, expected,
                "safe_sub(i8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_mul_u8() {
    let empty_env = HashMap::new();
    for a in 0u128..=255 {
        for b in 0u128..=255 {
            let formula = safe_mul(Term::bv_lit(a, 8), Term::bv_lit(b, 8), false, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let expected = (a * b) <= 255;
            assert_eq!(
                result, expected,
                "safe_mul(u8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_mul_i8() {
    let empty_env = HashMap::new();
    for a in -128i128..=127 {
        for b in -128i128..=127 {
            let ta = Term::bv_lit(to_twos_complement(a, 8), 8);
            let tb = Term::bv_lit(to_twos_complement(b, 8), 8);
            let formula = safe_mul(ta, tb, true, 8);
            let result = eval_ok(eval_formula(&formula, &empty_env));
            let math_prod = a * b;
            let expected = (-128..=127).contains(&math_prod);
            assert_eq!(
                result, expected,
                "safe_mul(i8) failed for a={}, b={}: got {}, expected {}",
                a, b, result, expected
            );
        }
    }
}

#[test]
fn test_exhaustive_safe_neg_i8() {
    let empty_env = HashMap::new();
    for a in -128i128..=127 {
        let ta = Term::bv_lit(to_twos_complement(a, 8), 8);
        let formula = safe_neg(ta, true, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        let math_neg = -a;
        let expected = (-128..=127).contains(&math_neg);
        assert_eq!(
            result, expected,
            "safe_neg(i8) failed for a={}: got {}, expected {}",
            a, result, expected
        );
    }
}

#[test]
fn test_exhaustive_safe_div_rem_u8() {
    let empty_env = HashMap::new();
    for a in 0u128..=255 {
        for b in 0u128..=255 {
            let f_div = safe_div(Term::bv_lit(a, 8), Term::bv_lit(b, 8), false, 8);
            let f_rem = safe_rem(Term::bv_lit(a, 8), Term::bv_lit(b, 8), false, 8);
            let res_div = eval_ok(eval_formula(&f_div, &empty_env));
            let res_rem = eval_ok(eval_formula(&f_rem, &empty_env));
            let expected = b != 0;
            assert_eq!(res_div, expected);
            assert_eq!(res_rem, expected);
        }
    }
}

#[test]
fn test_exhaustive_safe_div_rem_i8() {
    let empty_env = HashMap::new();
    for a in -128i128..=127 {
        for b in -128i128..=127 {
            let ta = Term::bv_lit(to_twos_complement(a, 8), 8);
            let tb = Term::bv_lit(to_twos_complement(b, 8), 8);
            let f_div = safe_div(ta.clone(), tb.clone(), true, 8);
            let f_rem = safe_rem(ta, tb, true, 8);
            let res_div = eval_ok(eval_formula(&f_div, &empty_env));
            let res_rem = eval_ok(eval_formula(&f_rem, &empty_env));
            let expected = b != 0 && !(a == -128 && b == -1);
            assert_eq!(res_div, expected);
            assert_eq!(res_rem, expected);
        }
    }
}

#[test]
fn test_exhaustive_safe_shift() {
    let empty_env = HashMap::new();
    for amt in 0u128..=255 {
        let formula = safe_shift(Term::bv_lit(amt, 8), false, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, amt < 8);
    }

    for amt in -128i128..=127 {
        let formula = safe_shift(Term::bv_lit(to_twos_complement(amt, 8), 8), true, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, (0..8).contains(&amt));
    }
}

#[test]
fn test_exhaustive_safe_index() {
    let empty_env = HashMap::new();
    let n = 10u64;
    for i in -128i128..=127 {
        let formula = safe_index(Term::bv_lit(to_twos_complement(i, 8), 8), n, true, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, i >= 0 && (i as u64) < n);
    }
    for i in 0u128..=255 {
        let formula = safe_index(Term::bv_lit(i, 8), n, false, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, (i as u64) < n);
    }
}

#[test]
fn test_exhaustive_safe_cast_8bit() {
    let empty_env = HashMap::new();
    // u8 as i8
    for v in 0u128..=255 {
        let formula = safe_cast(Term::bv_lit(v, 8), false, 8, true, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, v <= 127);
    }

    // i8 as u8
    for v in -128i128..=127 {
        let formula = safe_cast(Term::bv_lit(to_twos_complement(v, 8), 8), true, 8, false, 8);
        let result = eval_ok(eval_formula(&formula, &empty_env));
        assert_eq!(result, v >= 0);
    }
}

#[test]
fn test_killer_m91_widening_ext_w() {
    let empty_env = HashMap::new();
    // 255 + 1 overflows u8, safe_add must report false
    let f = safe_add(Term::bv_lit(255, 8), Term::bv_lit(1, 8), false, 8);
    let res = eval_ok(eval_formula(&f, &empty_env));
    assert!(!res, "255 + 1 must not be safe for u8");
}

#[test]
fn test_killer_m94_neg_min() {
    let empty_env = HashMap::new();
    // -(-128) overflows i8, safe_neg must report false
    let f = safe_neg(Term::bv_lit(to_twos_complement(-128, 8), 8), true, 8);
    let res = eval_ok(eval_formula(&f, &empty_env));
    assert!(!res, "-(-128) must not be safe for i8");

    // -(-127) is safe
    let f_ok = safe_neg(Term::bv_lit(to_twos_complement(-127, 8), 8), true, 8);
    let res_ok = eval_ok(eval_formula(&f_ok, &empty_env));
    assert!(res_ok, "-(-127) must be safe for i8");
}

#[test]
fn test_killer_m95_cast_sign_extension() {
    let empty_env = HashMap::new();
    // 200u8 as i16: if zero-extended, fits in i16 (200 <= 32767). If mistakenly sign-extended, it would be negative!
    let f = safe_cast(Term::bv_lit(200, 8), false, 8, true, 16);
    let res = eval_ok(eval_formula(&f, &empty_env));
    assert!(res, "200u8 as i16 is safe and positive");
}

#[test]
fn test_killer_m109_eval_sdiv() {
    let empty_env = HashMap::new();
    // 6 / 2 == 3, not 12
    let term = Term::BVSDiv(Box::new(Term::bv_lit(6, 8)), Box::new(Term::bv_lit(2, 8)));
    let val = match probare_ir::eval_term(&term, &empty_env) {
        Ok(v) => v,
        Err(e) => panic!("eval_term error: {e:?}"),
    };
    assert_eq!(val, probare_ir::ModelValue::BitVec(3, 8));
}

#[test]
fn test_killer_m23_signed_negative_index() {
    let empty_env = HashMap::new();
    let neg_one = Term::bv_lit(to_twos_complement(-1, 32), 32);
    let f = probare_ir::safe_index(neg_one, 4, true, 32);
    let res = eval_ok(eval_formula(&f, &empty_env));
    assert!(!res, "signed index -1 must be rejected as out of bounds");
}

#[test]
fn test_killer_m34_signed_negative_shift() {
    let empty_env = HashMap::new();
    let neg_one = Term::bv_lit(to_twos_complement(-1, 32), 32);
    let f = probare_ir::safe_shift(neg_one, true, 32);
    let res = eval_ok(eval_formula(&f, &empty_env));
    assert!(!res, "signed shift amount -1 must be rejected");
}
