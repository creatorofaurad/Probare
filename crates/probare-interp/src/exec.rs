//! Statement execution and function replay mechanics (spec section 3).

use crate::eval::{eval_expr, Env, EvalContext};
use crate::value::Value;
use probare_core::mutant;
use probare_core::RuntimeError;
use probare_sema::{FnDecl, LValue, Stmt};

/// Execution outcome of a block or function body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecOutcome {
    /// Normal completion with updated environment.
    Next(Env),
    /// Explicit return encountered.
    Returned(Option<Value>, Env),
}

/// Result of replaying a function with initial parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayOutcome {
    /// Function completed successfully and satisfied all postconditions.
    Success(Option<Value>),
    /// Precondition was violated at entry.
    PreconditionViolated,
    /// Postcondition was violated at exit.
    PostconditionViolated,
    /// Execution transitioned to an absorbing error state.
    Error(RuntimeError),
    /// Loop decreases invariant violated (did not strictly decrease or became negative).
    DecreasesViolated,
    /// Execution exceeded maximum allowed evaluation steps (out of fuel).
    OutOfFuel,
}

/// Executes a function body in a given environment.
pub fn exec_fn(
    func: &FnDecl,
    mut env: Env,
    functions: &[FnDecl],
) -> Result<Option<Value>, RuntimeError> {
    // Sync parameter names to VarIds if passed by name
    for param in &func.params {
        if env.get_var(param.var).is_none() {
            if let Some(v) = env.get(&param.name).cloned() {
                env.insert_var(param.var, v);
            }
        }
    }
    for (var_id, info) in func.var_table.iter() {
        if env.get_var(var_id).is_none() {
            if let Some(v) = env.get(&info.name).cloned() {
                env.insert_var(var_id, v);
            }
        }
    }

    // Check preconditions
    let old_env = env.clone();
    for req in &func.requires {
        let mut ctx = EvalContext {
            env: &env,
            old_env: Some(&old_env),
            result_val: None,
            functions,
        };
        let passed = eval_expr(req, &mut ctx)?.as_bool()?;
        if !passed {
            return Err(RuntimeError::PreconditionFailed);
        }
    }

    let (res_val, final_env) = match exec_block(&func.body, env, &old_env, functions)? {
        ExecOutcome::Returned(v, e) => (v, e),
        ExecOutcome::Next(e) => (None, e),
    };

    // Check postconditions
    if !mutant!("M104", true, false) {
        for ens in &func.ensures {
            let mut ctx = EvalContext {
                env: &final_env,
                old_env: Some(&old_env),
                result_val: res_val.as_ref(),
                functions,
            };
            let passed = eval_expr(ens, &mut ctx)?.as_bool()?;
            if !passed {
                return Err(RuntimeError::AssertFail);
            }
        }
    }

    Ok(res_val)
}

/// Default fuel (evaluation steps) allocated for counter-example replay.
pub const DEFAULT_REPLAY_FUEL: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
enum StepError {
    Runtime(RuntimeError),
    DecreasesViolated,
    OutOfFuel,
}

impl From<RuntimeError> for StepError {
    fn from(e: RuntimeError) -> Self {
        StepError::Runtime(e)
    }
}

/// Replays a function and returns explicit `ReplayOutcome` for verdict determination.
pub fn replay_fn(func: &FnDecl, entry_env: Env, functions: &[FnDecl]) -> ReplayOutcome {
    replay_fn_with_fuel(func, entry_env, functions, DEFAULT_REPLAY_FUEL)
}

/// Replays a function with explicit fuel limit on execution steps.
pub fn replay_fn_with_fuel(
    func: &FnDecl,
    mut entry_env: Env,
    functions: &[FnDecl],
    mut fuel: usize,
) -> ReplayOutcome {
    // 1. Sync parameter names to VarIds if passed by name
    for param in &func.params {
        if entry_env.get_var(param.var).is_none() {
            if let Some(v) = entry_env.get(&param.name).cloned() {
                entry_env.insert_var(param.var, v);
            }
        }
    }
    for (var_id, info) in func.var_table.iter() {
        if entry_env.get_var(var_id).is_none() {
            if let Some(v) = entry_env.get(&info.name).cloned() {
                entry_env.insert_var(var_id, v);
            }
        }
    }

    // 2. Verify requires: If not satisfied, this is not a valid counterexample from entry state
    let old_env = entry_env.clone();
    for req in &func.requires {
        let mut ctx = EvalContext {
            env: &entry_env,
            old_env: Some(&old_env),
            result_val: None,
            functions,
        };
        match eval_expr(req, &mut ctx) {
            Ok(val) => match val.as_bool() {
                Ok(true) => {}
                _ => return ReplayOutcome::PreconditionViolated,
            },
            Err(_) => return ReplayOutcome::PreconditionViolated,
        }
    }

    // 3. Execute statements with fuel
    let (res_val, final_env) =
        match exec_block_fueled(&func.body, entry_env, &old_env, functions, &mut fuel) {
            Ok(ExecOutcome::Returned(v, e)) => (v, e),
            Ok(ExecOutcome::Next(e)) => (None, e),
            Err(StepError::Runtime(err)) => return ReplayOutcome::Error(err),
            Err(StepError::DecreasesViolated) => return ReplayOutcome::DecreasesViolated,
            Err(StepError::OutOfFuel) => return ReplayOutcome::OutOfFuel,
        };

    // 4. Verify ensures
    for ens in &func.ensures {
        let mut ctx = EvalContext {
            env: &final_env,
            old_env: Some(&old_env),
            result_val: res_val.as_ref(),
            functions,
        };
        match eval_expr(ens, &mut ctx) {
            Ok(val) => match val.as_bool() {
                Ok(true) => {}
                _ => return ReplayOutcome::PostconditionViolated,
            },
            Err(e) => return ReplayOutcome::Error(e),
        }
    }

    ReplayOutcome::Success(res_val)
}

/// Executes a sequence of statements without explicit fuel limit.
pub fn exec_block(
    stmts: &[Stmt],
    env: Env,
    old_env: &Env,
    functions: &[FnDecl],
) -> Result<ExecOutcome, RuntimeError> {
    let mut fuel = usize::MAX;
    match exec_block_fueled(stmts, env, old_env, functions, &mut fuel) {
        Ok(outcome) => Ok(outcome),
        Err(StepError::Runtime(e)) => Err(e),
        Err(StepError::DecreasesViolated) => Err(RuntimeError::Internal("decreases violated")),
        Err(StepError::OutOfFuel) => Err(RuntimeError::Internal("out of fuel")),
    }
}

fn exec_block_fueled(
    stmts: &[Stmt],
    mut env: Env,
    old_env: &Env,
    functions: &[FnDecl],
    fuel: &mut usize,
) -> Result<ExecOutcome, StepError> {
    for stmt in stmts {
        if *fuel == 0 {
            return Err(StepError::OutOfFuel);
        }
        *fuel -= 1;

        match stmt {
            Stmt::Let {
                var,
                name,
                is_mut: _,
                init,
                ..
            } => {
                let mut ctx = EvalContext {
                    env: &env,
                    old_env: Some(old_env),
                    result_val: None,
                    functions,
                };
                let val = eval_expr(init, &mut ctx)?;
                env.insert_var(*var, val.clone());
                env.insert(name.clone(), val);
            }
            Stmt::Assign { lhs, rhs, .. } => {
                let mut ctx = EvalContext {
                    env: &env,
                    old_env: Some(old_env),
                    result_val: None,
                    functions,
                };
                let val = eval_expr(rhs, &mut ctx)?;
                match lhs {
                    LValue::Var(var_id, _) => {
                        if env.get_var(*var_id).is_some() {
                            env.insert_var(*var_id, val);
                        } else {
                            return Err(StepError::Runtime(RuntimeError::Internal(
                                "assignment to unbound variable",
                            )));
                        }
                    }
                    LValue::Index(var_id, idx_expr, _) => {
                        let idx_val = eval_expr(idx_expr, &mut ctx)?;
                        let (_, idx) = idx_val.as_int()?;
                        if idx < 0 {
                            return Err(StepError::Runtime(RuntimeError::OutOfBounds));
                        }
                        let arr_ref = env.get_var_mut(*var_id).ok_or(StepError::Runtime(
                            RuntimeError::Internal("array store target not found"),
                        ))?;
                        match arr_ref {
                            Value::Array(ref mut elems) => {
                                let uidx = idx as usize;
                                if uidx < elems.len() {
                                    elems[uidx] = val;
                                } else {
                                    return Err(StepError::Runtime(RuntimeError::OutOfBounds));
                                }
                            }
                            _ => return Err(StepError::Runtime(RuntimeError::OutOfBounds)),
                        }
                    }
                }
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let mut ctx = EvalContext {
                    env: &env,
                    old_env: Some(old_env),
                    result_val: None,
                    functions,
                };
                let c = eval_expr(cond, &mut ctx)?.as_bool()?;
                if c {
                    match exec_block_fueled(then_block, env, old_env, functions, fuel)? {
                        ExecOutcome::Returned(v, e) => return Ok(ExecOutcome::Returned(v, e)),
                        ExecOutcome::Next(e) => env = e,
                    }
                } else {
                    match exec_block_fueled(else_block, env, old_env, functions, fuel)? {
                        ExecOutcome::Returned(v, e) => return Ok(ExecOutcome::Returned(v, e)),
                        ExecOutcome::Next(e) => env = e,
                    }
                }
            }
            Stmt::While {
                cond,
                invariants,
                decreases,
                body,
                ..
            } => {
                // Check initial invariants
                for inv in invariants {
                    let mut ctx = EvalContext {
                        env: &env,
                        old_env: Some(old_env),
                        result_val: None,
                        functions,
                    };
                    if !eval_expr(inv, &mut ctx)?.as_bool()? {
                        return Err(StepError::Runtime(RuntimeError::InvariantFailed));
                    }
                }

                loop {
                    if *fuel == 0 {
                        return Err(StepError::OutOfFuel);
                    }
                    *fuel -= 1;

                    let mut ctx = EvalContext {
                        env: &env,
                        old_env: Some(old_env),
                        result_val: None,
                        functions,
                    };
                    let c = eval_expr(cond, &mut ctx)?.as_bool()?;
                    if !c {
                        break;
                    }

                    // Evaluate decreases metric before body
                    let dec_val_before = eval_expr(decreases, &mut ctx)?;
                    let (_, dec_num_before) = dec_val_before.as_int()?;
                    if dec_num_before < 0 {
                        return Err(StepError::DecreasesViolated);
                    }

                    // Execute body
                    match exec_block_fueled(body, env, old_env, functions, fuel)? {
                        ExecOutcome::Returned(v, e) => return Ok(ExecOutcome::Returned(v, e)),
                        ExecOutcome::Next(e) => env = e,
                    }

                    // Check invariants hold after iteration
                    if !mutant!("M105", true, false) {
                        for inv in invariants {
                            let mut ctx = EvalContext {
                                env: &env,
                                old_env: Some(old_env),
                                result_val: None,
                                functions,
                            };
                            if !eval_expr(inv, &mut ctx)?.as_bool()? {
                                return Err(StepError::Runtime(RuntimeError::InvariantFailed));
                            }
                        }
                    }

                    // Check decrease: must be strictly smaller and non-negative
                    let mut post_ctx = EvalContext {
                        env: &env,
                        old_env: Some(old_env),
                        result_val: None,
                        functions,
                    };
                    let dec_val_after = eval_expr(decreases, &mut post_ctx)?;
                    let (_, dec_num_after) = dec_val_after.as_int()?;
                    if dec_num_after < 0 || dec_num_after >= dec_num_before {
                        return Err(StepError::DecreasesViolated);
                    }
                }
            }
            Stmt::Assert { cond, .. } => {
                let mut ctx = EvalContext {
                    env: &env,
                    old_env: Some(old_env),
                    result_val: None,
                    functions,
                };
                let passed = eval_expr(cond, &mut ctx)?.as_bool()?;
                if !passed && !mutant!("M67", true, false) {
                    return Err(StepError::Runtime(RuntimeError::AssertFail));
                }
            }
            Stmt::Return { val, .. } => {
                let res = match val {
                    Some(e) => {
                        let mut ctx = EvalContext {
                            env: &env,
                            old_env: Some(old_env),
                            result_val: None,
                            functions,
                        };
                        Some(eval_expr(e, &mut ctx)?)
                    }
                    None => None,
                };
                return Ok(ExecOutcome::Returned(res, env));
            }
            Stmt::Call { name, args, .. } => {
                let mut ctx = EvalContext {
                    env: &env,
                    old_env: Some(old_env),
                    result_val: None,
                    functions,
                };
                let callee = functions
                    .iter()
                    .find(|f| &f.name == name)
                    .ok_or(StepError::Runtime(RuntimeError::Internal(
                        "callee not found in statement call",
                    )))?
                    .clone();
                let mut evaluated_args = Vec::with_capacity(args.len());
                for arg in args {
                    evaluated_args.push(eval_expr(arg, &mut ctx)?);
                }
                let mut callee_env = Env::new();
                for (param, val) in callee.params.iter().zip(evaluated_args) {
                    callee_env.insert_var(param.var, val.clone());
                    callee_env.insert(param.name.clone(), val);
                }
                let _ = exec_fn(&callee, callee_env, functions)?;
            }
        }
    }
    Ok(ExecOutcome::Next(env))
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_core::{IntTy, Span};
    use probare_sema::{BinOp, Expr, ExprKind, Param, Type, VarTable};

    fn span() -> Span {
        Span::new(0, 0)
    }

    #[test]
    fn test_add_guarded_conformance_replay() {
        // fn add_guarded(a: u8, b: u8) -> u8
        // requires a <= 100;
        // requires b <= 100;
        // ensures result == a + b;
        // { return a + b; }
        let sp = span();
        let u8_ty = Type::Int(IntTy::U8);

        let mut vt = VarTable::new();
        let va = vt.insert("a".to_string(), u8_ty.clone(), false);
        let vb = vt.insert("b".to_string(), u8_ty.clone(), false);

        let func = FnDecl {
            name: "add_guarded".to_string(),
            params: vec![
                Param {
                    var: va,
                    name: "a".to_string(),
                    ty: u8_ty.clone(),
                    span: sp,
                },
                Param {
                    var: vb,
                    name: "b".to_string(),
                    ty: u8_ty.clone(),
                    span: sp,
                },
            ],
            ret_ty: Some(u8_ty.clone()),
            requires: vec![
                Expr {
                    kind: ExprKind::Binary(
                        BinOp::Le,
                        Box::new(Expr {
                            kind: ExprKind::Var(va),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                        Box::new(Expr {
                            kind: ExprKind::IntLit(100),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                    ),
                    ty: Type::Bool,
                    span: sp,
                },
                Expr {
                    kind: ExprKind::Binary(
                        BinOp::Le,
                        Box::new(Expr {
                            kind: ExprKind::Var(vb),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                        Box::new(Expr {
                            kind: ExprKind::IntLit(100),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                    ),
                    ty: Type::Bool,
                    span: sp,
                },
            ],
            ensures: vec![Expr {
                kind: ExprKind::Binary(
                    BinOp::Eq,
                    Box::new(Expr {
                        kind: ExprKind::Result,
                        ty: u8_ty.clone(),
                        span: sp,
                    }),
                    Box::new(Expr {
                        kind: ExprKind::Binary(
                            BinOp::Add,
                            Box::new(Expr {
                                kind: ExprKind::Var(va),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                            Box::new(Expr {
                                kind: ExprKind::Var(vb),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                        ),
                        ty: u8_ty.clone(),
                        span: sp,
                    }),
                ),
                ty: Type::Bool,
                span: sp,
            }],
            body: vec![Stmt::Return {
                val: Some(Expr {
                    kind: ExprKind::Binary(
                        BinOp::Add,
                        Box::new(Expr {
                            kind: ExprKind::Var(va),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                        Box::new(Expr {
                            kind: ExprKind::Var(vb),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                    ),
                    ty: u8_ty.clone(),
                    span: sp,
                }),
                span: sp,
            }],
            var_table: vt,
            span: sp,
        };

        // Valid execution: a = 50, b = 70 => result = 120
        let val_50 = match Value::new_int(IntTy::U8, 50) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let val_70 = match Value::new_int(IntTy::U8, 70) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let val_120 = match Value::new_int(IntTy::U8, 120) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };

        let mut env = Env::new();
        env.insert("a".to_string(), val_50);
        env.insert("b".to_string(), val_70);
        let res = replay_fn(&func, env, &[]);
        assert_eq!(res, ReplayOutcome::Success(Some(val_120)));

        // Violating precondition: a = 150
        let val_150 = match Value::new_int(IntTy::U8, 150) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let val_50_b = match Value::new_int(IntTy::U8, 50) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let mut bad_pre = Env::new();
        bad_pre.insert("a".to_string(), val_150);
        bad_pre.insert("b".to_string(), val_50_b);
        assert_eq!(
            replay_fn(&func, bad_pre, &[]),
            ReplayOutcome::PreconditionViolated
        );
    }

    #[test]
    fn test_add_unguarded_counterexample_overflow() {
        // fn add_unguarded(a: u8, b: u8) -> u8 { return a + b; }
        let sp = span();
        let u8_ty = Type::Int(IntTy::U8);

        let mut vt = VarTable::new();
        let va = vt.insert("a".to_string(), u8_ty.clone(), false);
        let vb = vt.insert("b".to_string(), u8_ty.clone(), false);

        let func = FnDecl {
            name: "add_unguarded".to_string(),
            params: vec![
                Param {
                    var: va,
                    name: "a".to_string(),
                    ty: u8_ty.clone(),
                    span: sp,
                },
                Param {
                    var: vb,
                    name: "b".to_string(),
                    ty: u8_ty.clone(),
                    span: sp,
                },
            ],
            ret_ty: Some(u8_ty.clone()),
            requires: vec![],
            ensures: vec![],
            body: vec![Stmt::Return {
                val: Some(Expr {
                    kind: ExprKind::Binary(
                        BinOp::Add,
                        Box::new(Expr {
                            kind: ExprKind::Var(va),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                        Box::new(Expr {
                            kind: ExprKind::Var(vb),
                            ty: u8_ty.clone(),
                            span: sp,
                        }),
                    ),
                    ty: u8_ty.clone(),
                    span: sp,
                }),
                span: sp,
            }],
            var_table: vt,
            span: sp,
        };

        // Counterexample model: a = 200, b = 100 -> Overflow
        let val_200 = match Value::new_int(IntTy::U8, 200) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let val_100 = match Value::new_int(IntTy::U8, 100) {
            Ok(v) => v,
            Err(_) => panic!("valid u8"),
        };
        let mut ce_env = Env::new();
        ce_env.insert("a".to_string(), val_200);
        ce_env.insert("b".to_string(), val_100);
        let res = replay_fn(&func, ce_env, &[]);
        assert_eq!(res, ReplayOutcome::Error(RuntimeError::Overflow));
    }

    #[test]
    fn test_abs_i8_min_counterexample_overflow() {
        // fn abs(x: i8) -> i8 ensures result >= 0; { if x < 0 { return -x; } return x; }
        let sp = span();
        let i8_ty = Type::Int(IntTy::I8);

        let mut vt = VarTable::new();
        let vx = vt.insert("x".to_string(), i8_ty.clone(), false);

        let func = FnDecl {
            name: "abs".to_string(),
            params: vec![Param {
                var: vx,
                name: "x".to_string(),
                ty: i8_ty.clone(),
                span: sp,
            }],
            ret_ty: Some(i8_ty.clone()),
            requires: vec![],
            ensures: vec![Expr {
                kind: ExprKind::Binary(
                    BinOp::Ge,
                    Box::new(Expr {
                        kind: ExprKind::Result,
                        ty: i8_ty.clone(),
                        span: sp,
                    }),
                    Box::new(Expr {
                        kind: ExprKind::IntLit(0),
                        ty: i8_ty.clone(),
                        span: sp,
                    }),
                ),
                ty: Type::Bool,
                span: sp,
            }],
            body: vec![
                Stmt::If {
                    cond: Expr {
                        kind: ExprKind::Binary(
                            BinOp::Lt,
                            Box::new(Expr {
                                kind: ExprKind::Var(vx),
                                ty: i8_ty.clone(),
                                span: sp,
                            }),
                            Box::new(Expr {
                                kind: ExprKind::IntLit(0),
                                ty: i8_ty.clone(),
                                span: sp,
                            }),
                        ),
                        ty: Type::Bool,
                        span: sp,
                    },
                    then_block: vec![Stmt::Return {
                        val: Some(Expr {
                            kind: ExprKind::Unary(
                                probare_sema::UnOp::Neg,
                                Box::new(Expr {
                                    kind: ExprKind::Var(vx),
                                    ty: i8_ty.clone(),
                                    span: sp,
                                }),
                            ),
                            ty: i8_ty.clone(),
                            span: sp,
                        }),
                        span: sp,
                    }],
                    else_block: vec![],
                    span: sp,
                },
                Stmt::Return {
                    val: Some(Expr {
                        kind: ExprKind::Var(vx),
                        ty: i8_ty.clone(),
                        span: sp,
                    }),
                    span: sp,
                },
            ],
            var_table: vt,
            span: sp,
        };

        // x = -128 (i8::MIN) -> Overflow on -x
        let val_min = match Value::new_int(IntTy::I8, -128) {
            Ok(v) => v,
            Err(_) => panic!("valid i8"),
        };
        let mut ce_env = Env::new();
        ce_env.insert("x".to_string(), val_min);
        let res = replay_fn(&func, ce_env, &[]);
        assert_eq!(res, ReplayOutcome::Error(RuntimeError::Overflow));
    }

    #[test]
    fn test_killer_m104_postcondition_checked() {
        let sp = Span::new(0, 0);
        let u8_ty = Type::Int(IntTy::U8);
        let mut vt = VarTable::new();
        let vx = vt.insert("x".into(), u8_ty.clone(), false);

        let func = FnDecl {
            name: "f".into(),
            params: vec![Param {
                name: "x".into(),
                var: vx,
                ty: u8_ty.clone(),
                span: sp,
            }],
            ret_ty: Some(u8_ty.clone()),
            requires: vec![],
            ensures: vec![Expr {
                kind: ExprKind::Binary(
                    BinOp::Eq,
                    Box::new(Expr {
                        kind: ExprKind::Result,
                        ty: u8_ty.clone(),
                        span: sp,
                    }),
                    Box::new(Expr {
                        kind: ExprKind::IntLit(100),
                        ty: u8_ty.clone(),
                        span: sp,
                    }),
                ),
                ty: Type::Bool,
                span: sp,
            }],
            body: vec![Stmt::Return {
                val: Some(Expr {
                    kind: ExprKind::IntLit(42),
                    ty: u8_ty.clone(),
                    span: sp,
                }),
                span: sp,
            }],
            var_table: vt,
            span: sp,
        };

        let mut env = Env::new();
        let val_0 = match Value::new_int(IntTy::U8, 0) {
            Ok(v) => v,
            Err(_) => return,
        };
        env.insert("x".into(), val_0);
        let res = exec_fn(&func, env, &[]);
        assert_eq!(
            res,
            Err(RuntimeError::AssertFail),
            "Postcondition violation must be checked"
        );
    }

    #[test]
    fn test_killer_m105_loop_invariant_checked() {
        let sp = Span::new(0, 0);
        let u8_ty = Type::Int(IntTy::U8);
        let mut vt = VarTable::new();
        let vx = vt.insert("x".into(), u8_ty.clone(), true);

        // while x < 2 inv x == 0 dec 2 - x { x = x + 1; } -> inv fails after 1st iter!
        let func = FnDecl {
            name: "f".into(),
            params: vec![],
            ret_ty: None,
            requires: vec![],
            ensures: vec![],
            body: vec![
                Stmt::Let {
                    name: "x".into(),
                    var: vx,
                    ty: u8_ty.clone(),
                    is_mut: true,
                    init: Expr {
                        kind: ExprKind::IntLit(0),
                        ty: u8_ty.clone(),
                        span: sp,
                    },
                    span: sp,
                },
                Stmt::While {
                    cond: Expr {
                        kind: ExprKind::Binary(
                            BinOp::Lt,
                            Box::new(Expr {
                                kind: ExprKind::Var(vx),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                            Box::new(Expr {
                                kind: ExprKind::IntLit(2),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                        ),
                        ty: Type::Bool,
                        span: sp,
                    },
                    invariants: vec![Expr {
                        kind: ExprKind::Binary(
                            BinOp::Eq,
                            Box::new(Expr {
                                kind: ExprKind::Var(vx),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                            Box::new(Expr {
                                kind: ExprKind::IntLit(0),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                        ),
                        ty: Type::Bool,
                        span: sp,
                    }],
                    decreases: Expr {
                        kind: ExprKind::Binary(
                            BinOp::Sub,
                            Box::new(Expr {
                                kind: ExprKind::IntLit(2),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                            Box::new(Expr {
                                kind: ExprKind::Var(vx),
                                ty: u8_ty.clone(),
                                span: sp,
                            }),
                        ),
                        ty: u8_ty.clone(),
                        span: sp,
                    },
                    body: vec![Stmt::Assign {
                        lhs: LValue::Var(vx, sp),
                        rhs: Expr {
                            kind: ExprKind::Binary(
                                BinOp::Add,
                                Box::new(Expr {
                                    kind: ExprKind::Var(vx),
                                    ty: u8_ty.clone(),
                                    span: sp,
                                }),
                                Box::new(Expr {
                                    kind: ExprKind::IntLit(1),
                                    ty: u8_ty.clone(),
                                    span: sp,
                                }),
                            ),
                            ty: u8_ty.clone(),
                            span: sp,
                        },
                        span: sp,
                    }],
                    span: sp,
                },
            ],
            var_table: vt,
            span: sp,
        };

        let env = Env::new();
        let res = exec_fn(&func, env, &[]);
        assert_eq!(
            res,
            Err(RuntimeError::InvariantFailed),
            "Invariant must fail on second iteration"
        );
    }
}
