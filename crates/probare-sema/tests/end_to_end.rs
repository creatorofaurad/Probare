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
