//! Three-way C-path agreement with real solvers (playbook T4 I2): the SMT
//! encoding (solved by both z3 and cvc5), the concrete evaluator, and an
//! independent i128 reference must agree on boundary inputs at widths 16/32/64.

use probare_driver::{is_available, run_solver, SolverAnswer, SolverConfig};
use probare_ir::*;
use std::time::Duration;

fn sv(a: u128, w: u32) -> i128 {
    from_twos_complement(a, w)
}
fn min_s(w: u32) -> i128 {
    -(1i128 << (w - 1))
}
fn max_s(w: u32) -> i128 {
    (1i128 << (w - 1)) - 1
}

fn ref_defined(op: &str, a: u128, b: u128, w: u32) -> bool {
    let (sa, sb) = (sv(a, w), sv(b, w));
    let m = if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    };
    match op {
        "add_nsw" => (min_s(w)..=max_s(w)).contains(&(sa + sb)),
        "add_nuw" => (a & m) + (b & m) <= m,
        "sub_nsw" => (min_s(w)..=max_s(w)).contains(&(sa - sb)),
        "sub_nuw" => (a & m) >= (b & m),
        "mul_nsw" => (min_s(w)..=max_s(w)).contains(&(sa * sb)),
        "mul_nuw" => (a & m) * (b & m) <= m,
        "sdiv" | "srem" => sb != 0 && !(sa == min_s(w) && sb == -1),
        "udiv" | "urem" => (b & m) != 0,
        "shl" | "lshr" | "ashr" => (b & m) < w as u128,
        _ => unreachable!(),
    }
}

struct Row {
    op: &'static str,
    pred: fn(Term, Term, u32) -> Formula,
    eval: fn(u128, u128, u32) -> Result<u128, UbKind>,
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            op: "add_nsw",
            pred: c_add_nsw,
            eval: eval_c_add_nsw,
        },
        Row {
            op: "add_nuw",
            pred: c_add_nuw,
            eval: eval_c_add_nuw,
        },
        Row {
            op: "sub_nsw",
            pred: c_sub_nsw,
            eval: eval_c_sub_nsw,
        },
        Row {
            op: "sub_nuw",
            pred: c_sub_nuw,
            eval: eval_c_sub_nuw,
        },
        Row {
            op: "mul_nsw",
            pred: c_mul_nsw,
            eval: eval_c_mul_nsw,
        },
        Row {
            op: "mul_nuw",
            pred: c_mul_nuw,
            eval: eval_c_mul_nuw,
        },
        Row {
            op: "sdiv",
            pred: c_sdiv,
            eval: eval_c_sdiv,
        },
        Row {
            op: "srem",
            pred: c_srem,
            eval: eval_c_srem,
        },
        Row {
            op: "udiv",
            pred: c_udiv,
            eval: eval_c_udiv,
        },
        Row {
            op: "urem",
            pred: c_urem,
            eval: eval_c_urem,
        },
        Row {
            op: "shl",
            pred: c_shl,
            eval: eval_c_shl,
        },
        Row {
            op: "lshr",
            pred: c_lshr,
            eval: eval_c_lshr,
        },
        Row {
            op: "ashr",
            pred: c_ashr,
            eval: eval_c_ashr,
        },
    ]
}

/// Returns true if the SMT encoding of the predicate is valid (i.e. "defined").
fn smt_defined(pred: &Formula, config: &SolverConfig) -> bool {
    let query = probare_smt::emit_query(&[], pred);
    match run_solver(config, &query) {
        Ok(SolverAnswer::Unsat) => true, // `not goal` unsat => goal valid
        Ok(_) => false,
        Err(_) => panic!("solver invocation failed"),
    }
}

/// Boundary values {0,1,2,MAX-1,MAX,MIN,MIN+1,-1,MAX/2} as (a,b) pairs.
fn boundary_values(w: u32) -> Vec<(u128, u128)> {
    let m = (1u128 << w) - 1;
    let min = 1u128 << (w - 1);
    let max_s = min - 1;
    let all_ones = m;
    let vals = [0u128, 1, 2, max_s - 1, max_s, min, min + 1, all_ones, m / 2];
    let mut pairs = Vec::new();
    for &a in &vals {
        for &b in &vals {
            pairs.push((a, b));
        }
    }
    pairs
}

fn xorshift(seed: &mut u64) -> u128 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    x as u128
}

#[test]
fn three_way_agreement_boundary_smt() {
    if !is_available("z3") || !is_available("cvc5") {
        eprintln!("skipping: solvers not available");
        return;
    }
    let z3 = SolverConfig::z3(Duration::from_secs(30));
    let cvc5 = SolverConfig::cvc5(Duration::from_secs(30));

    for w in [16u32, 32u32, 64u32] {
        for row in rows() {
            for &(a, b) in &boundary_values(w) {
                let expected = ref_defined(row.op, a, b, w);
                let pred = (row.pred)(Term::bv_lit(a, w), Term::bv_lit(b, w), w);
                let z3_says = smt_defined(&pred, &z3);
                let cvc5_says = smt_defined(&pred, &cvc5);
                assert_eq!(z3_says, expected, "{}({},{})@{} z3", row.op, a, b, w);
                assert_eq!(cvc5_says, expected, "{}({},{})@{} cvc5", row.op, a, b, w);
            }
        }
        let min = 1u128 << (w - 1);
        for &a in &[0u128, 1, 2, min - 1, min, min + 1] {
            let expected = sv(a, w) != min_s(w);
            let pred = c_neg(Term::bv_lit(a, w), w);
            assert_eq!(smt_defined(&pred, &z3), expected, "neg({})@{} z3", a, w);
            assert_eq!(smt_defined(&pred, &cvc5), expected, "neg({})@{} cvc5", a, w);
        }
    }
}

#[test]
fn evaluator_reference_random() {
    // Full seeded random (1000 * scale) against evaluator + reference (no SMT,
    // so it stays fast).
    let scale: u64 = std::env::var("PROBARE_TEST_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    for w in [16u32, 32u32, 64u32] {
        let mut seed = 0x5EED_1234_ABCD_0001u64;
        for _ in 0..(1000 * scale) {
            let a = xorshift(&mut seed) & ((1u128 << w) - 1);
            let b = xorshift(&mut seed) & ((1u128 << w) - 1);
            for row in rows() {
                let expected = ref_defined(row.op, a, b, w);
                let ev = (row.eval)(a, b, w).is_ok();
                assert_eq!(ev, expected, "{}({},{})@{} evaluator", row.op, a, b, w);
            }
        }
    }
}
