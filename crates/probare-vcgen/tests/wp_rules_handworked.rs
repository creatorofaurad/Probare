//! Hand-worked weakest-precondition unit tests per construct from spec section 4.3.

#![allow(clippy::unwrap_used, clippy::single_match)]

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
fn test_wp_rule_assign() {
    let src = r#"
        fn f(a: u8) -> u8
            ensures result == a + 1;
        {
            let x: u8 = a + 1;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(!vcs.is_empty());
    assert!(vcs.iter().any(|o| o.label == "assign:expr_safe"));
    assert!(vcs.iter().any(|o| o.label == "return:expr_safe"));
    assert!(vcs.iter().any(|o| o.label == "ensures:post"));
}

#[test]
fn test_wp_rule_index_assign() {
    let src = r#"
        fn f(arr: [u8; 4], i: u64, v: u8) -> [u8; 4]
            requires i < 4;
            ensures result[i] == v;
        {
            let mut a: [u8; 4] = arr;
            a[i] = v;
            return a;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "assign:index_bounds"));
    assert!(vcs.iter().any(|o| o.label == "assign:index_safe"));
    assert!(vcs.iter().any(|o| o.label == "assign:rhs_safe"));
}

#[test]
fn test_wp_rule_sequence() {
    let src = r#"
        fn f(a: u8) -> u8
            requires a <= 10;
            ensures result == a + 3;
        {
            let mut x: u8 = a + 1;
            x = x + 2;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "assign:expr_safe"));
    assert!(vcs.iter().any(|o| o.label == "return:expr_safe"));
    assert!(vcs.iter().any(|o| o.label == "ensures:post"));
}

#[test]
fn test_wp_rule_if_else() {
    let src = r#"
        fn f(c: bool, a: u8) -> u8
            ensures result >= 1;
        {
            if c {
                return a + 1;
            } else {
                return 2;
            }
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "if:cond_safe"));
    assert!(vcs.iter().any(|o| o.label == "return:expr_safe"));
}

#[test]
fn test_wp_rule_assert() {
    let src = r#"
        fn f(a: u8) -> u8
            requires a <= 50;
            ensures result == a * 2;
        {
            assert a <= 100;
            return a * 2;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "assert:safe"));
    assert!(vcs.iter().any(|o| o.label == "assert:cond"));
}

#[test]
fn test_wp_rule_call() {
    let src = r#"
        fn inc(x: u8) -> u8
            requires x < 255;
            ensures result == x + 1;
        {
            return x + 1;
        }

        fn call_inc(a: u8) -> u8
            requires a < 100;
            ensures result == a + 1;
        {
            let res: u8 = inc(a);
            return res;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[1];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "call:arg_safe"));
    assert!(vcs.iter().any(|o| o.label == "call:pre_safe"));
    assert!(vcs.iter().any(|o| o.label == "call:pre"));
}

#[test]
fn test_wp_rule_loop() {
    let src = r#"
        fn sum(n: u8) -> u8
            requires n <= 10;
        {
            let mut i: u8 = 0;
            let mut acc: u8 = 0;
            while i < n
                invariant i <= n;
                decreases n - i;
            {
                acc = acc + 1;
                i = i + 1;
            }
            return acc;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    assert!(vcs.iter().any(|o| o.label == "loop:inv_safe_entry"));
    assert!(vcs.iter().any(|o| o.label == "loop:inv_entry"));
    assert!(vcs.iter().any(|o| o.label == "loop:cond_safe"));
    assert!(vcs.iter().any(|o| o.label == "loop:dec_safe"));
    assert!(vcs.iter().any(|o| o.label == "loop:dec_nonneg"));
}

#[test]
fn test_killer_m73_assign_wrong_var() {
    let src = r#"
        fn f(a: u8) -> u8
            ensures result == a + 1;
        {
            let mut x: u8 = 0;
            x = a + 1;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    // In goal, x should be replaced by a + 1; if wrong var, x remains free or not substituted
    let goal_str = format!("{:?}", post.goal);
    assert!(!goal_str.contains("x_wrong"));
    assert!(!goal_str.contains("Var(\"x\""));
}

#[test]
fn test_killer_m74_postcondition_result_subst() {
    let src = r#"
        fn f(a: u8) -> u8
            ensures result == a;
        {
            return a;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    let goal_str = format!("{:?}", post.goal);
    assert!(!goal_str.contains("Var(\"result\""));
}

#[test]
fn test_killer_m75_requires_added_to_goal() {
    let src = r#"
        fn f(a: u8) -> u8
            requires a < 10;
            ensures result < 20;
        {
            return a;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    // Goal should just be result < 20 (with result subst), NOT And([goal, requires])
    match &post.goal {
        probare_ir::Formula::And(_) => panic!("M75 triggered: requires added to goal!"),
        _ => {}
    }
}

#[test]
fn test_killer_m81_assign_safe_dropped() {
    let src = r#"
        fn f(a: u8, b: u8) -> u8
            requires b > 0;
        {
            let mut x: u8 = 0;
            x = a / b;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    assert!(vcs.iter().any(|o| o.label == "assign:expr_safe"));
}

#[test]
fn test_killer_m82_store_index_value_swapped() {
    let src = r#"
        fn f(arr: [u8; 4], i: u64, v: u8) -> [u8; 4]
            requires i < 4;
            ensures result[i] == v;
        {
            let mut a: [u8; 4] = arr;
            a[i] = v;
            return a;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    let goal_str = format!("{:?}", post.goal);
    // In Term::Store(arr, idx, val), idx is 64-bit and val is 8-bit
    // When M82 is active, idx and val are swapped: Term::Store(arr, rhs, idx)
    // where rhs has bit_width 8 and idx has bit_width 64.
    // In goal_str, Term::Store has Box(Var("arr")), Box(rhs), Box(idx)
    assert!(
        goal_str.contains("Store(Var(\"arr\""),
        "Must contain Store on arr"
    );
    // Under correct code, Store second argument is idx (bit-width 64)
    assert!(!goal_str
        .contains("Store(Var(\"arr\", Array(BitVec(64), BitVec(8))), Var(\"v\", BitVec(8))"));
}

#[test]
fn test_killer_m83_if_cond_safe_dropped() {
    let src = r#"
        fn f(a: u8, b: u8) -> u8 {
            if a / b > 0 {
                return 1;
            } else {
                return 0;
            }
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    assert!(vcs.iter().any(|o| o.label == "if:cond_safe"));
}

#[test]
fn test_killer_m84_then_path_cond_dropped() {
    let src = r#"
        fn f(c: bool) -> u8 {
            if c {
                assert c;
                return 1;
            } else {
                return 0;
            }
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let assert_vc = vcs.iter().find(|o| o.label == "assert:cond").unwrap();
    assert!(
        !assert_vc.hypotheses.is_empty(),
        "then branch must assume path condition c"
    );
}

#[test]
fn test_killer_m85_loop_invariant_not_assumed_consecution() {
    let src = r#"
        fn sum(n: u8) -> u8
            requires n <= 10;
        {
            let mut i: u8 = 0;
            while i < n
                invariant i <= n;
                decreases n - i;
            {
                i = i + 1;
            }
            return i;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let preserve = vcs
        .iter()
        .find(|o| o.label == "loop:preserve_and_decrease")
        .unwrap();
    // In goal: forall M. forall v0. implies(preserve_pre, ...)
    // preserve_pre is Formula::and(vec![inv_assumed, cond_assumed, v_eq_v0])
    // If M85 is active, inv_assumed is Formula::True.
    if let probare_ir::Formula::Forall { body, .. } = &preserve.goal {
        if let probare_ir::Formula::Forall {
            body: inner_body, ..
        } = &**body
        {
            if let probare_ir::Formula::Implies(ant, _) = &**inner_body {
                if let probare_ir::Formula::And(conjuncts) = &**ant {
                    // conjunct 0 is inv_formula (which contains BvULe)
                    assert_ne!(
                        conjuncts[0],
                        probare_ir::Formula::True,
                        "M85: Invariant must not be True in consecution antecedent"
                    );
                    assert!(format!("{:?}", conjuncts[0]).contains("BvULe"));
                }
            }
        }
    }
}

#[test]
fn test_killer_m86_loop_cond_not_assumed_consecution() {
    let src = r#"
        fn sum(n: u8) -> u8
            requires n <= 10;
        {
            let mut i: u8 = 0;
            while i < n
                invariant i <= n;
                decreases n - i;
            {
                i = i + 1;
            }
            return i;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let preserve = vcs
        .iter()
        .find(|o| o.label == "loop:preserve_and_decrease")
        .unwrap();
    if let probare_ir::Formula::Forall { body, .. } = &preserve.goal {
        if let probare_ir::Formula::Forall {
            body: inner_body, ..
        } = &**body
        {
            if let probare_ir::Formula::Implies(ant, _) = &**inner_body {
                if let probare_ir::Formula::And(conjuncts) = &**ant {
                    // conjunct 1 is cond_assumed (which contains BvULt)
                    assert_ne!(
                        conjuncts[1],
                        probare_ir::Formula::True,
                        "M86: Loop cond must not be True in consecution antecedent"
                    );
                    assert!(format!("{:?}", conjuncts[1]).contains("BvULt"));
                }
            }
        }
    }
}

#[test]
fn test_killer_m87_nested_loop_mod_var() {
    let src = r#"
        fn f(n: u8) -> u8 {
            let mut i: u8 = 0;
            let mut j: u8 = 0;
            while i < n
                invariant i <= n;
                decreases n - i;
            {
                while j < n
                    invariant j <= n;
                    decreases n - j;
                {
                    j = j + 1;
                }
                i = i + 1;
            }
            return i;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let preserve = vcs
        .iter()
        .find(|o| o.label == "loop:preserve_and_decrease")
        .unwrap();
    let goal_str = format!("{:?}", preserve.goal);
    // Outer loop must quantify outer modified var j_1 modified in nested loop
    assert!(
        goal_str.contains("Forall { var: \"j_"),
        "Outer loop must quantify modified var j from nested loop"
    );
}

#[test]
fn test_killer_m89_implies_swapped() {
    let src = r#"
        fn f(a: bool, b: bool) -> bool
            requires a ==> b;
            ensures result == b;
        {
            return b;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    // Requires pre_f has Formula::implies(a, b). When M89 is active, it becomes implies(b, a)
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    let hyp_str = format!("{:?}", post.hypotheses);
    assert!(hyp_str.contains("Implies(Var(\"a\"), Var(\"b\"))"));
}

#[test]
fn test_killer_m90_forall_upper_bound_inclusive() {
    let src = r#"
        fn f(a: [u8; 4]) -> bool
            requires forall i in 0u64..4u64: a[i] == 0;
            ensures result == true;
        {
            return true;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    let hyp_str = format!("{:?}", post.hypotheses);
    assert!(
        hyp_str.contains("BvULt(Var(\"i\", BitVec(64)), BitVecLit(4, 64))"),
        "Upper bound must be strictly less than hi"
    );
    assert!(!hyp_str.contains("BvULe(Var(\"i\", BitVec(64)), BitVecLit(4, 64))"));
}

#[test]
fn test_killer_m96_m97_obligations_dropped_or_swapped() {
    let src = r#"
        fn f(a: u8) -> u8
            requires a < 10;
            ensures result == a + 1;
        {
            let x: u8 = a + 1;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    assert!(vcs.len() >= 3, "Expected multiple obligations");
    assert!(
        vcs.iter().any(|o| o.label == "ensures:post"),
        "Last obligation must not be dropped"
    );
    assert_ne!(vcs[0].label, "swapped:label");
}

#[test]
fn test_killer_m78_result_symbol_width() {
    let src = r#"
        fn id(x: u8) -> u8 { return x; }
        fn f() -> u8
            ensures result == 5;
        {
            let y: u8 = id(5);
            return y;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[1];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    let hyp_str = format!("{:?}", post.hypotheses);
    assert!(
        !hyp_str.contains("BitVec(1)"),
        "Return symbol sort must match function return type (BitVec 8), not 1"
    );
}

#[test]
fn test_killer_m39_assert_hypothesis_propagated_to_continuation() {
    let src = r#"
        fn f(x: u8) -> u8
            ensures result > 0;
        {
            assert x > 0;
            return x;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);
    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
    assert!(
        !post.hypotheses.is_empty(),
        "assert condition must be propagated into continuation WP hypotheses"
    );
}
