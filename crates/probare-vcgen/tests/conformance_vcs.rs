//! Conformance cases VC verification and safety predicates tests (spec section 4.3).

use std::collections::HashMap;

use probare_ir::{eval_formula, ModelValue};
use probare_sema::{check_source, FnDecl, Program};
use probare_vcgen::{generate_vc, Obligation};

fn parse_and_check(src: &str) -> Program {
    let res = check_source(src);
    assert!(res.is_ok());
    res.unwrap_or_default()
}

fn gen_vc(func: &FnDecl, prog: &Program) -> Vec<Obligation> {
    let res = generate_vc(func, &prog.functions);
    assert!(res.is_ok());
    res.unwrap_or_default()
}

#[test]
fn test_conformance_001_add_guarded_proves() {
    let src = r#"
        fn add_guarded(a: u8, b: u8) -> u8
            requires a <= 100;
            requires b <= 100;
            ensures result == a + b;
        {
            return a + b;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(!vcs.is_empty());

    // Evaluate all obligations across representative valid inputs
    for a in [0u128, 50, 100] {
        for b in [0u128, 50, 100] {
            let mut env = HashMap::new();
            env.insert("a".into(), ModelValue::BitVec(a, 8));
            env.insert("b".into(), ModelValue::BitVec(b, 8));

            for ob in &vcs {
                // If all hypotheses hold, goal must hold
                let mut hyps_hold = true;
                for h in &ob.hypotheses {
                    match eval_formula(h, &env) {
                        Ok(true) => {}
                        _ => {
                            hyps_hold = false;
                            break;
                        }
                    }
                }
                if hyps_hold {
                    let goal_res = eval_formula(&ob.goal, &env);
                    assert_eq!(
                        goal_res,
                        Ok(true),
                        "Obligation {} ({}) failed on valid input a={}, b={}",
                        ob.id,
                        ob.label,
                        a,
                        b
                    );
                }
            }
        }
    }
}

#[test]
fn test_conformance_002_add_unguarded_yields_overflow_counterexample() {
    let src = r#"
        fn add_unguarded(a: u8, b: u8) -> u8 {
            return a + b;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(!vcs.is_empty());

    // Counterexample model: a = 200, b = 100 (overflows u8)
    let mut env = HashMap::new();
    env.insert("a".into(), ModelValue::BitVec(200, 8));
    env.insert("b".into(), ModelValue::BitVec(100, 8));

    // Must have at least one failing obligation on this counterexample
    let mut found_failure = false;
    for ob in &vcs {
        let mut hyps_hold = true;
        for h in &ob.hypotheses {
            if eval_formula(h, &env) != Ok(true) {
                hyps_hold = false;
                break;
            }
        }
        if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
            found_failure = true;
            break;
        }
    }

    assert!(
        found_failure,
        "add_unguarded must yield a failing obligation on overflow counterexample a=200, b=100"
    );
}

#[test]
fn test_conformance_003_abs_yields_overflow_counterexample_on_i8_min() {
    let src = r#"
        fn abs(x: i8) -> i8
            ensures result >= 0;
        {
            if x < 0 {
                return -x;
            } else {
                return x;
            }
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(!vcs.is_empty());

    // Counterexample model: x = -128 (0x80 as two's complement 8-bit)
    let mut env = HashMap::new();
    env.insert("x".into(), ModelValue::BitVec(128, 8));

    let mut found_failure = false;
    for ob in &vcs {
        let mut hyps_hold = true;
        for h in &ob.hypotheses {
            if eval_formula(h, &env) != Ok(true) {
                hyps_hold = false;
                break;
            }
        }
        if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
            found_failure = true;
            break;
        }
    }

    assert!(
        found_failure,
        "abs must yield a failing obligation on i8::MIN (-128) counterexample"
    );
}
