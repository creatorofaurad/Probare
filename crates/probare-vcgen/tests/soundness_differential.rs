//! Soundness differential test: executes VC obligations against reference interpreter (probare-interp)
//! over >= 2000 deterministic pseudo-random inputs (spec section 4.3 and step S3).

use std::collections::HashMap;

use probare_core::IntTy;
use probare_interp::{exec_fn, Env, Value};
use probare_ir::{eval_formula, to_twos_complement, ModelValue};
use probare_sema::{check_source, FnDecl, Program};
use probare_vcgen::{generate_vc, Obligation};

/// Deterministic 64-bit linear congruential pseudo-random generator (std only).
struct Lcg {
    state: u64,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.state
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }

    fn next_i8(&mut self) -> i8 {
        (self.next_u64() >> 32) as i8
    }
}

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
fn test_soundness_differential_add_guarded() {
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

    let mut rng = Lcg::new(0x12345678_ABCDEF01);

    for _ in 0..2500 {
        let a = rng.next_u8();
        let b = rng.next_u8();

        let mut interp_env = Env::new();
        interp_env.insert("a".into(), Value::Int(IntTy::U8, a as i128));
        interp_env.insert("b".into(), Value::Int(IntTy::U8, b as i128));

        let mut model_env = HashMap::new();
        model_env.insert("a".into(), ModelValue::BitVec(a as u128, 8));
        model_env.insert("b".into(), ModelValue::BitVec(b as u128, 8));

        let req_holds = a <= 100 && b <= 100;

        let mut obligations_hold = true;
        for ob in &vcs {
            let mut hyps_hold = true;
            for h in &ob.hypotheses {
                if eval_formula(h, &model_env) != Ok(true) {
                    hyps_hold = false;
                    break;
                }
            }
            if hyps_hold && eval_formula(&ob.goal, &model_env) != Ok(true) {
                obligations_hold = false;
                break;
            }
        }

        let vc_verdict = req_holds && obligations_hold;

        let interp_res = exec_fn(func, interp_env, &prog.functions);
        let interp_verdict = interp_res.is_ok();

        assert_eq!(
            vc_verdict, interp_verdict,
            "Soundness differential disagreement on add_guarded: a={}, b={}, vc={}, interp={:?}",
            a, b, vc_verdict, interp_res
        );
    }
}

#[test]
fn test_soundness_differential_add_unguarded() {
    let src = r#"
        fn add_unguarded(a: u8, b: u8) -> u8
            ensures result == a + b;
        {
            return a + b;
        }
    "#;
    let prog = parse_and_check(src);
    let func = &prog.functions[0];
    let vcs = gen_vc(func, &prog);

    let mut rng = Lcg::new(0x87654321_0FEDCBA9);

    for _ in 0..2500 {
        let a = rng.next_u8();
        let b = rng.next_u8();

        let mut interp_env = Env::new();
        interp_env.insert("a".into(), Value::Int(IntTy::U8, a as i128));
        interp_env.insert("b".into(), Value::Int(IntTy::U8, b as i128));

        let mut model_env = HashMap::new();
        model_env.insert("a".into(), ModelValue::BitVec(a as u128, 8));
        model_env.insert("b".into(), ModelValue::BitVec(b as u128, 8));

        let req_holds = true;

        let mut obligations_hold = true;
        for ob in &vcs {
            let mut hyps_hold = true;
            for h in &ob.hypotheses {
                if eval_formula(h, &model_env) != Ok(true) {
                    hyps_hold = false;
                    break;
                }
            }
            if hyps_hold && eval_formula(&ob.goal, &model_env) != Ok(true) {
                obligations_hold = false;
                break;
            }
        }

        let vc_verdict = req_holds && obligations_hold;

        let interp_res = exec_fn(func, interp_env, &prog.functions);
        let interp_verdict = interp_res.is_ok();

        assert_eq!(
            vc_verdict, interp_verdict,
            "Soundness differential disagreement on add_unguarded: a={}, b={}, vc={}, interp={:?}",
            a, b, vc_verdict, interp_res
        );
    }
}

#[test]
fn test_soundness_differential_abs() {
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

    let mut rng = Lcg::new(0x42424242_1337BEEF);

    for _ in 0..2500 {
        let x = rng.next_i8();

        let mut interp_env = Env::new();
        interp_env.insert("x".into(), Value::Int(IntTy::I8, x as i128));

        let mut model_env = HashMap::new();
        model_env.insert(
            "x".into(),
            ModelValue::BitVec(to_twos_complement(x as i128, 8), 8),
        );

        let req_holds = true;

        let mut obligations_hold = true;
        for ob in &vcs {
            let mut hyps_hold = true;
            for h in &ob.hypotheses {
                if eval_formula(h, &model_env) != Ok(true) {
                    hyps_hold = false;
                    break;
                }
            }
            if hyps_hold && eval_formula(&ob.goal, &model_env) != Ok(true) {
                obligations_hold = false;
                break;
            }
        }

        let vc_verdict = req_holds && obligations_hold;

        let interp_res = exec_fn(func, interp_env, &prog.functions);
        let interp_verdict = interp_res.is_ok();

        assert_eq!(
            vc_verdict, interp_verdict,
            "Soundness differential disagreement on abs: x={}, vc={}, interp={:?}",
            x, vc_verdict, interp_res
        );
    }
}
