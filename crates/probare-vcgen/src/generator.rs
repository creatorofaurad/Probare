//! Weakest-precondition generator and obligation extraction (spec section 4.3).

use probare_core::{mutant, Span};
use probare_ir::{safe_index, Formula, Sort, Term};
use probare_sema::{ExprKind, FnDecl, LValue, Param, Stmt, Type, VarId, VarTable};

use crate::error::VcError;
use crate::expr::{
    expr_to_formula, expr_to_term, extend_to_64, safe_expr, type_to_sort, var_symbol, TypeExt,
};
use crate::obligation::{Obligation, ObligationId};

/// Internal representation of a check before finalizing into an Obligation.
#[derive(Clone, Debug)]
pub struct LabeledCheck {
    /// Originating rule name.
    pub label: String,
    /// Source span.
    pub span: Span,
    /// Hypotheses leading to this check.
    pub hypotheses: Vec<Formula>,
    /// Goal formula to be established.
    pub goal: Formula,
}

impl LabeledCheck {
    /// Substitutes a term variable in all hypotheses and the goal.
    pub fn substitute(&mut self, target: &str, repl: &Term) {
        for h in &mut self.hypotheses {
            *h = h.substitute(target, repl);
        }
        self.goal = self.goal.substitute(target, repl);
    }
}

/// Computes the function precondition `Pre_f = AND over requires R of (safe(R) AND R)`.
pub fn compute_pre_f(func: &FnDecl) -> Vec<Formula> {
    let mut conjuncts = Vec::new();
    for req in &func.requires {
        conjuncts.push(safe_expr(req, &func.var_table, &func.params));
        conjuncts.push(expr_to_formula(req, &func.var_table, &func.params));
    }
    conjuncts
}

/// Computes the function postcondition `Post_f(result) = AND over ensures E of (safe(E) AND E)`.
pub fn compute_post_f(func: &FnDecl) -> Vec<(Span, Formula, Formula)> {
    let mut list = Vec::new();
    for ens in &func.ensures {
        let s = safe_expr(ens, &func.var_table, &func.params);
        let e = expr_to_formula(ens, &func.var_table, &func.params);
        list.push((ens.span, s, e));
    }
    list
}

/// Identifies all variables declared outside `body` that are modified in `body`.
pub fn find_modified_outer_vars(
    body: &[Stmt],
    params: &[Param],
    var_table: &VarTable,
) -> Vec<(String, Sort)> {
    let mut modified = std::collections::HashSet::new();
    let mut declared_inside = std::collections::HashSet::new();

    fn scan_stmts(
        stmts: &[Stmt],
        declared_inside: &mut std::collections::HashSet<VarId>,
        modified: &mut std::collections::HashSet<VarId>,
    ) {
        for s in stmts {
            match s {
                Stmt::Let { var, .. } => {
                    declared_inside.insert(*var);
                }
                Stmt::Assign { lhs, .. } => match lhs {
                    LValue::Var(var, _) | LValue::Index(var, _, _) => {
                        if !declared_inside.contains(var) {
                            modified.insert(*var);
                        }
                    }
                },
                Stmt::If {
                    then_block,
                    else_block,
                    ..
                } => {
                    scan_stmts(then_block, declared_inside, modified);
                    scan_stmts(else_block, declared_inside, modified);
                }
                Stmt::While { body, .. } => {
                    if !mutant!("M43", true, false) && !mutant!("M87", true, false) {
                        scan_stmts(body, declared_inside, modified);
                    }
                }
                _ => {}
            }
        }
    }

    scan_stmts(body, &mut declared_inside, &mut modified);

    let mut result = Vec::new();
    for var in modified {
        let name = var_symbol(var, params, var_table);
        let ty = if let Some(p) = params.iter().find(|p| p.var == var) {
            &p.ty
        } else if let Some(info) = var_table.get(var) {
            &info.ty
        } else {
            continue;
        };
        result.push((name, type_to_sort(ty)));
    }
    result.sort_by(|a, b| a.0.cmp(&b.0));
    result
}

/// Context for generating weakest preconditions and obligations.
pub struct VcGenContext<'a> {
    func: &'a FnDecl,
    functions: &'a [FnDecl],
    post_f: Vec<(Span, Formula, Formula)>,
    fresh_counter: u32,
}

impl<'a> VcGenContext<'a> {
    /// Creates a new VC generation context.
    pub fn new(func: &'a FnDecl, functions: &'a [FnDecl]) -> Self {
        let post_f = compute_post_f(func);
        Self {
            func,
            functions,
            post_f,
            fresh_counter: 0,
        }
    }

    fn fresh_id(&mut self) -> u32 {
        self.fresh_counter += 1;
        self.fresh_counter
    }

    /// Recursively computes backwards wp for a list of statements.
    pub fn wp_block(
        &mut self,
        stmts: &[Stmt],
        mut current_checks: Vec<LabeledCheck>,
    ) -> Result<Vec<LabeledCheck>, VcError> {
        for stmt in stmts.iter().rev() {
            current_checks = self.wp_stmt(stmt, current_checks)?;
        }
        Ok(current_checks)
    }

    /// Computes backwards wp for a single statement.
    pub fn wp_stmt(
        &mut self,
        stmt: &Stmt,
        mut current_checks: Vec<LabeledCheck>,
    ) -> Result<Vec<LabeledCheck>, VcError> {
        match stmt {
            Stmt::Let {
                var, init, span, ..
            } => {
                let x_name = var_symbol(*var, &self.func.params, &self.func.var_table);
                if let ExprKind::Call(name, args) = &init.kind {
                    let callee = self
                        .functions
                        .iter()
                        .find(|f| f.name == *name)
                        .ok_or_else(|| VcError::UnknownFunction(name.clone()))?;

                    let fid = self.fresh_id();
                    let r_sym = mutant!(
                        "M72",
                        format!("ret_{}", name),
                        format!("ret_{}_{}", name, fid)
                    );
                    let r_sort = mutant!(
                        "M78",
                        Sort::BitVec(1),
                        type_to_sort(&init.ty)
                    );

                    // Substitute x := r in current checks
                    for check in &mut current_checks {
                        check.substitute(&x_name, &Term::Var(r_sym.clone(), r_sort.clone()));
                    }

                    // Prepend Assume_g hypotheses to current checks.
                    // L2: Simultaneous substitution via two-phase alpha-renaming to globally fresh names.
                    let mut assume_conjuncts = Vec::new();
                    let arg_terms: Vec<Term> = args
                        .iter()
                        .map(|arg| expr_to_term(arg, &self.func.var_table, &self.func.params))
                        .collect();

                    let fresh_param_names: Vec<String> = callee
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, _)| format!("__formal_{}_{}_{}", name, fid, i))
                        .collect();

                    for ens in &callee.ensures {
                        let mut f = expr_to_formula(ens, &callee.var_table, &callee.params);
                        let use_m01 = mutant!("M01", true, false);
                        let use_m05 = mutant!("M05", true, false);
                        if use_m01 {
                            // M01: Sequential substitution
                            let effective_args: Vec<Term> = if use_m05 {
                                arg_terms.iter().rev().cloned().collect()
                            } else {
                                arg_terms.clone()
                            };
                            for (p, arg_t) in callee.params.iter().zip(&effective_args) {
                                f = f.substitute(&p.name, arg_t);
                            }
                        } else {
                            // Phase 1: Rename callee formal parameters to fresh intermediate names
                            for (p, fresh_p) in callee.params.iter().zip(&fresh_param_names) {
                                let p_sort = type_to_sort(&p.ty);
                                f = f.substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort));
                            }
                            // Phase 2: Substitute fresh intermediate names with caller argument terms
                            let effective_args: Vec<Term> = if use_m05 {
                                arg_terms.iter().rev().cloned().collect()
                            } else {
                                arg_terms.clone()
                            };
                            for (fresh_p, arg_t) in fresh_param_names.iter().zip(&effective_args) {
                                f = f.substitute(fresh_p, arg_t);
                            }
                        }
                        // Substitute result := r_sym
                        f = f.substitute("result", &Term::Var(r_sym.clone(), r_sort.clone()));
                        let f = mutant!("M07", Formula::True, f);
                        assume_conjuncts.push(f);
                    }
                    let mut assume_g = Formula::and(assume_conjuncts);
                    assume_g = mutant!(
                        "M08",
                        Formula::forall(r_sym.clone(), r_sort.clone(), assume_g),
                        assume_g
                    );

                    for (i, check) in current_checks.iter_mut().enumerate() {
                        // M80: add the callee ensures assumption to only the first
                        // continuation check, not all of them.
                        if !mutant!("M80", true, false) || i == 0 {
                            check.hypotheses.push(assume_g.clone());
                        }
                    }

                    // Add Pre_g checks
                    for req in &callee.requires {
                        let mut safe_req = safe_expr(req, &callee.var_table, &callee.params);
                        let mut req_f = expr_to_formula(req, &callee.var_table, &callee.params);
                        let use_m02 = mutant!("M02", true, false);
                        let use_m03 = mutant!("M03", true, false);
                        let use_m04 = mutant!("M04", true, false);

                        let effective_args: Vec<Term> = if use_m04 {
                            arg_terms.iter().rev().cloned().collect()
                        } else {
                            arg_terms.clone()
                        };

                        if use_m02 {
                            for (p, arg_t) in callee.params.iter().zip(&effective_args) {
                                safe_req = safe_req.substitute(&p.name, arg_t);
                            }
                        } else {
                            for (p, fresh_p) in callee.params.iter().zip(&fresh_param_names) {
                                let p_sort = type_to_sort(&p.ty);
                                safe_req = safe_req
                                    .substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort));
                            }
                            for (fresh_p, arg_t) in fresh_param_names.iter().zip(&effective_args) {
                                safe_req = safe_req.substitute(fresh_p, arg_t);
                            }
                        }

                        if use_m03 {
                            for (p, arg_t) in callee.params.iter().zip(&effective_args) {
                                req_f = req_f.substitute(&p.name, arg_t);
                            }
                        } else {
                            for (p, fresh_p) in callee.params.iter().zip(&fresh_param_names) {
                                let p_sort = type_to_sort(&p.ty);
                                req_f =
                                    req_f.substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort));
                            }
                            for (fresh_p, arg_t) in fresh_param_names.iter().zip(&effective_args) {
                                req_f = req_f.substitute(fresh_p, arg_t);
                            }
                        }

                        let req_f = mutant!("M06", Formula::True, req_f);
                        // M76: assume the callee precondition instead of proving it.
                        if mutant!("M76", true, false) {
                            for check in &mut current_checks {
                                check.hypotheses.push(req_f.clone());
                            }
                            current_checks.insert(
                                0,
                                LabeledCheck {
                                    label: "call:pre".into(),
                                    span: *span,
                                    hypotheses: Vec::new(),
                                    goal: Formula::True,
                                },
                            );
                        } else {
                            current_checks.insert(
                                0,
                                LabeledCheck {
                                    label: "call:pre".into(),
                                    span: *span,
                                    hypotheses: Vec::new(),
                                    goal: req_f,
                                },
                            );
                        }
                        current_checks.insert(
                            0,
                            LabeledCheck {
                                label: "call:pre_safe".into(),
                                span: *span,
                                hypotheses: Vec::new(),
                                goal: safe_req,
                            },
                        );
                    }

                    // Add safe(args)
                    if !mutant!("M77", true, false) {
                        for arg in args.iter().rev() {
                            let s_arg = safe_expr(arg, &self.func.var_table, &self.func.params);
                            current_checks.insert(
                                0,
                                LabeledCheck {
                                    label: "call:arg_safe".into(),
                                    span: arg.span,
                                    hypotheses: Vec::new(),
                                    goal: s_arg,
                                },
                            );
                        }
                    }

                    Ok(current_checks)
                } else {
                    let init_t = expr_to_term(init, &self.func.var_table, &self.func.params);
                    let s_init = safe_expr(init, &self.func.var_table, &self.func.params);

                    for check in &mut current_checks {
                        check.substitute(&x_name, &init_t);
                    }

                    current_checks.insert(
                        0,
                        LabeledCheck {
                            label: "assign:expr_safe".into(),
                            span: init.span,
                            hypotheses: Vec::new(),
                            goal: s_init,
                        },
                    );

                    Ok(current_checks)
                }
            }
            Stmt::Assign { lhs, rhs, span: _ } => {
                let s_rhs = safe_expr(rhs, &self.func.var_table, &self.func.params);
                let rhs_t = expr_to_term(rhs, &self.func.var_table, &self.func.params);

                match lhs {
                    LValue::Var(var, _) => {
                        let orig_x_name = var_symbol(*var, &self.func.params, &self.func.var_table);
                        let x_name = mutant!("M73", format!("{}_wrong", orig_x_name), orig_x_name);
                        for check in &mut current_checks {
                            check.substitute(&x_name, &rhs_t);
                        }
                        if !mutant!("M81", true, false) {
                            current_checks.insert(
                                0,
                                LabeledCheck {
                                    label: "assign:expr_safe".into(),
                                    span: rhs.span,
                                    hypotheses: Vec::new(),
                                    goal: s_rhs,
                                },
                            );
                        }
                        Ok(current_checks)
                    }
                    LValue::Index(var, idx, lhs_span) => {
                        let a_name = var_symbol(*var, &self.func.params, &self.func.var_table);
                        let s_idx = safe_expr(idx, &self.func.var_table, &self.func.params);
                        let idx_t = expr_to_term(idx, &self.func.var_table, &self.func.params);

                        let (arr_len, elem_sort) = match self.func.var_table.get(*var) {
                            Some(info) => match &info.ty {
                                Type::Array(elem, l) => (*l as u64, type_to_sort(elem)),
                                _ => (0, Sort::BitVec(8)),
                            },
                            None => (0, Sort::BitVec(8)),
                        };

                        let arr_sort = Sort::Array(Box::new(Sort::BitVec(64)), Box::new(elem_sort));
                        let idx_w = idx.ty.bit_width();
                        let idx_signed = idx.ty.is_signed();

                        let idx_64 = extend_to_64(idx_t.clone(), idx_w, idx_signed);

                        let store_term = if mutant!("M37", true, false) {
                            Term::Var(a_name.clone(), arr_sort)
                        } else if mutant!("M82", true, false) {
                            Term::Store(
                                Box::new(Term::Var(a_name.clone(), arr_sort)),
                                Box::new(rhs_t.clone()),
                                Box::new(idx_64.clone()),
                            )
                        } else {
                            Term::Store(
                                Box::new(Term::Var(a_name.clone(), arr_sort)),
                                Box::new(idx_64),
                                Box::new(rhs_t),
                            )
                        };

                        for check in &mut current_checks {
                            check.substitute(&a_name, &store_term);
                        }

                        let bounds_goal = mutant!(
                            "M21",
                            Formula::True,
                            safe_index(idx_t, arr_len, idx_signed, idx_w)
                        );

                        current_checks.insert(
                            0,
                            LabeledCheck {
                                label: "assign:index_bounds".into(),
                                span: *lhs_span,
                                hypotheses: Vec::new(),
                                goal: bounds_goal,
                            },
                        );
                        if !mutant!("M81", true, false) {
                            current_checks.insert(
                                0,
                                LabeledCheck {
                                    label: "assign:rhs_safe".into(),
                                    span: rhs.span,
                                    hypotheses: Vec::new(),
                                    goal: s_rhs,
                                },
                            );
                        }
                        current_checks.insert(
                            0,
                            LabeledCheck {
                                label: "assign:index_safe".into(),
                                span: idx.span,
                                hypotheses: Vec::new(),
                                goal: s_idx,
                            },
                        );

                        Ok(current_checks)
                    }
                }
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                span: _,
            } => {
                let s_cond = safe_expr(cond, &self.func.var_table, &self.func.params);
                let f_cond = expr_to_formula(cond, &self.func.var_table, &self.func.params);
                let not_f_cond = Formula::negate(f_cond.clone());

                let (then_cond, else_cond) = if mutant!("M19", true, false) {
                    (not_f_cond.clone(), f_cond.clone())
                } else {
                    (f_cond.clone(), not_f_cond.clone())
                };

                let mut then_checks = self.wp_block(then_block, current_checks.clone())?;
                if !mutant!("M84", true, false) {
                    for check in &mut then_checks {
                        check.hypotheses.insert(0, then_cond.clone());
                    }
                }

                let else_checks = if mutant!("M20", true, false) {
                    Vec::new()
                } else {
                    let mut checks = self.wp_block(else_block, current_checks)?;
                    for check in &mut checks {
                        check.hypotheses.insert(0, else_cond.clone());
                    }
                    checks
                };

                let mut result = Vec::new();
                if !mutant!("M83", true, false) {
                    result.push(LabeledCheck {
                        label: "if:cond_safe".into(),
                        span: cond.span,
                        hypotheses: Vec::new(),
                        goal: s_cond,
                    });
                }
                result.extend(then_checks);
                result.extend(else_checks);

                Ok(result)
            }
            Stmt::Assert { cond, span } => {
                let s_cond = safe_expr(cond, &self.func.var_table, &self.func.params);
                let f_cond = expr_to_formula(cond, &self.func.var_table, &self.func.params);

                // Subsequent checks assume f_cond
                if !mutant!("M39", true, false) {
                    for check in &mut current_checks {
                        check.hypotheses.insert(0, f_cond.clone());
                    }
                }

                let assert_goal = mutant!("M38", Formula::negate(f_cond.clone()), f_cond);
                current_checks.insert(
                    0,
                    LabeledCheck {
                        label: "assert:cond".into(),
                        span: *span,
                        hypotheses: Vec::new(),
                        goal: assert_goal,
                    },
                );
                current_checks.insert(
                    0,
                    LabeledCheck {
                        label: "assert:safe".into(),
                        span: *span,
                        hypotheses: Vec::new(),
                        goal: s_cond,
                    },
                );

                Ok(current_checks)
            }
            Stmt::Return { val, span: _ } => {
                // Return ignores previous current_checks per spec 4.3.2
                let mut return_checks = Vec::new();

                match val {
                    Some(e) => {
                        let s_e = safe_expr(e, &self.func.var_table, &self.func.params);
                        let t_e = expr_to_term(e, &self.func.var_table, &self.func.params);

                        return_checks.push(LabeledCheck {
                            label: "return:expr_safe".into(),
                            span: e.span,
                            hypotheses: Vec::new(),
                            goal: s_e,
                        });

                        for (ens_span, s_ens, f_ens) in &self.post_f {
                            let s_subst = if mutant!("M74", true, false) {
                                s_ens.clone()
                            } else {
                                s_ens.substitute("result", &t_e)
                            };
                            let f_subst = if mutant!("M74", true, false) {
                                f_ens.clone()
                            } else {
                                f_ens.substitute("result", &t_e)
                            };

                            return_checks.push(LabeledCheck {
                                label: "ensures:safe".into(),
                                span: *ens_span,
                                hypotheses: Vec::new(),
                                goal: s_subst,
                            });
                            return_checks.push(LabeledCheck {
                                label: "ensures:post".into(),
                                span: *ens_span,
                                hypotheses: Vec::new(),
                                goal: f_subst,
                            });
                        }
                    }
                    None => {
                        for (ens_span, s_ens, f_ens) in &self.post_f {
                            return_checks.push(LabeledCheck {
                                label: "ensures:safe".into(),
                                span: *ens_span,
                                hypotheses: Vec::new(),
                                goal: s_ens.clone(),
                            });
                            return_checks.push(LabeledCheck {
                                label: "ensures:post".into(),
                                span: *ens_span,
                                hypotheses: Vec::new(),
                                goal: f_ens.clone(),
                            });
                        }
                    }
                }

                Ok(return_checks)
            }
            Stmt::Call { name, args, span } => {
                let callee = self
                    .functions
                    .iter()
                    .find(|f| f.name == *name)
                    .ok_or_else(|| VcError::UnknownFunction(name.clone()))?;

                let fid = self.fresh_id();
                let arg_terms: Vec<Term> = args
                    .iter()
                    .map(|arg| expr_to_term(arg, &self.func.var_table, &self.func.params))
                    .collect();

                let fresh_param_names: Vec<String> = callee
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("__formal_{}_{}_{}", name, fid, i))
                    .collect();

                // Assume_g
                let mut assume_conjuncts = Vec::new();
                for ens in &callee.ensures {
                    let mut f = expr_to_formula(ens, &callee.var_table, &callee.params);
                    // Phase 1: Rename callee formal parameters to fresh intermediate names
                    for (p, fresh_p) in callee.params.iter().zip(&fresh_param_names) {
                        let p_sort = type_to_sort(&p.ty);
                        f = f.substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort));
                    }
                    // Phase 2: Substitute fresh intermediate names with caller argument terms
                    for (fresh_p, arg_t) in fresh_param_names.iter().zip(&arg_terms) {
                        f = f.substitute(fresh_p, arg_t);
                    }
                    assume_conjuncts.push(f);
                }
                let assume_g = Formula::and(assume_conjuncts);

                for check in &mut current_checks {
                    check.hypotheses.push(assume_g.clone());
                }

                // Pre_g checks
                for req in &callee.requires {
                    let mut safe_req = safe_expr(req, &callee.var_table, &callee.params);
                    let mut req_f = expr_to_formula(req, &callee.var_table, &callee.params);
                    // Phase 1: Rename callee formal parameters to fresh intermediate names
                    for (p, fresh_p) in callee.params.iter().zip(&fresh_param_names) {
                        let p_sort = type_to_sort(&p.ty);
                        safe_req = safe_req
                            .substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort.clone()));
                        req_f = req_f.substitute(&p.name, &Term::Var(fresh_p.clone(), p_sort));
                    }
                    // Phase 2: Substitute fresh intermediate names with caller argument terms
                    for (fresh_p, arg_t) in fresh_param_names.iter().zip(&arg_terms) {
                        safe_req = safe_req.substitute(fresh_p, arg_t);
                        req_f = req_f.substitute(fresh_p, arg_t);
                    }
                    current_checks.insert(
                        0,
                        LabeledCheck {
                            label: "call:pre".into(),
                            span: *span,
                            hypotheses: Vec::new(),
                            goal: req_f,
                        },
                    );
                    current_checks.insert(
                        0,
                        LabeledCheck {
                            label: "call:pre_safe".into(),
                            span: *span,
                            hypotheses: Vec::new(),
                            goal: safe_req,
                        },
                    );
                }

                // Safe args
                for arg in args.iter().rev() {
                    let s_arg = safe_expr(arg, &self.func.var_table, &self.func.params);
                    current_checks.insert(
                        0,
                        LabeledCheck {
                            label: "call:arg_safe".into(),
                            span: arg.span,
                            hypotheses: Vec::new(),
                            goal: s_arg,
                        },
                    );
                }

                Ok(current_checks)
            }
            Stmt::While {
                cond,
                invariants,
                decreases,
                body,
                span,
            } => {
                let m_vars = if mutant!("M17", true, false) {
                    Vec::new()
                } else {
                    find_modified_outer_vars(body, &self.func.params, &self.func.var_table)
                };

                let mut inv_conjuncts = Vec::new();
                let mut loop_checks = Vec::new();

                // 1. Entry obligations: Inv at entry
                for inv in invariants {
                    let s_inv = safe_expr(inv, &self.func.var_table, &self.func.params);
                    let f_inv = expr_to_formula(inv, &self.func.var_table, &self.func.params);
                    inv_conjuncts.push(s_inv.clone());
                    inv_conjuncts.push(f_inv.clone());

                    loop_checks.push(LabeledCheck {
                        label: "loop:inv_safe_entry".into(),
                        span: inv.span,
                        hypotheses: Vec::new(),
                        goal: s_inv,
                    });
                    let f_inv = mutant!("M09", Formula::negate(f_inv.clone()), f_inv);
                    let f_inv = mutant!("M10", Formula::True, f_inv);
                    loop_checks.push(LabeledCheck {
                        label: "loop:inv_entry".into(),
                        span: inv.span,
                        hypotheses: Vec::new(),
                        goal: f_inv,
                    });
                }
                let inv_formula = Formula::and(inv_conjuncts);

                // 2. Well-formed obligations: forall M. Inv => safe(c) AND safe(V) AND 0 <= V
                let s_cond = safe_expr(cond, &self.func.var_table, &self.func.params);
                let f_cond = expr_to_formula(cond, &self.func.var_table, &self.func.params);
                let not_f_cond = Formula::negate(f_cond.clone());

                let s_dec = safe_expr(decreases, &self.func.var_table, &self.func.params);
                let t_dec = expr_to_term(decreases, &self.func.var_table, &self.func.params);

                let is_signed = decreases.ty.is_signed();
                let dec_w = decreases.ty.bit_width();
                let dec_nonneg = if is_signed {
                    Formula::BvSGe(Box::new(t_dec.clone()), Box::new(Term::bv_lit(0, dec_w)))
                } else {
                    Formula::BvUGe(Box::new(t_dec.clone()), Box::new(Term::bv_lit(0, dec_w)))
                };
                let dec_nonneg = mutant!("M12", Formula::True, dec_nonneg);

                // Helper to wrap formula with forall M
                let quantify_m = |mut f: Formula| -> Formula {
                    for (name, sort) in m_vars.iter().rev() {
                        f = Formula::forall(name.clone(), sort.clone(), f);
                    }
                    f
                };

                loop_checks.push(LabeledCheck {
                    label: "loop:cond_safe".into(),
                    span: cond.span,
                    hypotheses: Vec::new(),
                    goal: quantify_m(Formula::implies(inv_formula.clone(), s_cond)),
                });
                loop_checks.push(LabeledCheck {
                    label: "loop:dec_safe".into(),
                    span: decreases.span,
                    hypotheses: Vec::new(),
                    goal: quantify_m(Formula::implies(inv_formula.clone(), s_dec.clone())),
                });
                loop_checks.push(LabeledCheck {
                    label: "loop:dec_nonneg".into(),
                    span: decreases.span,
                    hypotheses: Vec::new(),
                    goal: quantify_m(Formula::implies(inv_formula.clone(), dec_nonneg.clone())),
                });

                // 3. Preserve and decrease obligation:
                // forall M, v0. (Inv AND c AND V = v0) => wp(B, Inv AND safe(V) AND 0 <= V AND V < v0)
                let fid = self.fresh_id();
                let v0_name = format!("v0_{}", fid);
                let v0_sort = type_to_sort(&decreases.ty);
                let v0_term = Term::Var(v0_name.clone(), v0_sort.clone());

                let dec_decrease = if mutant!("M14", true, false) {
                    if is_signed {
                        Formula::BvSLe(Box::new(t_dec.clone()), Box::new(v0_term.clone()))
                    } else {
                        Formula::BvULe(Box::new(t_dec.clone()), Box::new(v0_term.clone()))
                    }
                } else if is_signed {
                    Formula::BvSLt(Box::new(t_dec.clone()), Box::new(v0_term.clone()))
                } else {
                    Formula::BvULt(Box::new(t_dec.clone()), Box::new(v0_term.clone()))
                };
                let dec_decrease = mutant!("M13", Formula::True, dec_decrease);

                let inv_preserved = mutant!("M11", Formula::True, inv_formula.clone());
                let loop_post_conjuncts = vec![inv_preserved, s_dec, dec_nonneg, dec_decrease];
                let loop_target = Formula::and(loop_post_conjuncts);

                let preserve_target_check = LabeledCheck {
                    label: "loop:preserve_and_decrease".into(),
                    span: *span,
                    hypotheses: Vec::new(),
                    goal: loop_target,
                };

                let b_checks = self.wp_block(body, vec![preserve_target_check])?;

                let v_eq_v0 = Formula::eq(t_dec, v0_term);
                let inv_assumed = mutant!("M85", Formula::True, inv_formula.clone());
                let cond_assumed = mutant!("M86", Formula::True, f_cond);
                let preserve_pre = Formula::and(vec![inv_assumed, cond_assumed, v_eq_v0]);

                for b_check in b_checks {
                    let mut goal = Formula::implies(
                        preserve_pre.clone(),
                        Formula::implies(Formula::and(b_check.hypotheses), b_check.goal),
                    );
                    goal = Formula::forall(v0_name.clone(), v0_sort.clone(), goal);
                    goal = quantify_m(goal);

                    loop_checks.push(LabeledCheck {
                        label: b_check.label,
                        span: b_check.span,
                        hypotheses: Vec::new(),
                        goal,
                    });
                }

                // 4. Exit obligation:
                // forall M. (Inv AND not c) => Q
                let exit_inv = mutant!("M15", Formula::True, inv_formula);
                let exit_not_c = mutant!("M16", Formula::True, not_f_cond);
                let exit_hyp = Formula::and(vec![exit_inv, exit_not_c]);
                for q_check in current_checks {
                    let goal = quantify_m(Formula::implies(
                        exit_hyp.clone(),
                        Formula::implies(Formula::and(q_check.hypotheses), q_check.goal),
                    ));
                    loop_checks.push(LabeledCheck {
                        label: q_check.label,
                        span: q_check.span,
                        hypotheses: Vec::new(),
                        goal,
                    });
                }

                Ok(loop_checks)
            }
        }
    }
}

/// Generates all verification obligations for a function (spec section 4.3).
pub fn generate_vc(func: &FnDecl, functions: &[FnDecl]) -> Result<Vec<Obligation>, VcError> {
    let mut ctx = VcGenContext::new(func, functions);

    // Initial Q_end
    let q_end_checks = if func.ret_ty.is_none() {
        let mut checks = Vec::new();
        for (ens_span, s_ens, f_ens) in &ctx.post_f {
            checks.push(LabeledCheck {
                label: "ensures:safe".into(),
                span: *ens_span,
                hypotheses: Vec::new(),
                goal: s_ens.clone(),
            });
            checks.push(LabeledCheck {
                label: "ensures:post".into(),
                span: *ens_span,
                hypotheses: Vec::new(),
                goal: f_ens.clone(),
            });
        }
        checks
    } else {
        Vec::new()
    };

    let body_checks = ctx.wp_block(&func.body, q_end_checks)?;

    let pre_f = compute_pre_f(func);

    let mut obligations = Vec::new();
    let mut obl_id = 1u32;

    for check in body_checks {
        if check.label == "ensures:post" && mutant!("M44", true, false) {
            continue;
        }

        let mut hyps = if mutant!("M18", true, false) {
            Vec::new()
        } else {
            pre_f.clone()
        };
        hyps.extend(check.hypotheses);

        let final_goal = if mutant!("M75", true, false) {
            Formula::and(vec![check.goal, Formula::and(pre_f.clone())])
        } else {
            check.goal
        };

        let label = if mutant!("M97", obl_id == 1, false) {
            "swapped:label".to_string()
        } else {
            check.label
        };

        obligations.push(Obligation {
            id: ObligationId(obl_id),
            label,
            span: check.span,
            hypotheses: hyps,
            goal: final_goal,
        });
        obl_id += 1;
    }

    if mutant!("M96", obligations.len() > 1, false) {
        obligations.pop();
    }

    if obligations.is_empty() {
        let entry_hyps = if mutant!("M18", true, false) {
            Vec::new()
        } else {
            pre_f
        };
        obligations.push(Obligation {
            id: ObligationId(1),
            label: "safety:entry".into(),
            span: func.span,
            hypotheses: entry_hyps,
            goal: Formula::True,
        });
    }

    Ok(obligations)
}
