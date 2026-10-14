//! Call substitution truth tests and differential property test (T2b Part 1).

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_cli::{verify_source, PipelineConfig};
use probare_core::IntTy;
use probare_interp::{exec_fn, Env, Value};
use probare_ir::{Formula, Term};
use probare_sema::Program;
use probare_syntax::parse;
use probare_vcgen::generate_vc;

fn parse_and_check(src: &str) -> Program {
    let p = parse(src).expect("syntax parse error");
    probare_sema::check_program(&p).expect("sema type error")
}

#[test]
fn test_truth_case_1_g_b_a_swapped() {
    let src = r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn caller(b: u8, a: u8) -> u8 {
    let r: u8 = g(b, a);
    return r;
}
"#;
    let prog = parse_and_check(src);
    let vcs = generate_vc(&prog.functions[1], &prog.functions).expect("vcgen error");
    let pre_ob = vcs
        .iter()
        .find(|o| o.label == "call:pre")
        .expect("missing call:pre");

    // In caller terms, formal 'a' was passed actual 'b', and formal 'b' was passed actual 'a'.
    // Callee requires a >= b.
    // In caller terms, instantiated precondition MUST be b >= a (NOT a >= a or a >= b).
    assert_eq!(
        pre_ob.goal,
        Formula::BvUGe(
            Box::new(Term::Var("b".into(), probare_ir::Sort::BitVec(8))),
            Box::new(Term::Var("a".into(), probare_ir::Sort::BitVec(8))),
        ),
        "Expected call:pre goal to be b >= a, got {:?}",
        pre_ob.goal
    );
}

#[test]
fn test_truth_case_2_g_a_b_normal() {
    let src = r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn caller(a: u8, b: u8) -> u8 {
    let r: u8 = g(a, b);
    return r;
}
"#;
    let prog = parse_and_check(src);
    let vcs = generate_vc(&prog.functions[1], &prog.functions).expect("vcgen error");
    let pre_ob = vcs
        .iter()
        .find(|o| o.label == "call:pre")
        .expect("missing call:pre");

    assert_eq!(
        pre_ob.goal,
        Formula::BvUGe(
            Box::new(Term::Var("a".into(), probare_ir::Sort::BitVec(8))),
            Box::new(Term::Var("b".into(), probare_ir::Sort::BitVec(8))),
        ),
        "Expected call:pre goal to be a >= b, got {:?}",
        pre_ob.goal
    );
}

#[test]
fn test_truth_case_3_g_a_a_duplicate() {
    let src = r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn caller(a: u8, b: u8) -> u8 {
    let r: u8 = g(a, a);
    return r;
}
"#;
    let prog = parse_and_check(src);
    let vcs = generate_vc(&prog.functions[1], &prog.functions).expect("vcgen error");
    let pre_ob = vcs
        .iter()
        .find(|o| o.label == "call:pre")
        .expect("missing call:pre");

    assert_eq!(
        pre_ob.goal,
        Formula::BvUGe(
            Box::new(Term::Var("a".into(), probare_ir::Sort::BitVec(8))),
            Box::new(Term::Var("a".into(), probare_ir::Sort::BitVec(8))),
        ),
        "Expected call:pre goal to be a >= a, got {:?}",
        pre_ob.goal
    );
}

#[test]
fn test_truth_case_4_g_a_plus_1_b() {
    let src = r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn caller(a: u8, b: u8) -> u8 {
    let r: u8 = g(a + 1, b);
    return r;
}
"#;
    let prog = parse_and_check(src);
    let vcs = generate_vc(&prog.functions[1], &prog.functions).expect("vcgen error");
    let pre_ob = vcs
        .iter()
        .find(|o| o.label == "call:pre")
        .expect("missing call:pre");

    assert_eq!(
        pre_ob.goal,
        Formula::BvUGe(
            Box::new(Term::BVAdd(
                Box::new(Term::Var("a".into(), probare_ir::Sort::BitVec(8))),
                Box::new(Term::bv_lit(1, 8)),
            )),
            Box::new(Term::Var("b".into(), probare_ir::Sort::BitVec(8))),
        ),
        "Expected call:pre goal to be (a + 1) >= b, got {:?}",
        pre_ob.goal
    );
}

#[test]
fn test_call_unique_fresh_return_symbols_sequential_calls() {
    let src = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn f_good(a: u8) -> u8
requires a < 100;
ensures result == a + 2;
{
    let x: u8 = inc(a);
    let y: u8 = inc(x);
    return y;
}

fn f_bad(a: u8) -> u8
requires a < 100;
ensures result == a + 1;
{
    let x: u8 = inc(a);
    let y: u8 = inc(x);
    return y;
}
"#;
    let config = PipelineConfig::default();
    let report = verify_source(src, &config).expect("pipeline error");

    let f_good_res = report
        .functions
        .iter()
        .find(|f| f.name == "f_good")
        .unwrap();
    let f_bad_res = report.functions.iter().find(|f| f.name == "f_bad").unwrap();

    assert!(
        f_good_res.outcome.is_proved(),
        "f_good must be Proved, got {:?}",
        f_good_res.outcome
    );
    assert!(
        matches!(
            f_bad_res.outcome,
            probare_verdict::Outcome::RefutedConfirmed { .. } | probare_verdict::Outcome::Refuted
        ),
        "f_bad must be Refuted, got {:?}",
        f_bad_res.outcome
    );
}

#[test]
fn test_differential_call_permutations_against_interpreter_brute_force() {
    let call_args_variants = [
        ("x", "y"),
        ("y", "x"),
        ("x", "x"),
        ("x + 1", "y"),
        ("y", "x + 1"),
        ("x", "255 - x"),
    ];

    let requires_variants = [
        ("", "true"),
        ("requires x >= y;", "x >= y"),
        ("requires x < 100 && y < 100;", "x < 100 && y < 100"),
    ];

    let ensures_variants = [
        ("ensures result == x - y;", "result == x - y"),
        ("ensures result == y - x;", "result == y - x"),
        ("ensures result == 0;", "result == 0"),
    ];

    let config = PipelineConfig::default();
    let mut num_tested = 0;
    let mut num_correct = 0;
    let mut num_proved = 0;

    for (arg1, arg2) in call_args_variants {
        for (req_decl, req_desc) in requires_variants {
            for (ens_decl, ens_desc) in ensures_variants {
                num_tested += 1;
                let src = format!(
                    r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{{
    return a - b;
}}

fn test_fn(x: u8, y: u8) -> u8
{req_decl}
{ens_decl}
{{
    let r: u8 = g({arg1}, {arg2});
    return r;
}}
"#
                );

                let prog = match parse(&src) {
                    Ok(p) => match probare_sema::check_program(&p) {
                        Ok(tp) => tp,
                        Err(_) => continue,
                    },
                    Err(_) => continue,
                };

                let _callee_fn = &prog.functions[0];
                let test_fn = &prog.functions[1];

                // Brute-force ground truth over all 65,536 (x, y) pairs
                let mut is_ground_truth_correct = true;
                for x_val in 0u8..=255 {
                    for y_val in 0u8..=255 {
                        let mut env = Env::new();
                        let vx = Value::new_int(IntTy::U8, x_val as i128).unwrap();
                        let vy = Value::new_int(IntTy::U8, y_val as i128).unwrap();
                        env.insert_var(test_fn.params[0].var, vx.clone());
                        env.insert_var(test_fn.params[1].var, vy.clone());
                        env.insert("x".into(), vx);
                        env.insert("y".into(), vy);

                        // Check caller precondition
                        let meets_req = match req_desc {
                            "true" => true,
                            "x >= y" => x_val >= y_val,
                            "x < 100 && y < 100" => x_val < 100 && y_val < 100,
                            _ => unreachable!(),
                        };

                        if !meets_req {
                            continue;
                        }

                        // Execute test_fn in interpreter
                        let interp_res = exec_fn(test_fn, env, &prog.functions);
                        match interp_res {
                            Ok(Some(ret_val)) => {
                                let (_, r_num) = ret_val.as_int().unwrap();
                                let expected_ens = match ens_desc {
                                    "result == x - y" => {
                                        (x_val >= y_val) && (r_num == (x_val - y_val) as i128)
                                    }
                                    "result == y - x" => {
                                        (y_val >= x_val) && (r_num == (y_val - x_val) as i128)
                                    }
                                    "result == 0" => r_num == 0,
                                    _ => unreachable!(),
                                };
                                if !expected_ens {
                                    is_ground_truth_correct = false;
                                    break;
                                }
                            }
                            _ => {
                                // Runtime error or precondition failure
                                is_ground_truth_correct = false;
                                break;
                            }
                        }
                    }
                    if !is_ground_truth_correct {
                        break;
                    }
                }

                if is_ground_truth_correct {
                    num_correct += 1;
                }

                let report = verify_source(&src, &config).expect("pipeline error");
                let test_fn_outcome = report
                    .functions
                    .iter()
                    .find(|f| f.name == "test_fn")
                    .unwrap()
                    .outcome
                    .clone();

                let agreement = if test_fn_outcome.is_proved() {
                    is_ground_truth_correct
                } else if matches!(
                    test_fn_outcome,
                    probare_verdict::Outcome::RefutedConfirmed { .. }
                        | probare_verdict::Outcome::Refuted
                ) {
                    !is_ground_truth_correct
                } else {
                    false
                };

                let verdict_str = test_fn_outcome.code();
                let gt_str = if is_ground_truth_correct {
                    "correct"
                } else {
                    "incorrect"
                };
                let agree_str = if agreement { "AGREE" } else { "DISAGREE" };

                println!(
                    "PROG {:02} | args: ({:<5}, {:<9}) | req: {:<20} | ens: {:<18} | GT: {:<9} | Tool: {:<18} | {}",
                    num_tested, arg1, arg2, req_desc, ens_desc, gt_str, verdict_str, agree_str
                );

                if test_fn_outcome.is_proved() {
                    num_proved += 1;
                    assert!(
                        is_ground_truth_correct,
                        "SOUNDNESS VIOLATION: Pipeline PROVED program ({arg1}, {arg2}), req: '{req_desc}', ens: '{ens_desc}', but brute force found violation!"
                    );
                }

                if matches!(
                    test_fn_outcome,
                    probare_verdict::Outcome::RefutedConfirmed { .. }
                        | probare_verdict::Outcome::Refuted
                ) {
                    assert!(
                        !is_ground_truth_correct,
                        "REFUTED VIOLATION: Pipeline REFUTED program ({arg1}, {arg2}), req: '{req_desc}', ens: '{ens_desc}', but brute force proved it correct!"
                    );
                }
            }
        }
    }

    println!(
        "\nDifferential testing summary: {num_tested} programs tested. Ground truth correct: {num_correct}, Tool proved: {num_proved}"
    );

    // Assert that the test is non-vacuous: at least some programs must be proved and some refuted
    assert!(
        num_proved > 0,
        "Non-vacuous test: at least one program must be PROVED"
    );
    assert!(
        num_proved < num_tested,
        "Non-vacuous test: at least one program must NOT be proved (must refute/fail)"
    );
}

#[test]
fn test_differential_colliding_param_names_against_interpreter_brute_force() {
    // Second differential family:
    // Caller parameters are named (a, b) — EXACTLY matching callee formals (a, b).
    // This directly exposes any sequential substitution / variable capture defects.
    let call_args_variants = [
        ("a", "b"),
        ("b", "a"),
        ("a", "a"),
        ("a + 1", "b"),
        ("b", "a + 1"),
        ("a", "255 - a"),
    ];

    let requires_variants = [
        ("", "true"),
        ("requires a >= b;", "a >= b"),
        ("requires b >= a;", "b >= a"),
        ("requires a == b;", "a == b"),
        ("requires a < 100 && b < 100;", "a < 100 && b < 100"),
    ];

    let ensures_variants = [
        ("ensures result == a - b;", "result == a - b"),
        ("ensures result == b - a;", "result == b - a"),
        ("ensures result == 0;", "result == 0"),
    ];

    let config = PipelineConfig::default();
    let mut num_tested = 0;
    let mut num_correct = 0;
    let mut num_proved = 0;

    for (arg1, arg2) in call_args_variants {
        for (req_decl, req_desc) in requires_variants {
            for (ens_decl, ens_desc) in ensures_variants {
                num_tested += 1;
                let src = format!(
                    r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{{
    return a - b;
}}

fn test_fn(a: u8, b: u8) -> u8
{req_decl}
{ens_decl}
{{
    let r: u8 = g({arg1}, {arg2});
    return r;
}}
"#
                );

                let prog = match parse(&src) {
                    Ok(p) => match probare_sema::check_program(&p) {
                        Ok(tp) => tp,
                        Err(_) => continue,
                    },
                    Err(_) => continue,
                };

                let test_fn = &prog.functions[1];

                // Brute-force ground truth over all 65,536 (a, b) pairs
                let mut is_ground_truth_correct = true;
                for a_val in 0u8..=255 {
                    for b_val in 0u8..=255 {
                        let mut env = Env::new();
                        let va = Value::new_int(IntTy::U8, a_val as i128).unwrap();
                        let vb = Value::new_int(IntTy::U8, b_val as i128).unwrap();
                        env.insert_var(test_fn.params[0].var, va.clone());
                        env.insert_var(test_fn.params[1].var, vb.clone());
                        env.insert("a".into(), va);
                        env.insert("b".into(), vb);

                        // Check caller precondition
                        let meets_req = match req_desc {
                            "true" => true,
                            "a >= b" => a_val >= b_val,
                            "b >= a" => b_val >= a_val,
                            "a == b" => a_val == b_val,
                            "a < 100 && b < 100" => a_val < 100 && b_val < 100,
                            _ => unreachable!(),
                        };

                        if !meets_req {
                            continue;
                        }

                        // Execute test_fn in interpreter
                        let interp_res = exec_fn(test_fn, env, &prog.functions);
                        match interp_res {
                            Ok(Some(ret_val)) => {
                                let (_, r_num) = ret_val.as_int().unwrap();
                                let expected_ens = match ens_desc {
                                    "result == a - b" => {
                                        (a_val >= b_val) && (r_num == (a_val - b_val) as i128)
                                    }
                                    "result == b - a" => {
                                        (b_val >= a_val) && (r_num == (b_val - a_val) as i128)
                                    }
                                    "result == 0" => r_num == 0,
                                    _ => unreachable!(),
                                };
                                if !expected_ens {
                                    is_ground_truth_correct = false;
                                    break;
                                }
                            }
                            _ => {
                                is_ground_truth_correct = false;
                                break;
                            }
                        }
                    }
                    if !is_ground_truth_correct {
                        break;
                    }
                }

                if is_ground_truth_correct {
                    num_correct += 1;
                }

                let report = verify_source(&src, &config).expect("pipeline error");
                let test_fn_outcome = report
                    .functions
                    .iter()
                    .find(|f| f.name == "test_fn")
                    .unwrap()
                    .outcome
                    .clone();

                let agreement = if test_fn_outcome.is_proved() {
                    is_ground_truth_correct
                } else if matches!(
                    test_fn_outcome,
                    probare_verdict::Outcome::RefutedConfirmed { .. }
                        | probare_verdict::Outcome::Refuted
                ) {
                    !is_ground_truth_correct
                } else {
                    false
                };

                let verdict_str = test_fn_outcome.code();
                let gt_str = if is_ground_truth_correct {
                    "correct"
                } else {
                    "incorrect"
                };
                let agree_str = if agreement { "AGREE" } else { "DISAGREE" };

                println!(
                    "COLLIDE PROG {:02} | args: ({:<5}, {:<9}) | req: {:<20} | ens: {:<18} | GT: {:<9} | Tool: {:<18} | {}",
                    num_tested, arg1, arg2, req_desc, ens_desc, gt_str, verdict_str, agree_str
                );

                if test_fn_outcome.is_proved() {
                    num_proved += 1;
                    assert!(
                        is_ground_truth_correct,
                        "SOUNDNESS VIOLATION: Pipeline PROVED colliding program ({arg1}, {arg2}), req: '{req_desc}', ens: '{ens_desc}', but brute force found violation!"
                    );
                }

                if matches!(
                    test_fn_outcome,
                    probare_verdict::Outcome::RefutedConfirmed { .. }
                        | probare_verdict::Outcome::Refuted
                ) {
                    assert!(
                        !is_ground_truth_correct,
                        "REFUTED VIOLATION: Pipeline REFUTED colliding program ({arg1}, {arg2}), req: '{req_desc}', ens: '{ens_desc}', but brute force proved it correct!"
                    );
                }
            }
        }
    }

    println!(
        "\nColliding differential summary: {num_tested} programs tested. Ground truth correct: {num_correct}, Tool proved: {num_proved}"
    );

    // Required assertions: at least 8 programs are correct and proved
    assert!(
        num_proved >= 8,
        "Expected at least 8 programs to be proved and correct, got {}",
        num_proved
    );
    assert_eq!(
        num_proved, num_correct,
        "Every ground-truth correct program must be proved"
    );
}

// =========================================================================
// Call interaction with Control Flow (Loops & Branches)
// =========================================================================

#[test]
fn test_call_inside_while_loop_body() {
    // Callee: inc(x) returns x + 1.
    // Loop: while i < n, i = inc(i), with invariant i <= n.
    // Hand derivation:
    // 1. Loop initiation: i = 0 <= n (from requires n <= 100). Holds.
    // 2. Loop consecution: given i <= n and i < n, callee requires i < 255 (holds since i < n <= 100).
    //    Callee ensures ret == i + 1. Modified var i becomes ret, invariant ret <= n holds since i < n => i + 1 <= n.
    // 3. Postcondition: at exit, i >= n and i <= n => i == n. Holds.
    // Expected: PROVED.
    let src_good = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn call_in_loop(n: u8) -> u8
requires n <= 100;
ensures result == n;
{
    let mut i: u8 = 0;
    while i < n
        invariant i <= n;
        decreases n - i;
    {
        i = inc(i);
    }
    return i;
}
"#;
    let config = PipelineConfig::default();
    let report_good = verify_source(src_good, &config).expect("pipeline error");
    let res_good = report_good
        .functions
        .iter()
        .find(|f| f.name == "call_in_loop")
        .unwrap();
    assert!(
        res_good.outcome.is_proved(),
        "call_in_loop good must be PROVED, got {:?}",
        res_good.outcome
    );

    // Bad variant: callee precondition violated inside loop when i exceeds callee precondition.
    // Callee requires x < 50. Loop runs while i < 100 with invariant i <= 100.
    // Hand derivation:
    // Loop consecution checks call:pre for inc(i), which is i < 50.
    // But the loop invariant only guarantees i <= 100, and condition is i < 100.
    // For i in 50..100, i < 50 is false.
    // The solver finds counterexample i = 50, which violates requires x < 50.
    // Interpreter replays with n = 100, loop hits i = 50, callee precondition trap occurs.
    // Expected: REFUTED (call:pre).
    let src_bad = r#"
fn inc(x: u8) -> u8
requires x < 50;
ensures result == x + 1;
{
    return x + 1;
}

fn call_in_loop_bad(n: u8) -> u8
requires n == 100;
ensures result == n;
{
    let mut i: u8 = 0;
    while i < n
        invariant i <= n;
        decreases 100 - i;
    {
        i = inc(i);
    }
    return i;
}
"#;
    let report_bad = verify_source(src_bad, &config).expect("pipeline error");
    let res_bad = report_bad
        .functions
        .iter()
        .find(|f| f.name == "call_in_loop_bad")
        .unwrap();
    assert!(
        matches!(
            res_bad.outcome,
            probare_verdict::Outcome::RefutedConfirmed { .. } | probare_verdict::Outcome::Refuted
        ),
        "call_in_loop bad must be REFUTED, got {:?}",
        res_bad.outcome
    );
}

#[test]
fn test_call_inside_if_branch() {
    // Callee: inc(x) returns x + 1.
    // Caller: if c { r = inc(x); } else { r = x; }
    // Hand derivation:
    // Then branch: c is true, requires x < 100 ensures x < 255, inc(x) ensures ret == x + 1.
    // Else branch: c is false, r = x.
    // Postcondition: c ==> result == x + 1 && !c ==> result == x.
    // Expected: PROVED.
    let src_good = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn branch_call(c: bool, x: u8) -> u8
requires x < 100;
ensures c ==> result == x + 1;
ensures !c ==> result == x;
{
    let mut r: u8 = 0;
    if c {
        r = inc(x);
    } else {
        r = x;
    }
    return r;
}
"#;
    let config = PipelineConfig::default();
    let report_good = verify_source(src_good, &config).expect("pipeline error");
    let res_good = report_good
        .functions
        .iter()
        .find(|f| f.name == "branch_call")
        .unwrap();
    assert!(
        res_good.outcome.is_proved(),
        "branch_call good must be PROVED, got {:?}",
        res_good.outcome
    );

    // Bad variant: caller asserts result == x + 1 unconditionally (fails in else branch)
    // Hand derivation: when c is false, r == x != x + 1.
    // Expected: REFUTED.
    let src_bad = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn branch_call_bad(c: bool, x: u8) -> u8
requires x < 100;
ensures result == x + 1;
{
    let mut r: u8 = 0;
    if c {
        r = inc(x);
    } else {
        r = x;
    }
    return r;
}
"#;
    let report_bad = verify_source(src_bad, &config).expect("pipeline error");
    let res_bad = report_bad
        .functions
        .iter()
        .find(|f| f.name == "branch_call_bad")
        .unwrap();
    assert!(
        matches!(
            res_bad.outcome,
            probare_verdict::Outcome::RefutedConfirmed { .. } | probare_verdict::Outcome::Refuted
        ),
        "branch_call bad must be REFUTED, got {:?}",
        res_bad.outcome
    );
}

#[test]
fn test_call_before_and_after_loop() {
    // Tests that calls before and after a loop do not suffer from variable or r_sym capture across loop havoc quantifiers.
    // Callee: inc(x) -> x + 1.
    // Program:
    // a0 = inc(a)  [a0 == a + 1]
    // loop increments counter k from 0 to 5
    // a1 = inc(a0) [a1 == a0 + 1 == a + 2]
    // return a1
    // Hand derivation:
    // Initial call: a < 100 ensures a < 255, a0 == a + 1.
    // Loop: modifies k. Does NOT modify a0. Loop invariant k <= 5 holds. Loop terminates at k == 5.
    // Post-loop call: a0 < 101 < 255, a1 == a0 + 1 == a + 2.
    // Ensures: result == a + 2.
    // Expected: PROVED.
    let src_good = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn call_sandwich(a: u8) -> u8
requires a < 100;
ensures result == a + 2;
{
    let a0: u8 = inc(a);
    let mut k: u8 = 0;
    while k < 5
        invariant k <= 5;
        decreases 5 - k;
    {
        k = k + 1;
    }
    let a1: u8 = inc(a0);
    return a1;
}
"#;
    let config = PipelineConfig::default();
    let report_good = verify_source(src_good, &config).expect("pipeline error");
    let res_good = report_good
        .functions
        .iter()
        .find(|f| f.name == "call_sandwich")
        .unwrap();
    assert!(
        res_good.outcome.is_proved(),
        "call_sandwich good must be PROVED, got {:?}",
        res_good.outcome
    );

    // Bad variant: asserts result == a + 1
    // Hand derivation: result is a + 2, failing postcondition.
    // Expected: REFUTED.
    let src_bad = r#"
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn call_sandwich_bad(a: u8) -> u8
requires a < 100;
ensures result == a + 1;
{
    let a0: u8 = inc(a);
    let mut k: u8 = 0;
    while k < 5
        invariant k <= 5;
        decreases 5 - k;
    {
        k = k + 1;
    }
    let a1: u8 = inc(a0);
    return a1;
}
"#;
    let report_bad = verify_source(src_bad, &config).expect("pipeline error");
    let res_bad = report_bad
        .functions
        .iter()
        .find(|f| f.name == "call_sandwich_bad")
        .unwrap();
    assert!(
        matches!(
            res_bad.outcome,
            probare_verdict::Outcome::RefutedConfirmed { .. } | probare_verdict::Outcome::Refuted
        ),
        "call_sandwich bad must be REFUTED, got {:?}",
        res_bad.outcome
    );
}
