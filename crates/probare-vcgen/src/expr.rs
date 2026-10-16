use probare_core::mutant;
use probare_ir::{
    safe_add, safe_cast, safe_div, safe_index, safe_mul, safe_neg, safe_rem, safe_shift, safe_sub,
    to_twos_complement, Formula, Sort, Term,
};
use probare_sema::{BinOp, Expr, ExprKind, Param, Type, UnOp, VarId, VarTable};

/// Helper extension trait on Type for bit-width and signedness.
pub trait TypeExt {
    /// Bit width in bits (0 for bool/array).
    fn bit_width(&self) -> u32;
    /// Whether type is a signed integer.
    fn is_signed(&self) -> bool;
}

impl TypeExt for Type {
    fn bit_width(&self) -> u32 {
        match self {
            Type::Int(ity) => ity.bits() as u32,
            _ => 0,
        }
    }

    fn is_signed(&self) -> bool {
        match self {
            Type::Int(ity) => ity.is_signed(),
            _ => false,
        }
    }
}

/// Converts a semantic `Type` to a Logic IR `Sort`.
pub fn type_to_sort(ty: &Type) -> Sort {
    match ty {
        Type::Bool => Sort::Bool,
        Type::Int(ity) => Sort::BitVec(ity.bits() as u32),
        Type::Array(elem, _) => {
            Sort::Array(Box::new(Sort::BitVec(64)), Box::new(type_to_sort(elem)))
        }
    }
}

/// Resolves the symbol name for a `VarId`.
pub fn var_symbol(var: VarId, params: &[Param], var_table: &VarTable) -> String {
    for param in params {
        if param.var == var {
            return param.name.clone();
        }
    }
    if let Some(info) = var_table.get(var) {
        format!("{}_{}", info.name, var.0)
    } else {
        format!("v{}", var.0)
    }
}

/// Zero- or sign-extends an index term to 64 bits for array operations.
pub fn extend_to_64(term: Term, width: u32, is_signed: bool) -> Term {
    match width.cmp(&64) {
        std::cmp::Ordering::Equal => term,
        std::cmp::Ordering::Less => {
            if is_signed {
                Term::SignExtend(64 - width, Box::new(term))
            } else {
                Term::ZeroExtend(64 - width, Box::new(term))
            }
        }
        std::cmp::Ordering::Greater => Term::Extract(63, 0, Box::new(term)),
    }
}

/// Lowers an `Expr` into a Logic IR `Term`.
pub fn expr_to_term(expr: &Expr, var_table: &VarTable, params: &[Param]) -> Term {
    match &expr.kind {
        ExprKind::BoolLit(b) => Term::BoolLit(*b),
        ExprKind::IntLit(v) => {
            let w = expr.ty.bit_width();
            Term::bv_lit(to_twos_complement(*v, w), w)
        }
        ExprKind::Var(var) => {
            let name = var_symbol(*var, params, var_table);
            Term::Var(name, type_to_sort(&expr.ty))
        }
        ExprKind::Unary(op, inner) => {
            let ti = expr_to_term(inner, var_table, params);
            match op {
                UnOp::Neg => Term::BVNeg(Box::new(ti)),
                UnOp::BitNot => Term::BVNot(Box::new(ti)),
                UnOp::Not => {
                    let f = expr_to_formula(expr, var_table, params);
                    Term::Ite(
                        Box::new(f),
                        Box::new(Term::BoolLit(true)),
                        Box::new(Term::BoolLit(false)),
                    )
                }
            }
        }
        ExprKind::Binary(op, lhs, rhs) => {
            let tl = expr_to_term(lhs, var_table, params);
            let tr = expr_to_term(rhs, var_table, params);
            let is_signed = lhs.ty.is_signed();
            match op {
                BinOp::Add => Term::BVAdd(Box::new(tl), Box::new(tr)),
                BinOp::Sub => Term::BVSub(Box::new(tl), Box::new(tr)),
                BinOp::Mul => Term::BVMul(Box::new(tl), Box::new(tr)),
                BinOp::Div => {
                    if is_signed {
                        Term::BVSDiv(Box::new(tl), Box::new(tr))
                    } else {
                        Term::BVUDiv(Box::new(tl), Box::new(tr))
                    }
                }
                BinOp::Rem => {
                    if is_signed {
                        Term::BVSRem(Box::new(tl), Box::new(tr))
                    } else {
                        Term::BVURem(Box::new(tl), Box::new(tr))
                    }
                }
                BinOp::BitAnd => Term::BVAnd(Box::new(tl), Box::new(tr)),
                BinOp::BitOr => Term::BVOr(Box::new(tl), Box::new(tr)),
                BinOp::BitXor => Term::BVXor(Box::new(tl), Box::new(tr)),
                BinOp::Shl => Term::BVShl(Box::new(tl), Box::new(tr)),
                BinOp::Shr => {
                    if is_signed {
                        Term::BVAshr(Box::new(tl), Box::new(tr))
                    } else {
                        Term::BVLshr(Box::new(tl), Box::new(tr))
                    }
                }
                _ => {
                    let f = expr_to_formula(expr, var_table, params);
                    Term::Ite(
                        Box::new(f),
                        Box::new(Term::BoolLit(true)),
                        Box::new(Term::BoolLit(false)),
                    )
                }
            }
        }
        ExprKind::Cast(inner, target_ty) => {
            let ti = expr_to_term(inner, var_table, params);
            let src_w = inner.ty.bit_width();
            let dst_w = target_ty.bit_width();
            let src_signed = inner.ty.is_signed();
            match dst_w.cmp(&src_w) {
                std::cmp::Ordering::Equal => ti,
                std::cmp::Ordering::Greater => {
                    if src_signed {
                        Term::SignExtend(dst_w - src_w, Box::new(ti))
                    } else {
                        Term::ZeroExtend(dst_w - src_w, Box::new(ti))
                    }
                }
                std::cmp::Ordering::Less => Term::Extract(dst_w - 1, 0, Box::new(ti)),
            }
        }
        ExprKind::Index(arr, idx) => {
            let tarr = expr_to_term(arr, var_table, params);
            let tidx = expr_to_term(idx, var_table, params);
            let tidx_64 = extend_to_64(tidx, idx.ty.bit_width(), idx.ty.is_signed());
            Term::Select(Box::new(tarr), Box::new(tidx_64))
        }
        ExprKind::Result => Term::Var("result".into(), type_to_sort(&expr.ty)),
        ExprKind::Old(inner) => expr_to_term(inner, var_table, params),
        ExprKind::Call(name, _) => Term::Var(
            format!("call_{}_{}", name, expr.span.start),
            type_to_sort(&expr.ty),
        ),
        ExprKind::Implies(_, _) | ExprKind::Forall { .. } | ExprKind::Exists { .. } => {
            let f = expr_to_formula(expr, var_table, params);
            Term::Ite(
                Box::new(f),
                Box::new(Term::BoolLit(true)),
                Box::new(Term::BoolLit(false)),
            )
        }
    }
}

/// Lowers a boolean `Expr` into a Logic IR `Formula`.
pub fn expr_to_formula(expr: &Expr, var_table: &VarTable, params: &[Param]) -> Formula {
    match &expr.kind {
        ExprKind::BoolLit(true) => Formula::True,
        ExprKind::BoolLit(false) => Formula::False,
        ExprKind::Var(var) => {
            let name = var_symbol(*var, params, var_table);
            Formula::Var(name)
        }
        ExprKind::Unary(UnOp::Not, inner) => {
            Formula::negate(expr_to_formula(inner, var_table, params))
        }
        ExprKind::Binary(BinOp::And, lhs, rhs) => Formula::and(vec![
            expr_to_formula(lhs, var_table, params),
            expr_to_formula(rhs, var_table, params),
        ]),
        ExprKind::Binary(BinOp::Or, lhs, rhs) => Formula::or(vec![
            expr_to_formula(lhs, var_table, params),
            expr_to_formula(rhs, var_table, params),
        ]),
        ExprKind::Implies(lhs, rhs) => {
            let fl = expr_to_formula(lhs, var_table, params);
            let fr = expr_to_formula(rhs, var_table, params);
            if mutant!("M89", true, false) {
                Formula::implies(fr, fl)
            } else {
                Formula::implies(fl, fr)
            }
        }
        ExprKind::Binary(BinOp::Eq, lhs, rhs) => {
            if lhs.ty == Type::Bool {
                Formula::Iff(
                    Box::new(expr_to_formula(lhs, var_table, params)),
                    Box::new(expr_to_formula(rhs, var_table, params)),
                )
            } else {
                Formula::eq(
                    expr_to_term(lhs, var_table, params),
                    expr_to_term(rhs, var_table, params),
                )
            }
        }
        ExprKind::Binary(BinOp::Ne, lhs, rhs) => {
            if lhs.ty == Type::Bool {
                Formula::negate(Formula::Iff(
                    Box::new(expr_to_formula(lhs, var_table, params)),
                    Box::new(expr_to_formula(rhs, var_table, params)),
                ))
            } else {
                Formula::negate(Formula::eq(
                    expr_to_term(lhs, var_table, params),
                    expr_to_term(rhs, var_table, params),
                ))
            }
        }
        ExprKind::Binary(BinOp::Lt, lhs, rhs) => {
            let tl = expr_to_term(lhs, var_table, params);
            let tr = expr_to_term(rhs, var_table, params);
            let is_signed = if mutant!("M42", true, false) {
                true
            } else {
                lhs.ty.is_signed()
            };
            if is_signed {
                Formula::BvSLt(Box::new(tl), Box::new(tr))
            } else {
                Formula::BvULt(Box::new(tl), Box::new(tr))
            }
        }
        ExprKind::Binary(BinOp::Le, lhs, rhs) => {
            let tl = expr_to_term(lhs, var_table, params);
            let tr = expr_to_term(rhs, var_table, params);
            let is_signed = if mutant!("M42", true, false) {
                true
            } else {
                lhs.ty.is_signed()
            };
            if is_signed {
                Formula::BvSLe(Box::new(tl), Box::new(tr))
            } else {
                Formula::BvULe(Box::new(tl), Box::new(tr))
            }
        }
        ExprKind::Binary(BinOp::Gt, lhs, rhs) => {
            let tl = expr_to_term(lhs, var_table, params);
            let tr = expr_to_term(rhs, var_table, params);
            let is_signed = if mutant!("M42", true, false) {
                true
            } else {
                lhs.ty.is_signed()
            };
            if is_signed {
                Formula::BvSGt(Box::new(tl), Box::new(tr))
            } else {
                Formula::BvUGt(Box::new(tl), Box::new(tr))
            }
        }
        ExprKind::Binary(BinOp::Ge, lhs, rhs) => {
            let tl = expr_to_term(lhs, var_table, params);
            let tr = expr_to_term(rhs, var_table, params);
            let is_signed = if mutant!("M42", true, false) {
                true
            } else {
                lhs.ty.is_signed()
            };
            if is_signed {
                Formula::BvSGe(Box::new(tl), Box::new(tr))
            } else {
                Formula::BvUGe(Box::new(tl), Box::new(tr))
            }
        }
        ExprKind::Forall {
            name, lo, hi, body, ..
        } => {
            let sort = type_to_sort(&lo.ty);
            let bound_term = Term::Var(name.clone(), sort.clone());
            let t_lo = expr_to_term(lo, var_table, params);
            let t_hi = expr_to_term(hi, var_table, params);
            let is_signed = lo.ty.is_signed();
            let lower_bound = if is_signed {
                Formula::BvSGe(Box::new(bound_term.clone()), Box::new(t_lo))
            } else {
                Formula::BvUGe(Box::new(bound_term.clone()), Box::new(t_lo))
            };
            let upper_bound = if mutant!("M90", true, false) {
                if is_signed {
                    Formula::BvSLe(Box::new(bound_term), Box::new(t_hi))
                } else {
                    Formula::BvULe(Box::new(bound_term), Box::new(t_hi))
                }
            } else if is_signed {
                Formula::BvSLt(Box::new(bound_term), Box::new(t_hi))
            } else {
                Formula::BvULt(Box::new(bound_term), Box::new(t_hi))
            };
            let range_cond = Formula::and(vec![lower_bound, upper_bound]);
            let body_f = expr_to_formula(body, var_table, params);
            Formula::forall(name.clone(), sort, Formula::implies(range_cond, body_f))
        }
        ExprKind::Exists {
            name, lo, hi, body, ..
        } => {
            let sort = type_to_sort(&lo.ty);
            let bound_term = Term::Var(name.clone(), sort.clone());
            let t_lo = expr_to_term(lo, var_table, params);
            let t_hi = expr_to_term(hi, var_table, params);
            let is_signed = lo.ty.is_signed();
            let lower_bound = if is_signed {
                Formula::BvSGe(Box::new(bound_term.clone()), Box::new(t_lo))
            } else {
                Formula::BvUGe(Box::new(bound_term.clone()), Box::new(t_lo))
            };
            let upper_bound = if is_signed {
                Formula::BvSLt(Box::new(bound_term), Box::new(t_hi))
            } else {
                Formula::BvULt(Box::new(bound_term), Box::new(t_hi))
            };
            let range_cond = Formula::and(vec![lower_bound, upper_bound]);
            let body_f = expr_to_formula(body, var_table, params);
            Formula::exists(name.clone(), sort, Formula::and(vec![range_cond, body_f]))
        }
        ExprKind::Result => Formula::Var("result".into()),
        ExprKind::Old(inner) => expr_to_formula(inner, var_table, params),
        ExprKind::Index(arr, idx) => {
            let tarr = expr_to_term(arr, var_table, params);
            let tidx = expr_to_term(idx, var_table, params);
            let tidx_64 = extend_to_64(tidx, idx.ty.bit_width(), idx.ty.is_signed());
            Formula::eq(
                Term::Select(Box::new(tarr), Box::new(tidx_64)),
                Term::BoolLit(true),
            )
        }
        ExprKind::Call(name, _) => Formula::Var(format!("call_{}_{}", name, expr.span.start)),
        _ => Formula::True,
    }
}

/// Computes the safety condition formula `safe(e)` for an expression (spec section 4.1 and 4.3.5).
pub fn safe_expr(expr: &Expr, var_table: &VarTable, params: &[Param]) -> Formula {
    match &expr.kind {
        ExprKind::BoolLit(_) | ExprKind::IntLit(_) | ExprKind::Var(_) | ExprKind::Result => {
            Formula::True
        }
        ExprKind::Old(inner) => safe_expr(inner, var_table, params),
        ExprKind::Unary(op, inner) => {
            let s_inner = safe_expr(inner, var_table, params);
            match op {
                UnOp::Neg => {
                    let ti = expr_to_term(inner, var_table, params);
                    let is_signed = inner.ty.is_signed();
                    let w = inner.ty.bit_width();
                    Formula::and(vec![s_inner, safe_neg(ti, is_signed, w)])
                }
                UnOp::Not | UnOp::BitNot => s_inner,
            }
        }
        ExprKind::Binary(op, lhs, rhs) => match op {
            BinOp::And => {
                let sl = safe_expr(lhs, var_table, params);
                let sr = safe_expr(rhs, var_table, params);
                let fl = expr_to_formula(lhs, var_table, params);
                let rhs_guard = if mutant!("M40", true, false) {
                    sr
                } else {
                    Formula::implies(fl, sr)
                };
                Formula::and(vec![sl, rhs_guard])
            }
            BinOp::Or => {
                let sl = safe_expr(lhs, var_table, params);
                let sr = safe_expr(rhs, var_table, params);
                let fl = expr_to_formula(lhs, var_table, params);
                let rhs_guard = if mutant!("M41", true, false) {
                    sr
                } else {
                    Formula::implies(Formula::negate(fl), sr)
                };
                Formula::and(vec![sl, rhs_guard])
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let sl = safe_expr(lhs, var_table, params);
                let sr = safe_expr(rhs, var_table, params);
                let tl = expr_to_term(lhs, var_table, params);
                let tr = expr_to_term(rhs, var_table, params);
                let is_signed = lhs.ty.is_signed();
                let w = lhs.ty.bit_width();
                let pred = match op {
                    BinOp::Add => safe_add(tl, tr, is_signed, w),
                    BinOp::Sub => safe_sub(tl, tr, is_signed, w),
                    BinOp::Mul => safe_mul(tl, tr, is_signed, w),
                    BinOp::Div => safe_div(tl, tr, is_signed, w),
                    BinOp::Rem => safe_rem(tl, tr, is_signed, w),
                    _ => Formula::True,
                };
                Formula::and(vec![sl, sr, pred])
            }
            BinOp::Shl | BinOp::Shr => {
                let sl = safe_expr(lhs, var_table, params);
                let sr = safe_expr(rhs, var_table, params);
                let tr = expr_to_term(rhs, var_table, params);
                let rhs_signed = rhs.ty.is_signed();
                let lhs_w = lhs.ty.bit_width();
                let pred = safe_shift(tr, rhs_signed, lhs_w);
                Formula::and(vec![sl, sr, pred])
            }
            BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor
            | BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge => Formula::and(vec![
                safe_expr(lhs, var_table, params),
                safe_expr(rhs, var_table, params),
            ]),
        },
        ExprKind::Implies(lhs, rhs) => {
            let sl = safe_expr(lhs, var_table, params);
            let sr = safe_expr(rhs, var_table, params);
            let fl = expr_to_formula(lhs, var_table, params);
            Formula::and(vec![sl, Formula::implies(fl, sr)])
        }
        ExprKind::Cast(inner, target_ty) => {
            let si = safe_expr(inner, var_table, params);
            let ti = expr_to_term(inner, var_table, params);
            let src_signed = inner.ty.is_signed();
            let src_w = inner.ty.bit_width();
            let dst_signed = target_ty.is_signed();
            let dst_w = target_ty.bit_width();
            let pred = safe_cast(ti, src_signed, src_w, dst_signed, dst_w);
            Formula::and(vec![si, pred])
        }
        ExprKind::Index(arr, idx) => {
            let s_arr = safe_expr(arr, var_table, params);
            let s_idx = safe_expr(idx, var_table, params);
            let t_idx = expr_to_term(idx, var_table, params);
            let len = match &arr.ty {
                Type::Array(_, l) => *l as u64,
                _ => 0,
            };
            let idx_signed = idx.ty.is_signed();
            let idx_w = idx.ty.bit_width();
            let pred = safe_index(t_idx, len, idx_signed, idx_w);
            Formula::and(vec![s_arr, s_idx, pred])
        }
        ExprKind::Forall {
            name, lo, hi, body, ..
        }
        | ExprKind::Exists {
            name, lo, hi, body, ..
        } => {
            let s_lo = safe_expr(lo, var_table, params);
            let s_hi = safe_expr(hi, var_table, params);
            let t_lo = expr_to_term(lo, var_table, params);
            let t_hi = expr_to_term(hi, var_table, params);
            let sort = type_to_sort(&lo.ty);
            let bound_term = Term::Var(name.clone(), sort.clone());
            let is_signed = lo.ty.is_signed();
            let lower_bound = if is_signed {
                Formula::BvSGe(Box::new(bound_term.clone()), Box::new(t_lo))
            } else {
                Formula::BvUGe(Box::new(bound_term.clone()), Box::new(t_lo))
            };
            let upper_bound = if is_signed {
                Formula::BvSLt(Box::new(bound_term), Box::new(t_hi))
            } else {
                Formula::BvULt(Box::new(bound_term), Box::new(t_hi))
            };
            let range_cond = Formula::and(vec![lower_bound, upper_bound]);
            let s_body = safe_expr(body, var_table, params);
            let quant = Formula::forall(name.clone(), sort, Formula::implies(range_cond, s_body));
            Formula::and(vec![s_lo, s_hi, quant])
        }
        ExprKind::Call(_, _) => Formula::True,
    }
}
