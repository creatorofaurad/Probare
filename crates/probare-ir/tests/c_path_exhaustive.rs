//! Exhaustive C-path definedness tests (playbook T4 I1): concrete evaluator,
//! predicate-concrete-evaluation, and an independent i128 reference must agree
//! for every input pair at widths 4 and 8.

use std::collections::HashMap;

use probare_ir::*;

fn sv(a: u128, w: u32) -> i128 {
    from_twos_complement(a, w)
}
fn min_s(w: u32) -> i128 {
    -(1i128 << (w - 1))
}
fn max_s(w: u32) -> i128 {
    (1i128 << (w - 1)) - 1
}

fn pred_defined(f: &Formula) -> bool {
    match eval_formula(f, &HashMap::new()) {
        Ok(v) => v,
        Err(e) => panic!("ground formula must evaluate, got {e:?}"),
    }
}

/// Independent reference: is the operation defined (spec T4 LOGIC table)?
fn ref_defined(op: &str, a: u128, b: u128, w: u32) -> bool {
    let (sa, sb) = (sv(a, w), sv(b, w));
    let m = (1u128 << w) - 1;
    let (ua, ub) = (a & m, b & m);
    match op {
        "add_nsw" => (min_s(w)..=max_s(w)).contains(&(sa + sb)),
        "add_nuw" => ua + ub <= m,
        "sub_nsw" => (min_s(w)..=max_s(w)).contains(&(sa - sb)),
        "sub_nuw" => ua >= ub,
        "mul_nsw" => (min_s(w)..=max_s(w)).contains(&(sa * sb)),
        "mul_nuw" => ua * ub <= m,
        "sdiv" | "srem" => sb != 0 && !(sa == min_s(w) && sb == -1),
        "udiv" | "urem" => ub != 0,
        "shl" | "lshr" | "ashr" => ub < w as u128,
        "neg" => sa != min_s(w),
        _ => unreachable!("unknown op"),
    }
}

struct Row {
    op: &'static str,
    eval: fn(u128, u128, u32) -> Result<u128, UbKind>,
    pred: fn(Term, Term, u32) -> Formula,
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            op: "add_nsw",
            eval: eval_c_add_nsw,
            pred: c_add_nsw,
        },
        Row {
            op: "add_nuw",
            eval: eval_c_add_nuw,
            pred: c_add_nuw,
        },
        Row {
            op: "sub_nsw",
            eval: eval_c_sub_nsw,
            pred: c_sub_nsw,
        },
        Row {
            op: "sub_nuw",
            eval: eval_c_sub_nuw,
            pred: c_sub_nuw,
        },
        Row {
            op: "mul_nsw",
            eval: eval_c_mul_nsw,
            pred: c_mul_nsw,
        },
        Row {
            op: "mul_nuw",
            eval: eval_c_mul_nuw,
            pred: c_mul_nuw,
        },
        Row {
            op: "sdiv",
            eval: eval_c_sdiv,
            pred: c_sdiv,
        },
        Row {
            op: "srem",
            eval: eval_c_srem,
            pred: c_srem,
        },
        Row {
            op: "udiv",
            eval: eval_c_udiv,
            pred: c_udiv,
        },
        Row {
            op: "urem",
            eval: eval_c_urem,
            pred: c_urem,
        },
        Row {
            op: "shl",
            eval: eval_c_shl,
            pred: c_shl,
        },
        Row {
            op: "lshr",
            eval: eval_c_lshr,
            pred: c_lshr,
        },
        Row {
            op: "ashr",
            eval: eval_c_ashr,
            pred: c_ashr,
        },
    ]
}

#[test]
fn exhaustive_binary_ops_widths_4_and_8() {
    for w in [4u32, 8u32] {
        let limit = 1u128 << w;
        for row in rows() {
            for a in 0..limit {
                for b in 0..limit {
                    let ta = Term::bv_lit(a, w);
                    let tb = Term::bv_lit(b, w);
                    let expected = ref_defined(row.op, a, b, w);
                    let ev = (row.eval)(a, b, w).is_ok();
                    let pd = pred_defined(&(row.pred)(ta, tb, w));
                    assert_eq!(
                        ev, expected,
                        "{}({},{})@{} evaluator disagreement",
                        row.op, a, b, w
                    );
                    assert_eq!(
                        pd, expected,
                        "{}({},{})@{} predicate disagreement",
                        row.op, a, b, w
                    );
                }
            }
        }
    }
}

#[test]
fn exhaustive_neg_widths_4_and_8() {
    for w in [4u32, 8u32] {
        let limit = 1u128 << w;
        for a in 0..limit {
            let expected = ref_defined("neg", a, 0, w);
            let ev = eval_c_neg(a, w).is_ok();
            let pd = pred_defined(&c_neg(Term::bv_lit(a, w), w));
            assert_eq!(ev, expected, "neg({})@{} evaluator", a, w);
            assert_eq!(pd, expected, "neg({})@{} predicate", a, w);
        }
    }
}

#[test]
fn every_ub_kind_appears() {
    // Each Ub kind must be produced by at least one input (playbook I3).
    let w = 8u32;
    let all: std::collections::HashSet<UbKind> = [
        UbKind::AddNsw,
        UbKind::AddNuw,
        UbKind::SubNsw,
        UbKind::SubNuw,
        UbKind::MulNsw,
        UbKind::MulNuw,
        UbKind::DivZero,
        UbKind::DivOverflow,
        UbKind::ShiftRange,
        UbKind::NegMin,
    ]
    .into_iter()
    .collect();

    let mut seen = std::collections::HashSet::new();
    for a in 0u128..=255 {
        for b in 0u128..=255 {
            for r in rows() {
                if let Err(k) = (r.eval)(a, b, w) {
                    seen.insert(k);
                }
            }
        }
        if let Err(k) = eval_c_neg(a, w) {
            seen.insert(k);
        }
    }
    let missing: Vec<_> = all.difference(&seen).collect();
    assert!(missing.is_empty(), "Ub kinds never produced: {:?}", missing);
}

#[test]
fn mul_bit_bounds_sound_across_widths_and_extensions() {
    use probare_ir::{
        c_mul_nsw_with_bounds, c_mul_nuw_with_bounds, infer_term_bit_bounds, BitBounds, Formula,
        Sort,
    };
    use std::collections::HashMap;

    // 1. Real-world KVM idioms fold cleanly to Formula::True.
    let mut env: HashMap<String, BitBounds> = HashMap::new();
    let sym32_a = Term::ZeroExtend(32, Box::new(Term::var("tsc_khz", Sort::BitVec(32))));
    let sym32_b = Term::SignExtend(32, Box::new(Term::var("tol", Sort::BitVec(32))));
    assert_eq!(
        c_mul_nsw_with_bounds(sym32_b, sym32_a, 64, &|_| None),
        Formula::True
    );

    let sym64_a = Term::ZeroExtend(64, Box::new(Term::var("l1", Sort::BitVec(64))));
    let sym64_b = Term::ZeroExtend(64, Box::new(Term::var("l2", Sort::BitVec(64))));
    assert_eq!(
        c_mul_nuw_with_bounds(sym64_a, sym64_b, 128, &|_| None),
        Formula::True
    );

    // Tseitin var lookup resolves zext/sext bounds too.
    env.insert(
        "__tbv.z32".to_string(),
        infer_term_bit_bounds(
            &Term::ZeroExtend(32, Box::new(Term::var("a", Sort::BitVec(32)))),
            64,
            &|_| None,
        ),
    );
    env.insert(
        "__tbv.s32".to_string(),
        infer_term_bit_bounds(
            &Term::SignExtend(32, Box::new(Term::var("b", Sort::BitVec(32)))),
            64,
            &|_| None,
        ),
    );
    assert_eq!(
        c_mul_nsw_with_bounds(
            Term::var("__tbv.s32", Sort::BitVec(64)),
            Term::var("__tbv.z32", Sort::BitVec(64)),
            64,
            &|n| env.get(n).copied(),
        ),
        Formula::True
    );

    // 2. Boundary cases that MUST NOT fold to True.
    let s4_a = Term::SignExtend(4, Box::new(Term::var("a", Sort::BitVec(4))));
    let s5_b = Term::SignExtend(3, Box::new(Term::var("b", Sort::BitVec(5))));
    // (-8) * (-16) = +128 overflows i8 (4 + 5 = 9 > 8).
    assert_ne!(
        c_mul_nsw_with_bounds(s4_a, s5_b, 8, &|_| None),
        Formula::True
    );
    // (-1) * (-1) = +1 overflows signed i1.
    assert_ne!(
        c_mul_nsw_with_bounds(
            Term::var("x", Sort::BitVec(1)),
            Term::var("y", Sort::BitVec(1)),
            1,
            &|_| None,
        ),
        Formula::True
    );

    // 3. Brute-force exhaustion over small widths: whenever c_mul_*_with_bounds returns True,
    //    every concrete value satisfying those bounds must be defined.
    for w in 2u32..=8 {
        for sub_a in 1u32..w {
            for sub_b in 1u32..w {
                let za = Term::ZeroExtend(w - sub_a, Box::new(Term::var("a", Sort::BitVec(sub_a))));
                let zb = Term::ZeroExtend(w - sub_b, Box::new(Term::var("b", Sort::BitVec(sub_b))));
                let sa = Term::SignExtend(w - sub_a, Box::new(Term::var("a", Sort::BitVec(sub_a))));
                let sb = Term::SignExtend(w - sub_b, Box::new(Term::var("b", Sort::BitVec(sub_b))));

                let nuw_zz = c_mul_nuw_with_bounds(za.clone(), zb.clone(), w, &|_| None);
                let nsw_ss = c_mul_nsw_with_bounds(sa.clone(), sb.clone(), w, &|_| None);
                let nsw_sz = c_mul_nsw_with_bounds(sa.clone(), zb.clone(), w, &|_| None);

                let mask_a = (1u128 << sub_a) - 1;
                let mask_b = (1u128 << sub_b) - 1;
                for va in 0..=mask_a {
                    for vb in 0..=mask_b {
                        let s_va = probare_ir::to_twos_complement(
                            probare_ir::from_twos_complement(va, sub_a),
                            w,
                        );
                        let s_vb = probare_ir::to_twos_complement(
                            probare_ir::from_twos_complement(vb, sub_b),
                            w,
                        );
                        if nuw_zz == Formula::True {
                            assert!(eval_c_mul_nuw(va, vb, w).is_ok());
                        }
                        if nsw_ss == Formula::True {
                            assert!(eval_c_mul_nsw(s_va, s_vb, w).is_ok());
                        }
                        if nsw_sz == Formula::True {
                            assert!(eval_c_mul_nsw(s_va, vb, w).is_ok());
                        }
                    }
                }
            }
        }
    }
}
