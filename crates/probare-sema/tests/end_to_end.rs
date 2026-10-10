//! End-to-end conformance test: parse and check programs from spec section 6,
//! then execute the typed IR in probare-interp and verify conformance outcomes.

use probare_core::{IntTy, RuntimeError};
use probare_interp::{exec_fn, replay_fn, Env, ReplayOutcome, Value};
use probare_sema::check_source;

#[test]
fn test_end_to_end_conformance_suite() {
    let src = r#"
        fn add_guarded(a: u8, b: u8) -> u8
            requires a <= 100;
            requires b <= 100;
            ensures result == a + b;
        {
            return a + b;
        }

        fn add_unguarded(a: u8, b: u8) -> u8 {
            return a + b;
        }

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

    let program = match check_source(src) {
        Ok(p) => p,
        Err(e) => panic!("conformance source should check successfully: {:?}", e),
    };
    assert_eq!(program.functions.len(), 3);

    let add_guarded_fn = &program.functions[0];
    let add_unguarded_fn = &program.functions[1];
    let abs_fn = &program.functions[2];

    assert_eq!(add_guarded_fn.name, "add_guarded");
    assert_eq!(add_unguarded_fn.name, "add_unguarded");
    assert_eq!(abs_fn.name, "abs");

    // 1. add_guarded(100, 100) -> 200
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Int(IntTy::U8, 100));
        env.insert("b".to_string(), Value::Int(IntTy::U8, 100));

        let res = exec_fn(add_guarded_fn, env.clone(), &program.functions);
        assert_eq!(res, Ok(Some(Value::Int(IntTy::U8, 200))));

        let replay = replay_fn(add_guarded_fn, env, &program.functions);
        assert_eq!(
            replay,
            ReplayOutcome::Success(Some(Value::Int(IntTy::U8, 200)))
        );
    }

    // 2. add_unguarded(200, 100) -> Overflow
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Int(IntTy::U8, 200));
        env.insert("b".to_string(), Value::Int(IntTy::U8, 100));

        let res = exec_fn(add_unguarded_fn, env.clone(), &program.functions);
        assert_eq!(res, Err(RuntimeError::Overflow));

        let replay = replay_fn(add_unguarded_fn, env, &program.functions);
        assert_eq!(replay, ReplayOutcome::Error(RuntimeError::Overflow));
    }

    // 3. abs(-128 as i8) -> Overflow
    {
        let mut env = Env::new();
        env.insert("x".to_string(), Value::Int(IntTy::I8, -128));

        let res = exec_fn(abs_fn, env.clone(), &program.functions);
        assert_eq!(res, Err(RuntimeError::Overflow));

        let replay = replay_fn(abs_fn, env, &program.functions);
        assert_eq!(replay, ReplayOutcome::Error(RuntimeError::Overflow));
    }

    // 4. abs(5) -> 5
    {
        let mut env = Env::new();
        env.insert("x".to_string(), Value::Int(IntTy::I8, 5));

        let res = exec_fn(abs_fn, env.clone(), &program.functions);
        assert_eq!(res, Ok(Some(Value::Int(IntTy::I8, 5))));

        let replay = replay_fn(abs_fn, env, &program.functions);
        assert_eq!(
            replay,
            ReplayOutcome::Success(Some(Value::Int(IntTy::I8, 5)))
        );
    }
}

#[test]
fn test_short_circuit_with_failing_call() {
    let src = r#"
        fn g(x: u8) -> bool {
            return 1 / (x - x) == 1;
        }

        fn test_and(a: bool, x: u8) -> bool {
            return a && g(x);
        }

        fn test_or(a: bool, x: u8) -> bool {
            return a || g(x);
        }
    "#;
    let program = match check_source(src) {
        Ok(p) => p,
        Err(e) => panic!("source should check: {:?}", e),
    };
    let test_and_fn = &program.functions[1];
    let test_or_fn = &program.functions[2];

    // a && g(x) gives false for a=false
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Bool(false));
        env.insert("x".to_string(), Value::Int(IntTy::U8, 0));
        let res = exec_fn(test_and_fn, env, &program.functions);
        assert_eq!(res, Ok(Some(Value::Bool(false))));
    }

    // a && g(x) gives DivZero for a=true
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Bool(true));
        env.insert("x".to_string(), Value::Int(IntTy::U8, 0));
        let res = exec_fn(test_and_fn, env, &program.functions);
        assert_eq!(res, Err(RuntimeError::DivZero));
    }

    // a || g(x) gives true for a=true
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Bool(true));
        env.insert("x".to_string(), Value::Int(IntTy::U8, 0));
        let res = exec_fn(test_or_fn, env, &program.functions);
        assert_eq!(res, Ok(Some(Value::Bool(true))));
    }

    // a || g(x) gives DivZero for a=false
    {
        let mut env = Env::new();
        env.insert("a".to_string(), Value::Bool(false));
        env.insert("x".to_string(), Value::Int(IntTy::U8, 0));
        let res = exec_fn(test_or_fn, env, &program.functions);
        assert_eq!(res, Err(RuntimeError::DivZero));
    }
}

#[test]
fn test_evaluation_order_left_to_right() {
    let src = r#"
        fn h(x: u8) -> u8 {
            return x + 255;
        }

        fn k(x: u8) -> u8 {
            return 1 / (x - x);
        }

        fn m(x: u8) -> u8 {
            return h(x) + k(x);
        }
    "#;
    let program = match check_source(src) {
        Ok(p) => p,
        Err(e) => panic!("source should check: {:?}", e),
    };
    let m_fn = &program.functions[2];

    let mut env = Env::new();
    env.insert("x".to_string(), Value::Int(IntTy::U8, 1));
    let res = exec_fn(m_fn, env, &program.functions);
    // m(1) is Overflow because h evaluates first (1 + 255 overflows before k divides by zero)
    assert_eq!(res, Err(RuntimeError::Overflow));
}

#[test]
fn test_block_shadowing_and_distinct_var_ids() {
    let src = r#"
        fn s(c: bool) -> u8 {
            let x: u8 = 1;
            if c {
                let x: u8 = 2;
                return x;
            }
            return x;
        }
    "#;
    let program = match check_source(src) {
        Ok(p) => p,
        Err(e) => panic!("source should check: {:?}", e),
    };
    let s_fn = &program.functions[0];

    // s(true) = 2
    {
        let mut env = Env::new();
        env.insert("c".to_string(), Value::Bool(true));
        let res = exec_fn(s_fn, env, &program.functions);
        assert_eq!(res, Ok(Some(Value::Int(IntTy::U8, 2))));
    }

    // s(false) = 1
    {
        let mut env = Env::new();
        env.insert("c".to_string(), Value::Bool(false));
        let res = exec_fn(s_fn, env, &program.functions);
        assert_eq!(res, Ok(Some(Value::Int(IntTy::U8, 1))));
    }

    // Verify the two `x` variables have different VarIds
    let outer_var = match &s_fn.body[0] {
        probare_sema::Stmt::Let { var, .. } => *var,
        other => panic!("expected Let stmt, got {:?}", other),
    };
    let inner_var = match &s_fn.body[1] {
        probare_sema::Stmt::If { then_block, .. } => match &then_block[0] {
            probare_sema::Stmt::Let { var, .. } => *var,
            other => panic!("expected Let stmt in then_block, got {:?}", other),
        },
        other => panic!("expected If stmt, got {:?}", other),
    };
    assert_ne!(
        outer_var, inner_var,
        "the two `x` variables must have different VarIds"
    );
}
