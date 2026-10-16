//! Expression evaluation and absorbing error transitions (spec section 3.2, 3.3).

use crate::value::Value;
use probare_core::{mutant, RuntimeError};
use probare_sema::{BinOp, Expr, ExprKind, Type, UnOp, VarId};
use std::collections::HashMap;

/// Runtime environment mapping variable IDs and names to their values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env {
    vars: HashMap<VarId, Value>,
    names: HashMap<String, Value>,
}

impl Env {
    /// Creates a new empty environment.
    pub fn new() -> Self {
        Self {
            vars: HashMap::new(),
            names: HashMap::new(),
        }
    }

    /// Inserts or updates a variable binding by source name.
    pub fn insert(&mut self, name: String, val: Value) {
        self.names.insert(name, val);
    }

    /// Inserts or updates a variable binding by VarId.
    pub fn insert_var(&mut self, var: VarId, val: Value) {
        self.vars.insert(var, val);
    }

    /// Looks up a variable binding by VarId.
    pub fn get_var(&self, var: VarId) -> Option<&Value> {
        self.vars.get(&var)
    }

    /// Gets a mutable reference to a variable binding by VarId.
    pub fn get_var_mut(&mut self, var: VarId) -> Option<&mut Value> {
        self.vars.get_mut(&var)
    }

    /// Looks up a variable binding by name.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.names.get(name)
    }

    /// Gets a mutable reference to a variable binding by name.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.names.get_mut(name)
    }

    /// Removes a variable binding by name.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.names.remove(name)
    }

    /// Removes a variable binding by VarId.
    pub fn remove_var(&mut self, var: VarId) -> Option<Value> {
        self.vars.remove(&var)
    }

    /// Returns all current name bindings.
    pub fn bindings(&self) -> &HashMap<String, Value> {
        &self.names
    }

    /// Returns all current VarId bindings.
    pub fn var_bindings(&self) -> &HashMap<VarId, Value> {
        &self.vars
    }
}

/// Context for evaluating expressions and specs.
pub struct EvalContext<'a> {
    /// Current variable bindings.
    pub env: &'a Env,
    /// Function entry state for evaluating `old(...)`.
    pub old_env: Option<&'a Env>,
    /// Return value for evaluating `result` in postconditions.
    pub result_val: Option<&'a Value>,
    /// Available declared functions for call dispatch.
    pub functions: &'a [probare_sema::FnDecl],
}

/// Evaluates a typed expression in the given context.
pub fn eval_expr(expr: &Expr, ctx: &mut EvalContext<'_>) -> Result<Value, RuntimeError> {
    match &expr.kind {
        ExprKind::BoolLit(b) => Ok(Value::Bool(*b)),
        ExprKind::IntLit(n) => match &expr.ty {
            Type::Int(ty) => Value::new_int(*ty, *n),
            _ => Err(RuntimeError::Overflow),
        },
        ExprKind::Var(var_id) => ctx
            .env
            .get_var(*var_id)
            .cloned()
            .ok_or(RuntimeError::Internal("unbound variable")),
        ExprKind::Index(arr_expr, idx_expr) => {
            let arr_val = eval_expr(arr_expr, ctx)?;
            let idx_val = eval_expr(idx_expr, ctx)?;
            let (_, idx) = idx_val.as_int()?;
            if idx < 0 {
                return Err(RuntimeError::OutOfBounds);
            }
            match arr_val {
                Value::Array(elems) => {
                    let uidx = idx as usize;
                    let bound = mutant!("M106", elems.len() + 1, elems.len());
                    if uidx < bound {
                        if uidx < elems.len() {
                            Ok(elems[uidx].clone())
                        } else {
                            Ok(Value::new_int(probare_core::IntTy::U8, 0)
                                .unwrap_or(Value::Bool(false)))
                        }
                    } else if mutant!("M66", true, false) && !elems.is_empty() {
                        Ok(elems[uidx % elems.len()].clone())
                    } else {
                        Err(RuntimeError::OutOfBounds)
                    }
                }
                _ => Err(RuntimeError::OutOfBounds),
            }
        }
        ExprKind::Call(fn_name, args) => {
            // Function call evaluation: acyclic, earlier declared.
            let callee_opt = ctx.functions.iter().find(|f| &f.name == fn_name);

            let callee = match callee_opt {
                Some(f) => f.clone(),
                None => {
                    if mutant!("M71", true, false) {
                        return Err(RuntimeError::AssertFail);
                    } else {
                        return Err(RuntimeError::Internal("callee not found"));
                    }
                }
            };

            let mut evaluated_args = Vec::with_capacity(args.len());
            for arg in args {
                evaluated_args.push(eval_expr(arg, ctx)?);
            }

            // Call function in a fresh frame
            let mut callee_env = Env::new();
            for (param, val) in callee.params.iter().zip(evaluated_args) {
                callee_env.insert_var(param.var, val.clone());
                callee_env.insert(param.name.clone(), val);
            }

            let res = crate::exec::exec_fn(&callee, callee_env, ctx.functions)?;
            res.ok_or(RuntimeError::Internal("missing return value"))
        }
        ExprKind::Unary(op, inner) => {
            let v = eval_expr(inner, ctx)?;
            eval_unop(*op, v)
        }
        ExprKind::Binary(op, lhs, rhs) => {
            // Short-circuiting operators
            if *op == BinOp::And {
                let l = eval_expr(lhs, ctx)?.as_bool()?;
                if !l {
                    return Ok(Value::Bool(false));
                }
                let r = eval_expr(rhs, ctx)?.as_bool()?;
                return Ok(Value::Bool(r));
            }
            if *op == BinOp::Or {
                let l = eval_expr(lhs, ctx)?.as_bool()?;
                if l {
                    return Ok(Value::Bool(true));
                }
                let r = eval_expr(rhs, ctx)?.as_bool()?;
                return Ok(Value::Bool(r));
            }

            let l = eval_expr(lhs, ctx)?;
            let r = eval_expr(rhs, ctx)?;
            eval_binop(*op, l, r)
        }
        ExprKind::Cast(inner, target_ty) => {
            let v = eval_expr(inner, ctx)?;
            eval_cast(v, target_ty)
        }
        ExprKind::Result => ctx
            .result_val
            .cloned()
            .ok_or(RuntimeError::Internal("missing result value")),
        ExprKind::Old(inner) => {
            let old_e = ctx
                .old_env
                .ok_or(RuntimeError::Internal("missing old environment"))?;
            let mut old_ctx = EvalContext {
                env: old_e,
                old_env: None,
                result_val: None,
                functions: ctx.functions,
            };
            eval_expr(inner, &mut old_ctx)
        }
        ExprKind::Implies(p, q) => {
            let p_val = eval_expr(p, ctx)?.as_bool()?;
            if !p_val {
                Ok(Value::Bool(true))
            } else {
                let q_val = eval_expr(q, ctx)?.as_bool()?;
                Ok(Value::Bool(q_val))
            }
        }
        ExprKind::Forall {
            var,
            name,
            lo,
            hi,
            body,
        } => {
            let lo_val = eval_expr(lo, ctx)?;
            let hi_val = eval_expr(hi, ctx)?;
            let (ty_lo, lo_num) = lo_val.as_int()?;
            let (_, hi_num) = hi_val.as_int()?;

            let mut current = lo_num;
            while current < hi_num {
                let mut loop_env = ctx.env.clone();
                let v = Value::new_int(ty_lo, current)?;
                loop_env.insert_var(*var, v.clone());
                loop_env.insert(name.clone(), v);
                let mut sub_ctx = EvalContext {
                    env: &loop_env,
                    old_env: ctx.old_env,
                    result_val: ctx.result_val,
                    functions: ctx.functions,
                };
                let b = eval_expr(body, &mut sub_ctx)?.as_bool()?;
                if !b {
                    return Ok(Value::Bool(false));
                }
                current = current.checked_add(1).ok_or(RuntimeError::Overflow)?;
            }
            Ok(Value::Bool(true))
        }
        ExprKind::Exists {
            var,
            name,
            lo,
            hi,
            body,
        } => {
            let lo_val = eval_expr(lo, ctx)?;
            let hi_val = eval_expr(hi, ctx)?;
            let (ty_lo, lo_num) = lo_val.as_int()?;
            let (_, hi_num) = hi_val.as_int()?;

            let mut current = lo_num;
            while current < hi_num {
                let mut loop_env = ctx.env.clone();
                let v = Value::new_int(ty_lo, current)?;
                loop_env.insert_var(*var, v.clone());
                loop_env.insert(name.clone(), v);
                let mut sub_ctx = EvalContext {
                    env: &loop_env,
                    old_env: ctx.old_env,
                    result_val: ctx.result_val,
                    functions: ctx.functions,
                };
                let b = eval_expr(body, &mut sub_ctx)?.as_bool()?;
                if b {
                    return Ok(Value::Bool(true));
                }
                current = current.checked_add(1).ok_or(RuntimeError::Overflow)?;
            }
            Ok(Value::Bool(false))
        }
    }
}

fn eval_unop(op: UnOp, v: Value) -> Result<Value, RuntimeError> {
    match (op, v) {
        (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
        (UnOp::Neg, Value::Int(ty, n)) => {
            if !ty.is_signed() {
                // Negation of unsigned integer is out of bounds unless 0 (mathematical -n)
                if n == 0 {
                    Ok(Value::Int(ty, 0))
                } else {
                    Err(RuntimeError::Overflow)
                }
            } else {
                let res = -n;
                if ty.contains(res) {
                    Ok(Value::Int(ty, res))
                } else {
                    Err(RuntimeError::Overflow)
                }
            }
        }
        (UnOp::BitNot, Value::Int(ty, n)) => {
            let mask = if ty.bits() == 64 {
                !0u64 as u128
            } else {
                (1u128 << (ty.bits() as u32)) - 1
            };
            if ty.is_signed() {
                let un = (n as i64) as u64;
                let inv = !un;
                let sign_bit = 1u64 << ((ty.bits() as u32) - 1);
                let signed_res = if (inv & sign_bit) != 0 {
                    // Sign extend
                    let extended = inv | !mask as u64;
                    extended as i64 as i128
                } else {
                    (inv & mask as u64) as i128
                };
                Value::new_int(ty, signed_res)
            } else {
                let inv = (!(n as u128)) & mask;
                Value::new_int(ty, inv as i128)
            }
        }
        _ => Err(RuntimeError::Overflow),
    }
}

fn eval_binop(op: BinOp, l: Value, r: Value) -> Result<Value, RuntimeError> {
    match (op, l, r) {
        (BinOp::Eq, l_val, r_val) => Ok(Value::Bool(l_val == r_val)),
        (BinOp::Ne, l_val, r_val) => Ok(Value::Bool(l_val != r_val)),
        (BinOp::Lt, Value::Int(_, ln), Value::Int(_, rn)) => Ok(Value::Bool(ln < rn)),
        (BinOp::Le, Value::Int(_, ln), Value::Int(_, rn)) => Ok(Value::Bool(ln <= rn)),
        (BinOp::Gt, Value::Int(_, ln), Value::Int(_, rn)) => Ok(Value::Bool(ln > rn)),
        (BinOp::Ge, Value::Int(_, ln), Value::Int(_, rn)) => Ok(Value::Bool(ln >= rn)),

        (BinOp::Add, Value::Int(ty, ln), Value::Int(_, rn)) => {
            if mutant!("M64", true, false) {
                // Wrap on overflow instead of returning Error(Overflow)
                let bit_width = ty.bits() as u32;
                let mask = if bit_width == 128 {
                    u128::MAX
                } else {
                    (1u128 << bit_width) - 1
                };
                let sum = (ln as u128).wrapping_add(rn as u128) & mask;
                let v = if ty.is_signed() {
                    let limit = 1u128 << (bit_width - 1);
                    if sum >= limit {
                        (sum as i128) - (1i128 << bit_width)
                    } else {
                        sum as i128
                    }
                } else {
                    sum as i128
                };
                Ok(Value::Int(ty, v))
            } else {
                let res = ln.checked_add(rn).ok_or(RuntimeError::Overflow)?;
                Value::new_int(ty, res)
            }
        }
        (BinOp::Sub, Value::Int(ty, ln), Value::Int(_, rn)) => {
            let res = ln.checked_sub(rn).ok_or(RuntimeError::Overflow)?;
            Value::new_int(ty, res)
        }
        (BinOp::Mul, Value::Int(ty, ln), Value::Int(_, rn)) => {
            let res = ln.checked_mul(rn).ok_or(RuntimeError::Overflow)?;
            Value::new_int(ty, res)
        }
        (BinOp::Div, Value::Int(ty, ln), Value::Int(_, rn)) => {
            if rn == 0 {
                if mutant!("M65", true, false) {
                    return Ok(Value::Int(ty, 0));
                }
                return Err(RuntimeError::DivZero);
            }
            if ty.is_signed() && ln == ty.min() && rn == -1 {
                return Err(RuntimeError::Overflow);
            }
            let res = ln.checked_div(rn).ok_or(RuntimeError::Overflow)?;
            Value::new_int(ty, res)
        }
        (BinOp::Rem, Value::Int(ty, ln), Value::Int(_, rn)) => {
            if rn == 0 {
                return Err(RuntimeError::DivZero);
            }
            if ty.is_signed() && ln == ty.min() && rn == -1 {
                return Err(RuntimeError::Overflow);
            }
            let res = ln.checked_rem(rn).ok_or(RuntimeError::Overflow)?;
            Value::new_int(ty, res)
        }
        (BinOp::BitAnd, Value::Int(ty, ln), Value::Int(_, rn)) => Value::new_int(ty, ln & rn),
        (BinOp::BitOr, Value::Int(ty, ln), Value::Int(_, rn)) => Value::new_int(ty, ln | rn),
        (BinOp::BitXor, Value::Int(ty, ln), Value::Int(_, rn)) => Value::new_int(ty, ln ^ rn),
        (BinOp::Shl, Value::Int(ty, ln), Value::Int(_, rn)) => {
            if rn < 0 || rn >= (ty.bits() as i128) {
                return Err(RuntimeError::ShiftRange);
            }
            let res = ln.checked_shl(rn as u32).ok_or(RuntimeError::Overflow)?;
            Value::new_int(ty, res)
        }
        (BinOp::Shr, Value::Int(ty, ln), Value::Int(_, rn)) => {
            if rn < 0 || rn >= (ty.bits() as i128) {
                return Err(RuntimeError::ShiftRange);
            }
            let res = if ty.is_signed() {
                ln >> (rn as u32)
            } else {
                ((ln as u128) >> (rn as u32)) as i128
            };
            Value::new_int(ty, res)
        }
        _ => Err(RuntimeError::Overflow),
    }
}

fn eval_cast(val: Value, target_ty: &Type) -> Result<Value, RuntimeError> {
    match (val, target_ty) {
        (Value::Int(_, n), Type::Int(target_ity)) => {
            if target_ity.contains(n) {
                Ok(Value::Int(*target_ity, n))
            } else {
                Err(RuntimeError::Overflow)
            }
        }
        _ => Err(RuntimeError::Overflow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_core::{IntTy, Span};

    fn dummy_span() -> Span {
        Span::new(0, 0)
    }

    #[test]
    fn arithmetic_overflow_and_div_zero() {
        let dummy = dummy_span();
        let e = Env::new();
        let fns = vec![];
        let mut ctx = EvalContext {
            env: &e,
            old_env: None,
            result_val: None,
            functions: &fns,
        };

        // 255u8 + 1u8 -> Overflow
        let add_overflow = Expr {
            kind: ExprKind::Binary(
                BinOp::Add,
                Box::new(Expr {
                    kind: ExprKind::IntLit(255),
                    ty: Type::Int(IntTy::U8),
                    span: dummy,
                }),
                Box::new(Expr {
                    kind: ExprKind::IntLit(1),
                    ty: Type::Int(IntTy::U8),
                    span: dummy,
                }),
            ),
            ty: Type::Int(IntTy::U8),
            span: dummy,
        };
        assert_eq!(
            eval_expr(&add_overflow, &mut ctx),
            Err(RuntimeError::Overflow)
        );

        // 5 / 0 -> DivZero
        let div_zero = Expr {
            kind: ExprKind::Binary(
                BinOp::Div,
                Box::new(Expr {
                    kind: ExprKind::IntLit(5),
                    ty: Type::Int(IntTy::I32),
                    span: dummy,
                }),
                Box::new(Expr {
                    kind: ExprKind::IntLit(0),
                    ty: Type::Int(IntTy::I32),
                    span: dummy,
                }),
            ),
            ty: Type::Int(IntTy::I32),
            span: dummy,
        };
        assert_eq!(eval_expr(&div_zero, &mut ctx), Err(RuntimeError::DivZero));

        // i8::MIN / -1 -> Overflow
        let min_div_neg1 = Expr {
            kind: ExprKind::Binary(
                BinOp::Div,
                Box::new(Expr {
                    kind: ExprKind::IntLit(-128),
                    ty: Type::Int(IntTy::I8),
                    span: dummy,
                }),
                Box::new(Expr {
                    kind: ExprKind::IntLit(-1),
                    ty: Type::Int(IntTy::I8),
                    span: dummy,
                }),
            ),
            ty: Type::Int(IntTy::I8),
            span: dummy,
        };
        assert_eq!(
            eval_expr(&min_div_neg1, &mut ctx),
            Err(RuntimeError::Overflow)
        );
    }

    #[test]
    fn shift_range_error() {
        let dummy = dummy_span();
        let e = Env::new();
        let fns = vec![];
        let mut ctx = EvalContext {
            env: &e,
            old_env: None,
            result_val: None,
            functions: &fns,
        };

        // 1u8 << 8 -> ShiftRange
        let bad_shift = Expr {
            kind: ExprKind::Binary(
                BinOp::Shl,
                Box::new(Expr {
                    kind: ExprKind::IntLit(1),
                    ty: Type::Int(IntTy::U8),
                    span: dummy,
                }),
                Box::new(Expr {
                    kind: ExprKind::IntLit(8),
                    ty: Type::Int(IntTy::U8),
                    span: dummy,
                }),
            ),
            ty: Type::Int(IntTy::U8),
            span: dummy,
        };
        assert_eq!(
            eval_expr(&bad_shift, &mut ctx),
            Err(RuntimeError::ShiftRange)
        );
    }

    #[test]
    fn internal_lookup_failure_is_not_confirming() {
        // M71 maps a "callee not found" internal error to AssertFail (a
        // confirming trap). Correct: Internal, which never confirms.
        let dummy = dummy_span();
        let e = Env::new();
        let fns = vec![];
        let mut ctx = EvalContext {
            env: &e,
            old_env: None,
            result_val: None,
            functions: &fns,
        };
        let call_unknown = Expr {
            kind: ExprKind::Call("does_not_exist".to_string(), vec![]),
            ty: Type::Int(IntTy::U8),
            span: dummy,
        };
        let res = eval_expr(&call_unknown, &mut ctx);
        assert!(
            matches!(res, Err(RuntimeError::Internal(_))),
            "expected Internal for unknown callee, got {:?}",
            res
        );
    }

    #[test]
    fn test_killer_m106_bounds_off_by_one() {
        let dummy = dummy_span();
        let mut e = Env::new();
        let val_10 = match Value::new_int(IntTy::U8, 10) {
            Ok(v) => v,
            Err(_) => return,
        };
        let arr = Value::Array(vec![val_10.clone()]); // len 1
        e.insert("a".to_string(), arr);
        let fns = vec![];
        // a[1] is out of bounds for an array of len 1!
        let idx_expr = Expr {
            kind: ExprKind::Index(
                Box::new(Expr {
                    kind: ExprKind::Var(VarId(0)),
                    ty: Type::Array(Box::new(Type::Int(IntTy::U8)), 1),
                    span: dummy,
                }),
                Box::new(Expr {
                    kind: ExprKind::IntLit(1),
                    ty: Type::Int(IntTy::U64),
                    span: dummy,
                }),
            ),
            ty: Type::Int(IntTy::U8),
            span: dummy,
        };
        let mut vt_env = Env::new();
        vt_env.insert_var(VarId(0), Value::Array(vec![val_10]));
        let mut ctx_vt = EvalContext {
            env: &vt_env,
            old_env: None,
            result_val: None,
            functions: &fns,
        };
        let res = eval_expr(&idx_expr, &mut ctx_vt);
        assert_eq!(
            res,
            Err(RuntimeError::OutOfBounds),
            "a[1] must fail bounds check for len 1"
        );
    }
}
