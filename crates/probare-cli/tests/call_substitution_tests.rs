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
        "Differential testing completed: {num_tested} programs tested. Correct: {num_correct}, Proved: {num_proved}"
    );
}
