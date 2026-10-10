//! Hand-worked weakest-precondition unit tests per construct from spec section 4.3.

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
