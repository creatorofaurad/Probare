//! Semantic analysis and type checking engine (spec section 2.3).

use crate::error::SemaError;
use crate::ir::{
    BinOp, Expr, ExprKind, FnDecl, LValue, Param, Program, Stmt, Type, UnOp, VarId, VarTable,
};
use probare_core::{IntTy, Span};
use probare_syntax::ast as syn;
use std::collections::HashMap;

/// Runs semantic analysis on source text, returning the typed IR program or a semantic error.
pub fn check_source(source: &str) -> Result<Program, SemaError> {
    let syn_program = probare_syntax::parse(source)
        .map_err(|e| SemaError::new("E0001", format!("parse error: {:?}", e), e.span()))?;
    check_program(&syn_program)
}

/// Checks an AST program and produces a typed IR Program.
pub fn check_program(prog: &syn::Program) -> Result<Program, SemaError> {
    let mut checker = Checker::new();
    let mut ir_functions = Vec::new();

    for f in &prog.fns {
        let ir_fn = checker.check_fn_decl(f)?;
        checker.checked_functions.push(ir_fn.clone());
        ir_functions.push(ir_fn);
    }

    Ok(Program {
        functions: ir_functions,
    })
}

struct Scope {
    bindings: HashMap<String, VarId>,
}

struct Checker {
    checked_functions: Vec<FnDecl>,
    var_table: VarTable,
    scopes: Vec<Scope>,
    temp_counter: usize,
    current_fn_name: String,
    current_ret_ty: Option<Type>,
    in_spec: bool,
    in_requires: bool,
    in_ensures: bool,
    in_old: bool,
}

impl Checker {
    fn new() -> Self {
        Self {
            checked_functions: Vec::new(),
            var_table: VarTable::new(),
            scopes: Vec::new(),
            temp_counter: 0,
            current_fn_name: String::new(),
            current_ret_ty: None,
            in_spec: false,
            in_requires: false,
            in_ensures: false,
            in_old: false,
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(Scope {
            bindings: HashMap::new(),
        });
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn insert_var(&mut self, name: String, ty: Type, is_mut: bool) -> VarId {
        let var_id = self.var_table.insert(name.clone(), ty, is_mut);
        if let Some(scope) = self.scopes.last_mut() {
            scope.bindings.insert(name, var_id);
        }
        var_id
    }

    fn fresh_temp(&mut self, ty: Type) -> (VarId, String) {
        let name = format!("$t{}", self.temp_counter);
        self.temp_counter += 1;
        let var_id = self.var_table.insert(name.clone(), ty, false);
        (var_id, name)
    }

    fn fresh_temp_mut(&mut self, ty: Type) -> (VarId, String) {
        let name = format!("$t{}", self.temp_counter);
        self.temp_counter += 1;
        let var_id = self.var_table.insert(name.clone(), ty, true);
        (var_id, name)
    }

    fn lookup_var(&self, name: &str) -> Option<VarId> {
        for scope in self.scopes.iter().rev() {
            if let Some(&var_id) = scope.bindings.get(name) {
                return Some(var_id);
            }
        }
        None
    }

    fn check_fn_decl(&mut self, f: &syn::FnDecl) -> Result<FnDecl, SemaError> {
        // 1. Check duplicate function name
        if !probare_core::mutant!("M68", true, false)
            && self
                .checked_functions
                .iter()
                .any(|existing| existing.name == f.name)
        {
            return Err(SemaError::new(
                "E0002",
                format!("duplicate function name: {}", f.name),
                f.span,
            ));
        }

        self.current_fn_name = f.name.clone();
        self.var_table = VarTable::new();
        self.scopes.clear();
        self.temp_counter = 0;
        self.push_scope();

        // 2. Convert return type
        let ret_ty = match &f.ret_ty {
            Some(ty) => Some(convert_type(ty, f.span)?),
            None => None,
        };
        self.current_ret_ty = ret_ty.clone();

        // 3. Process parameters
        let mut params = Vec::new();
        let mut seen_params = std::collections::HashSet::new();

        for p in &f.params {
            if !seen_params.insert(&p.name) {
                return Err(SemaError::new(
                    "E0003",
                    format!("duplicate parameter name: {}", p.name),
                    p.span,
                ));
            }
            let ty = convert_type(&p.ty, p.span)?;
            let var_id = self.insert_var(p.name.clone(), ty.clone(), false);
            params.push(Param {
                var: var_id,
                name: p.name.clone(),
                ty,
                span: p.span,
            });
        }

        // 4. Check preconditions (requires)
        self.in_spec = true;
        self.in_requires = true;
        self.in_ensures = false;
        self.in_old = false;
        let mut requires = Vec::new();
        for req in &f.requires {
            let mut hoisted = Vec::new();
            let ir_expr = self.check_spec(&req.node, req.span, None, &mut hoisted)?;
            if ir_expr.ty != Type::Bool {
                return Err(SemaError::new(
                    "E0020",
                    "requires specification must have type bool",
                    req.span,
                ));
            }
            requires.push(ir_expr);
        }
        self.in_requires = false;

        // 5. Check postconditions (ensures)
        self.in_ensures = true;
        let mut ensures = Vec::new();
        for ens in &f.ensures {
            let mut hoisted = Vec::new();
            let ir_expr = self.check_spec(&ens.node, ens.span, None, &mut hoisted)?;
            if ir_expr.ty != Type::Bool {
                return Err(SemaError::new(
                    "E0020",
                    "ensures specification must have type bool",
                    ens.span,
                ));
            }
            ensures.push(ir_expr);
        }
        self.in_ensures = false;
        self.in_spec = false;

        // 6. Check function body
        let mut body_stmts = Vec::new();
        for stmt in &f.body {
            self.check_stmt(stmt, &mut body_stmts)?;
        }

        // 7. Check definite return for non-void functions
        if ret_ty.is_some() && !block_definitely_returns(&body_stmts) {
            return Err(SemaError::new(
                "E0013",
                format!(
                    "function `{}` with return type missing return on some path",
                    f.name
                ),
                f.span,
            ));
        }

        self.pop_scope();

        Ok(FnDecl {
            name: f.name.clone(),
            params,
            ret_ty,
            requires,
            ensures,
            body: body_stmts,
            var_table: self.var_table.clone(),
            span: f.span,
        })
    }

    fn check_stmt(
        &mut self,
        stmt: &syn::Spanned<syn::Stmt>,
        out: &mut Vec<Stmt>,
    ) -> Result<(), SemaError> {
        match &stmt.node {
            syn::Stmt::Let {
                name,
                ty,
                is_mut,
                init,
            } => {
                let ir_ty = convert_type(ty, stmt.span)?;
                let mut hoisted = Vec::new();
                let ir_init = self.check_expr(&init.node, init.span, Some(&ir_ty), &mut hoisted)?;
                if ir_init.ty != ir_ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "let initializer type mismatch: expected {}, found {}",
                            ir_ty, ir_init.ty
                        ),
                        init.span,
                    ));
                }
                out.extend(hoisted);
                let var_id = self.insert_var(name.clone(), ir_ty.clone(), *is_mut);
                out.push(Stmt::Let {
                    var: var_id,
                    name: name.clone(),
                    ty: ir_ty,
                    is_mut: *is_mut,
                    init: ir_init,
                    span: stmt.span,
                });
            }
            syn::Stmt::Assign { lhs, rhs } => {
                let mut hoisted = Vec::new();
                match &lhs.node {
                    syn::LValue::Var(name) => {
                        let var_id = self.lookup_var(name).ok_or_else(|| {
                            SemaError::new(
                                "E0004",
                                format!("assignment to undeclared variable `{}`", name),
                                lhs.span,
                            )
                        })?;
                        let var_info = self.var_table.get(var_id).cloned().ok_or_else(|| {
                            SemaError::new(
                                "E0004",
                                format!("assignment to undeclared variable `{}`", name),
                                lhs.span,
                            )
                        })?;
                        if !var_info.is_mut {
                            return Err(SemaError::new(
                                "E0005",
                                format!("assignment to immutable variable `{}`", name),
                                lhs.span,
                            ));
                        }
                        let ir_rhs =
                            self.check_expr(&rhs.node, rhs.span, Some(&var_info.ty), &mut hoisted)?;
                        if ir_rhs.ty != var_info.ty {
                            return Err(SemaError::new(
                                "E0006",
                                format!(
                                    "assignment type mismatch: expected {}, found {}",
                                    var_info.ty, ir_rhs.ty
                                ),
                                rhs.span,
                            ));
                        }
                        out.extend(hoisted);
                        out.push(Stmt::Assign {
                            lhs: LValue::Var(var_id, lhs.span),
                            rhs: ir_rhs,
                            span: stmt.span,
                        });
                    }
                    syn::LValue::Index(name, idx_expr) => {
                        let var_id = self.lookup_var(name).ok_or_else(|| {
                            SemaError::new(
                                "E0004",
                                format!("assignment to undeclared array `{}`", name),
                                lhs.span,
                            )
                        })?;
                        let var_info = self.var_table.get(var_id).cloned().ok_or_else(|| {
                            SemaError::new(
                                "E0004",
                                format!("assignment to undeclared array `{}`", name),
                                lhs.span,
                            )
                        })?;
                        if !var_info.is_mut {
                            return Err(SemaError::new(
                                "E0005",
                                format!("assignment to immutable array element `{}`", name),
                                lhs.span,
                            ));
                        }
                        let elem_ty = match &var_info.ty {
                            Type::Array(elem_ty, _) => *elem_ty.clone(),
                            _ => {
                                return Err(SemaError::new(
                                    "E0018",
                                    format!("cannot index non-array variable `{}`", name),
                                    lhs.span,
                                ))
                            }
                        };
                        let ir_idx = self.check_expr(
                            &idx_expr.node,
                            idx_expr.span,
                            Some(&Type::Int(IntTy::U64)),
                            &mut hoisted,
                        )?;
                        if !matches!(ir_idx.ty, Type::Int(_)) {
                            return Err(SemaError::new(
                                "E0018",
                                "array index must be an integer",
                                idx_expr.span,
                            ));
                        }
                        let ir_rhs =
                            self.check_expr(&rhs.node, rhs.span, Some(&elem_ty), &mut hoisted)?;
                        if ir_rhs.ty != elem_ty {
                            return Err(SemaError::new(
                                "E0006",
                                format!(
                                    "array element assignment type mismatch: expected {}, found {}",
                                    elem_ty, ir_rhs.ty
                                ),
                                rhs.span,
                            ));
                        }
                        out.extend(hoisted);
                        out.push(Stmt::Assign {
                            lhs: LValue::Index(var_id, Box::new(ir_idx), lhs.span),
                            rhs: ir_rhs,
                            span: stmt.span,
                        });
                    }
                }
            }
            syn::Stmt::If {
                cond,
                then_block,
                else_block,
            } => {
                let mut hoisted = Vec::new();
                let ir_cond = self.check_expr(&cond.node, cond.span, None, &mut hoisted)?;
                if ir_cond.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0012",
                        "if condition must have type bool",
                        cond.span,
                    ));
                }
                out.extend(hoisted);

                self.push_scope();
                let mut ir_then = Vec::new();
                for s in then_block {
                    self.check_stmt(s, &mut ir_then)?;
                }
                self.pop_scope();

                let ir_else = if let Some(else_stmts) = else_block {
                    self.push_scope();
                    let mut stmts = Vec::new();
                    for s in else_stmts {
                        self.check_stmt(s, &mut stmts)?;
                    }
                    self.pop_scope();
                    Some(stmts)
                } else {
                    None
                };

                out.push(Stmt::If {
                    cond: ir_cond,
                    then_block: ir_then,
                    else_block: ir_else.unwrap_or_default(),
                    span: stmt.span,
                });
            }
            syn::Stmt::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let mut hoisted = Vec::new();
                let ir_cond = self.check_expr(&cond.node, cond.span, None, &mut hoisted)?;
                if !hoisted.is_empty() {
                    return Err(SemaError::new(
                        "E0024",
                        "function calls are not allowed in while loop conditions",
                        cond.span,
                    ));
                }
                if ir_cond.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0012",
                        "while condition must have type bool",
                        cond.span,
                    ));
                }
                out.extend(hoisted);

                self.in_spec = true;
                let mut ir_invs = Vec::new();
                for inv in invariants {
                    let mut inv_hoisted = Vec::new();
                    let ir_inv = self.check_spec(&inv.node, inv.span, None, &mut inv_hoisted)?;
                    if !inv_hoisted.is_empty() {
                        return Err(SemaError::new(
                            "E0024",
                            "function calls are not allowed in loop invariants",
                            inv.span,
                        ));
                    }
                    if ir_inv.ty != Type::Bool {
                        return Err(SemaError::new(
                            "E0020",
                            "loop invariant must have type bool",
                            inv.span,
                        ));
                    }
                    ir_invs.push(ir_inv);
                }
                self.in_spec = false;

                let mut dec_hoisted = Vec::new();
                let ir_dec =
                    self.check_expr(&decreases.node, decreases.span, None, &mut dec_hoisted)?;
                if !dec_hoisted.is_empty() {
                    return Err(SemaError::new(
                        "E0024",
                        "function calls are not allowed in loop decreases measure",
                        decreases.span,
                    ));
                }
                if !matches!(ir_dec.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0022",
                        "loop decreases measure must be an integer",
                        decreases.span,
                    ));
                }

                self.push_scope();
                let mut ir_body = Vec::new();
                for s in body {
                    self.check_stmt(s, &mut ir_body)?;
                }
                self.pop_scope();

                out.push(Stmt::While {
                    cond: ir_cond,
                    invariants: ir_invs,
                    decreases: ir_dec,
                    body: ir_body,
                    span: stmt.span,
                });
            }
            syn::Stmt::Assert(spec) => {
                self.in_spec = true;
                let mut hoisted = Vec::new();
                let ir_spec = self.check_spec(&spec.node, spec.span, None, &mut hoisted)?;
                if ir_spec.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0020",
                        "assert specification must have type bool",
                        spec.span,
                    ));
                }
                self.in_spec = false;
                out.push(Stmt::Assert {
                    cond: ir_spec,
                    span: stmt.span,
                });
            }
            syn::Stmt::Return(opt_expr) => {
                let mut hoisted = Vec::new();
                let current_ret_ty = self.current_ret_ty.clone();
                match (&current_ret_ty, opt_expr) {
                    (None, Some(expr)) => {
                        return Err(SemaError::new(
                            "E0014",
                            "void function cannot return a value",
                            expr.span,
                        ));
                    }
                    (Some(expected), None) => {
                        return Err(SemaError::new(
                            "E0014",
                            format!(
                                "non-void function must return a value of type {:?}",
                                expected
                            ),
                            stmt.span,
                        ));
                    }
                    (Some(expected), Some(expr)) => {
                        let ir_expr =
                            self.check_expr(&expr.node, expr.span, Some(expected), &mut hoisted)?;
                        if ir_expr.ty != *expected {
                            return Err(SemaError::new(
                                "E0006",
                                format!(
                                    "return type mismatch: expected {:?}, found {:?}",
                                    expected, ir_expr.ty
                                ),
                                expr.span,
                            ));
                        }
                        out.extend(hoisted);
                        out.push(Stmt::Return {
                            val: Some(ir_expr),
                            span: stmt.span,
                        });
                    }
                    (None, None) => {
                        out.push(Stmt::Return {
                            val: None,
                            span: stmt.span,
                        });
                    }
                }
            }
            syn::Stmt::Call(name, args) => {
                let callee = self
                    .checked_functions
                    .iter()
                    .find(|f| &f.name == name)
                    .cloned()
                    .ok_or_else(|| {
                        SemaError::new(
                            "E0015",
                            format!("call to undeclared or recursive function `{}`", name),
                            stmt.span,
                        )
                    })?;

                if args.len() != callee.params.len() {
                    return Err(SemaError::new(
                        "E0016",
                        format!(
                            "function `{}` expects {} arguments, found {}",
                            name,
                            callee.params.len(),
                            args.len()
                        ),
                        stmt.span,
                    ));
                }

                let mut ir_args = Vec::new();
                for (arg, param) in args.iter().zip(&callee.params) {
                    let mut hoisted = Vec::new();
                    let ir_arg =
                        self.check_expr(&arg.node, arg.span, Some(&param.ty), &mut hoisted)?;
                    if ir_arg.ty != param.ty {
                        return Err(SemaError::new(
                            "E0006",
                            format!(
                                "argument type mismatch: expected {:?}, found {:?}",
                                param.ty, ir_arg.ty
                            ),
                            arg.span,
                        ));
                    }
                    out.extend(hoisted);
                    ir_args.push(ir_arg);
                }

                out.push(Stmt::Call {
                    name: name.clone(),
                    args: ir_args,
                    span: stmt.span,
                });
            }
            syn::Stmt::Block(stmts) => {
                self.push_scope();
                for s in stmts {
                    self.check_stmt(s, out)?;
                }
                self.pop_scope();
            }
        }
        Ok(())
    }

    fn check_expr(
        &mut self,
        expr: &syn::Expr,
        span: Span,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<Expr, SemaError> {
        match expr {
            syn::Expr::Literal(lit) => self.check_literal(lit, span, expected_ty),
            syn::Expr::Var(name) => {
                let var_id = self.lookup_var(name).ok_or_else(|| {
                    SemaError::new(
                        "E0004",
                        format!("use of undeclared variable `{}`", name),
                        span,
                    )
                })?;
                let var_info = self.var_table.get(var_id).cloned().ok_or_else(|| {
                    SemaError::new(
                        "E0004",
                        format!("use of undeclared variable `{}`", name),
                        span,
                    )
                })?;
                if let Some(expected) = expected_ty {
                    if var_info.ty != *expected {
                        return Err(SemaError::new(
                            "E0006",
                            format!(
                                "variable `{}` has type {:?}, expected {:?}",
                                name, var_info.ty, expected
                            ),
                            span,
                        ));
                    }
                }
                Ok(Expr {
                    kind: ExprKind::Var(var_id),
                    ty: var_info.ty,
                    span,
                })
            }
            syn::Expr::UnOp(op, inner) => {
                // Special fit check for negative integer literals
                if *op == syn::UnOp::Neg {
                    if let syn::Expr::Literal(syn::Literal::Int(val, opt_ty)) = &inner.node {
                        let neg_val = -val;
                        let target_ity = if let Some(ity) = opt_ty {
                            if !ity.is_signed() {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ));
                            }
                            *ity
                        } else if let Some(Type::Int(ity)) = expected_ty {
                            if !ity.is_signed() {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ));
                            }
                            *ity
                        } else {
                            return Err(SemaError::new(
                                "E0007",
                                "ambiguous integer literal type",
                                span,
                            ));
                        };

                        if !target_ity.contains(neg_val) {
                            return Err(SemaError::new(
                                "E0008",
                                format!("literal `{}` does not fit type {:?}", neg_val, target_ity),
                                span,
                            ));
                        }

                        return Ok(Expr {
                            kind: ExprKind::IntLit(neg_val),
                            ty: Type::Int(target_ity),
                            span,
                        });
                    }
                }

                let (ir_op, required_inner_ty, res_ty) = match op {
                    syn::UnOp::Neg => {
                        let ir_inner =
                            self.check_expr(&inner.node, inner.span, expected_ty, hoisted)?;
                        match ir_inner.ty {
                            Type::Int(ity) if ity.is_signed() => {
                                (UnOp::Neg, ir_inner.ty.clone(), ir_inner.ty.clone())
                            }
                            Type::Int(_) => {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ))
                            }
                            _ => {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ))
                            }
                        }
                    }
                    syn::UnOp::Not => {
                        let ir_inner =
                            self.check_expr(&inner.node, inner.span, Some(&Type::Bool), hoisted)?;
                        if ir_inner.ty != Type::Bool {
                            return Err(SemaError::new("E0009", "! operator requires bool", span));
                        }
                        (UnOp::Not, Type::Bool, Type::Bool)
                    }
                    syn::UnOp::BitNot => {
                        let ir_inner =
                            self.check_expr(&inner.node, inner.span, expected_ty, hoisted)?;
                        if !matches!(ir_inner.ty, Type::Int(_)) {
                            return Err(SemaError::new(
                                "E0009",
                                "~ operator requires an integer type",
                                span,
                            ));
                        }
                        (UnOp::BitNot, ir_inner.ty.clone(), ir_inner.ty.clone())
                    }
                };

                let ir_inner =
                    self.check_expr(&inner.node, inner.span, Some(&required_inner_ty), hoisted)?;
                Ok(Expr {
                    kind: ExprKind::Unary(ir_op, Box::new(ir_inner)),
                    ty: res_ty,
                    span,
                })
            }
            syn::Expr::BinOp(op, lhs, rhs) => {
                self.check_binop(*op, lhs, rhs, span, expected_ty, hoisted)
            }
            syn::Expr::Cast(inner, target_ty) => {
                let ir_target_ty = convert_type(target_ty, span)?;
                if !matches!(ir_target_ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0011",
                        "casts are allowed between integer types only",
                        span,
                    ));
                }
                let ir_inner = self.check_expr(&inner.node, inner.span, None, hoisted)?;
                if !matches!(ir_inner.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0011",
                        "casts are allowed between integer types only",
                        span,
                    ));
                }
                Ok(Expr {
                    kind: ExprKind::Cast(Box::new(ir_inner), ir_target_ty.clone()),
                    ty: ir_target_ty,
                    span,
                })
            }
            syn::Expr::Index(arr, idx) => {
                let ir_arr = self.check_expr(&arr.node, arr.span, None, hoisted)?;
                let elem_ty = match &ir_arr.ty {
                    Type::Array(elem, _) => *elem.clone(),
                    _ => {
                        return Err(SemaError::new(
                            "E0018",
                            "cannot index non-array expression",
                            span,
                        ))
                    }
                };
                let ir_idx =
                    self.check_expr(&idx.node, idx.span, Some(&Type::Int(IntTy::U64)), hoisted)?;
                if !matches!(ir_idx.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0018",
                        "array index must be an integer",
                        idx.span,
                    ));
                }
                Ok(Expr {
                    kind: ExprKind::Index(Box::new(ir_arr), Box::new(ir_idx)),
                    ty: elem_ty,
                    span,
                })
            }
            syn::Expr::Call(name, args) => {
                let callee = self
                    .checked_functions
                    .iter()
                    .find(|f| &f.name == name)
                    .cloned()
                    .ok_or_else(|| {
                        SemaError::new(
                            "E0015",
                            format!("call to undeclared or recursive function `{}`", name),
                            span,
                        )
                    })?;

                let ret_ty = callee.ret_ty.ok_or_else(|| {
                    SemaError::new(
                        "E0017",
                        format!("void function `{}` cannot be used as an expression", name),
                        span,
                    )
                })?;

                if args.len() != callee.params.len() {
                    return Err(SemaError::new(
                        "E0016",
                        format!(
                            "function `{}` expects {} arguments, found {}",
                            name,
                            callee.params.len(),
                            args.len()
                        ),
                        span,
                    ));
                }

                let mut ir_args = Vec::new();
                for (arg, param) in args.iter().zip(&callee.params) {
                    let mut arg_hoisted = Vec::new();
                    let ir_arg =
                        self.check_expr(&arg.node, arg.span, Some(&param.ty), &mut arg_hoisted)?;
                    if ir_arg.ty != param.ty {
                        return Err(SemaError::new(
                            "E0006",
                            format!(
                                "argument type mismatch: expected {:?}, found {:?}",
                                param.ty, ir_arg.ty
                            ),
                            arg.span,
                        ));
                    }
                    hoisted.extend(arg_hoisted);
                    ir_args.push(ir_arg);
                }

                let call_expr = Expr {
                    kind: ExprKind::Call(name.clone(), ir_args),
                    ty: ret_ty.clone(),
                    span,
                };

                // Hoist the call into a fresh temporary variable!
                let (temp_var, temp_name) = self.fresh_temp(ret_ty.clone());
                hoisted.push(Stmt::Let {
                    var: temp_var,
                    name: temp_name,
                    ty: ret_ty.clone(),
                    is_mut: false,
                    init: call_expr,
                    span,
                });

                Ok(Expr {
                    kind: ExprKind::Var(temp_var),
                    ty: ret_ty,
                    span,
                })
            }
        }
    }

    fn check_binop(
        &mut self,
        op: syn::BinOp,
        lhs: &syn::Spanned<syn::Expr>,
        rhs: &syn::Spanned<syn::Expr>,
        span: Span,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<Expr, SemaError> {
        match op {
            syn::BinOp::And | syn::BinOp::Or => {
                let ir_lhs = self.check_expr(&lhs.node, lhs.span, Some(&Type::Bool), hoisted)?;
                let mut rhs_hoisted = Vec::new();
                let ir_rhs =
                    self.check_expr(&rhs.node, rhs.span, Some(&Type::Bool), &mut rhs_hoisted)?;
                if ir_lhs.ty != Type::Bool || ir_rhs.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0010",
                        "logical operators require bool operands",
                        span,
                    ));
                }
                if !rhs_hoisted.is_empty() {
                    let (t_var, t_name) = self.fresh_temp_mut(Type::Bool);
                    hoisted.push(Stmt::Let {
                        var: t_var,
                        name: t_name,
                        ty: Type::Bool,
                        is_mut: true,
                        init: ir_lhs,
                        span: lhs.span,
                    });
                    let cond_expr = if op == syn::BinOp::And {
                        Expr {
                            kind: ExprKind::Var(t_var),
                            ty: Type::Bool,
                            span: lhs.span,
                        }
                    } else {
                        Expr {
                            kind: ExprKind::Unary(
                                UnOp::Not,
                                Box::new(Expr {
                                    kind: ExprKind::Var(t_var),
                                    ty: Type::Bool,
                                    span: lhs.span,
                                }),
                            ),
                            ty: Type::Bool,
                            span: lhs.span,
                        }
                    };
                    let mut then_block = rhs_hoisted;
                    then_block.push(Stmt::Assign {
                        lhs: LValue::Var(t_var, rhs.span),
                        rhs: ir_rhs,
                        span: rhs.span,
                    });
                    hoisted.push(Stmt::If {
                        cond: cond_expr,
                        then_block,
                        else_block: Vec::new(),
                        span,
                    });
                    Ok(Expr {
                        kind: ExprKind::Var(t_var),
                        ty: Type::Bool,
                        span,
                    })
                } else {
                    let ir_op = match op {
                        syn::BinOp::And => BinOp::And,
                        syn::BinOp::Or => BinOp::Or,
                        _ => unreachable!(),
                    };
                    Ok(Expr {
                        kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                        ty: Type::Bool,
                        span,
                    })
                }
            }
            syn::BinOp::Eq | syn::BinOp::Ne => {
                let (ir_lhs, ir_rhs) = self.infer_binary_operands(lhs, rhs, None, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if matches!(ir_lhs.ty, Type::Array(..)) {
                    return Err(SemaError::new(
                        "E0010",
                        "array comparisons are not supported in v0",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Eq => BinOp::Eq,
                    syn::BinOp::Ne => BinOp::Ne,
                    _ => unreachable!(),
                };
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::BinOp::Lt | syn::BinOp::Le | syn::BinOp::Gt | syn::BinOp::Ge => {
                let (ir_lhs, ir_rhs) = self.infer_binary_operands(lhs, rhs, None, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if !matches!(ir_lhs.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0010",
                        "ordering comparisons are for integers only",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Lt => BinOp::Lt,
                    syn::BinOp::Le => BinOp::Le,
                    syn::BinOp::Gt => BinOp::Gt,
                    syn::BinOp::Ge => BinOp::Ge,
                    _ => unreachable!(),
                };
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::BinOp::Add
            | syn::BinOp::Sub
            | syn::BinOp::Mul
            | syn::BinOp::Div
            | syn::BinOp::Rem
            | syn::BinOp::BitAnd
            | syn::BinOp::BitOr
            | syn::BinOp::BitXor
            | syn::BinOp::Shl
            | syn::BinOp::Shr => {
                let (ir_lhs, ir_rhs) =
                    self.infer_binary_operands(lhs, rhs, expected_ty, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if !matches!(ir_lhs.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0010",
                        "arithmetic, bitwise and shift operators require integer operands",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Add => BinOp::Add,
                    syn::BinOp::Sub => BinOp::Sub,
                    syn::BinOp::Mul => BinOp::Mul,
                    syn::BinOp::Div => BinOp::Div,
                    syn::BinOp::Rem => BinOp::Rem,
                    syn::BinOp::BitAnd => BinOp::BitAnd,
                    syn::BinOp::BitOr => BinOp::BitOr,
                    syn::BinOp::BitXor => BinOp::BitXor,
                    syn::BinOp::Shl => BinOp::Shl,
                    syn::BinOp::Shr => BinOp::Shr,
                    _ => unreachable!(),
                };
                let res_ty = ir_lhs.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: res_ty,
                    span,
                })
            }
        }
    }

    fn infer_binary_operands(
        &mut self,
        lhs: &syn::Spanned<syn::Expr>,
        rhs: &syn::Spanned<syn::Expr>,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<(Expr, Expr), SemaError> {
        // If expected_ty is available, check both with expected_ty
        if let Some(exp) = expected_ty {
            let ir_lhs = self.check_expr(&lhs.node, lhs.span, Some(exp), hoisted)?;
            let ir_rhs = self.check_expr(&rhs.node, rhs.span, Some(exp), hoisted)?;
            return Ok((ir_lhs, ir_rhs));
        }

        // Try checking LHS without expectation
        let lhs_res = self.check_expr(&lhs.node, lhs.span, None, hoisted);
        if let Ok(ir_lhs) = lhs_res {
            let ir_rhs = self.check_expr(&rhs.node, rhs.span, Some(&ir_lhs.ty), hoisted)?;
            return Ok((ir_lhs, ir_rhs));
        }

        // If LHS failed (e.g. Ambiguous literal), try RHS first
        let ir_rhs = self.check_expr(&rhs.node, rhs.span, None, hoisted)?;
        let ir_lhs = self.check_expr(&lhs.node, lhs.span, Some(&ir_rhs.ty), hoisted)?;
        Ok((ir_lhs, ir_rhs))
    }

    fn check_literal(
        &mut self,
        lit: &syn::Literal,
        span: Span,
        expected_ty: Option<&Type>,
    ) -> Result<Expr, SemaError> {
        match lit {
            syn::Literal::Bool(b) => {
                if let Some(expected) = expected_ty {
                    if expected != &Type::Bool {
                        return Err(SemaError::new(
                            "E0006",
                            format!("expected {}, found bool", expected),
                            span,
                        ));
                    }
                }
                Ok(Expr {
                    kind: ExprKind::BoolLit(*b),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::Literal::Int(val, opt_suffix) => {
                if let Some(expected) = expected_ty {
                    if !matches!(expected, Type::Int(_)) {
                        return Err(SemaError::new(
                            "E0006",
                            format!("expected {}, found integer", expected),
                            span,
                        ));
                    }
                }

                let target_ity = if let Some(ity) = opt_suffix {
                    *ity
                } else if let Some(Type::Int(ity)) = expected_ty {
                    *ity
                } else {
                    return Err(SemaError::new(
                        "E0007",
                        "ambiguous integer literal type",
                        span,
                    ));
                };

                if let Some(expected) = expected_ty {
                    if expected != &Type::Int(target_ity) {
                        return Err(SemaError::new(
                            "E0006",
                            format!("expected {}, found {}", expected, target_ity.name()),
                            span,
                        ));
                    }
                }

                if !target_ity.contains(*val) && !probare_core::mutant!("M69", true, false) {
                    return Err(SemaError::new(
                        "E0008",
                        format!(
                            "integer literal `{}` does not fit type {}",
                            val,
                            target_ity.name()
                        ),
                        span,
                    ));
                }

                Ok(Expr {
                    kind: ExprKind::IntLit(*val),
                    ty: Type::Int(target_ity),
                    span,
                })
            }
        }
    }

    fn check_spec(
        &mut self,
        spec: &syn::Spec,
        span: Span,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<Expr, SemaError> {
        match spec {
            syn::Spec::Literal(lit) => self.check_literal(lit, span, expected_ty),
            syn::Spec::Var(name) => {
                let var_id = self.lookup_var(name).ok_or_else(|| {
                    SemaError::new(
                        "E0004",
                        format!("use of undeclared variable `{}` in specification", name),
                        span,
                    )
                })?;
                let var_info = self.var_table.get(var_id).cloned().ok_or_else(|| {
                    SemaError::new(
                        "E0004",
                        format!("use of undeclared variable `{}` in specification", name),
                        span,
                    )
                })?;
                if let Some(expected) = expected_ty {
                    if var_info.ty != *expected {
                        return Err(SemaError::new(
                            "E0006",
                            format!(
                                "variable `{}` has type {:?}, expected {:?}",
                                name, var_info.ty, expected
                            ),
                            span,
                        ));
                    }
                }
                Ok(Expr {
                    kind: ExprKind::Var(var_id),
                    ty: var_info.ty,
                    span,
                })
            }
            syn::Spec::Result => {
                if !self.in_ensures || self.in_old {
                    return Err(SemaError::new(
                        "E0019",
                        "`result` is allowed only in postconditions (ensures)",
                        span,
                    ));
                }
                let ret_ty = self.current_ret_ty.clone().ok_or_else(|| {
                    SemaError::new("E0019", "`result` cannot be used in a void function", span)
                })?;
                if let Some(expected) = expected_ty {
                    if &ret_ty != expected {
                        return Err(SemaError::new(
                            "E0006",
                            format!("`result` has type {:?}, expected {:?}", ret_ty, expected),
                            span,
                        ));
                    }
                }
                Ok(Expr {
                    kind: ExprKind::Result,
                    ty: ret_ty,
                    span,
                })
            }
            syn::Spec::Old(inner) => {
                if !self.in_ensures || self.in_old {
                    return Err(SemaError::new(
                        "E0019",
                        "`old` is allowed only in postconditions (ensures)",
                        span,
                    ));
                }
                let prev_old = self.in_old;
                self.in_old = true;
                let ir_inner = self.check_spec(&inner.node, inner.span, expected_ty, hoisted)?;
                self.in_old = prev_old;
                let ty = ir_inner.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Old(Box::new(ir_inner)),
                    ty,
                    span,
                })
            }
            syn::Spec::Implies(p, q) => {
                let ir_p = self.check_spec(&p.node, p.span, Some(&Type::Bool), hoisted)?;
                let ir_q = self.check_spec(&q.node, q.span, Some(&Type::Bool), hoisted)?;
                if ir_p.ty != Type::Bool || ir_q.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0020",
                        "implication operands must have type bool",
                        span,
                    ));
                }
                Ok(Expr {
                    kind: ExprKind::Implies(Box::new(ir_p), Box::new(ir_q)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::Spec::ForAll { var, lo, hi, body } | syn::Spec::Exists { var, lo, hi, body } => {
                let is_forall = matches!(spec, syn::Spec::ForAll { .. });
                let (ir_lo, ir_hi) = self.infer_spec_bounds(lo, hi, hoisted)?;
                if ir_lo.ty != ir_hi.ty {
                    return Err(SemaError::new(
                        "E0021",
                        format!("quantifier bounds must have the same integer type, found {:?} and {:?}", ir_lo.ty, ir_hi.ty),
                        span,
                    ));
                }
                let bound_ty = ir_lo.ty.clone();
                if !matches!(bound_ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0021",
                        "quantifier bounds must be integers",
                        span,
                    ));
                }

                self.push_scope();
                let var_id = self.insert_var(var.clone(), bound_ty, false);
                let ir_body = self.check_spec(&body.node, body.span, Some(&Type::Bool), hoisted)?;
                if ir_body.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0021",
                        "quantifier body must have type bool",
                        body.span,
                    ));
                }
                self.pop_scope();

                let kind = if is_forall {
                    ExprKind::Forall {
                        var: var_id,
                        name: var.clone(),
                        lo: Box::new(ir_lo),
                        hi: Box::new(ir_hi),
                        body: Box::new(ir_body),
                    }
                } else {
                    ExprKind::Exists {
                        var: var_id,
                        name: var.clone(),
                        lo: Box::new(ir_lo),
                        hi: Box::new(ir_hi),
                        body: Box::new(ir_body),
                    }
                };

                Ok(Expr {
                    kind,
                    ty: Type::Bool,
                    span,
                })
            }
            syn::Spec::UnOp(op, inner) => {
                if *op == syn::UnOp::Neg {
                    if let syn::Spec::Literal(syn::Literal::Int(val, opt_ty)) = &inner.node {
                        let neg_val = -val;
                        let target_ity = if let Some(ity) = opt_ty {
                            if !ity.is_signed() {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ));
                            }
                            *ity
                        } else if let Some(Type::Int(ity)) = expected_ty {
                            if !ity.is_signed() {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ));
                            }
                            *ity
                        } else {
                            return Err(SemaError::new(
                                "E0007",
                                "ambiguous integer literal type",
                                span,
                            ));
                        };

                        if !target_ity.contains(neg_val) {
                            return Err(SemaError::new(
                                "E0008",
                                format!("literal `{}` does not fit type {:?}", neg_val, target_ity),
                                span,
                            ));
                        }

                        return Ok(Expr {
                            kind: ExprKind::IntLit(neg_val),
                            ty: Type::Int(target_ity),
                            span,
                        });
                    }
                }

                let (ir_op, required_inner_ty, res_ty) = match op {
                    syn::UnOp::Neg => {
                        let ir_inner =
                            self.check_spec(&inner.node, inner.span, expected_ty, hoisted)?;
                        match ir_inner.ty {
                            Type::Int(ity) if ity.is_signed() => {
                                (UnOp::Neg, ir_inner.ty.clone(), ir_inner.ty.clone())
                            }
                            _ => {
                                return Err(SemaError::new(
                                    "E0009",
                                    "unary minus requires a signed integer type",
                                    span,
                                ))
                            }
                        }
                    }
                    syn::UnOp::Not => {
                        let ir_inner =
                            self.check_spec(&inner.node, inner.span, Some(&Type::Bool), hoisted)?;
                        if ir_inner.ty != Type::Bool {
                            return Err(SemaError::new("E0009", "! operator requires bool", span));
                        }
                        (UnOp::Not, Type::Bool, Type::Bool)
                    }
                    syn::UnOp::BitNot => {
                        let ir_inner =
                            self.check_spec(&inner.node, inner.span, expected_ty, hoisted)?;
                        if !matches!(ir_inner.ty, Type::Int(_)) {
                            return Err(SemaError::new(
                                "E0009",
                                "~ operator requires an integer type",
                                span,
                            ));
                        }
                        (UnOp::BitNot, ir_inner.ty.clone(), ir_inner.ty.clone())
                    }
                };

                let ir_inner =
                    self.check_spec(&inner.node, inner.span, Some(&required_inner_ty), hoisted)?;
                Ok(Expr {
                    kind: ExprKind::Unary(ir_op, Box::new(ir_inner)),
                    ty: res_ty,
                    span,
                })
            }
            syn::Spec::BinOp(op, lhs, rhs) => {
                self.check_spec_binop(*op, lhs, rhs, span, expected_ty, hoisted)
            }
            syn::Spec::Cast(inner, target_ty) => {
                let ir_target_ty = convert_type(target_ty, span)?;
                if !matches!(ir_target_ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0011",
                        "casts are allowed between integer types only",
                        span,
                    ));
                }
                let ir_inner = self.check_spec(&inner.node, inner.span, None, hoisted)?;
                if !matches!(ir_inner.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0011",
                        "casts are allowed between integer types only",
                        span,
                    ));
                }
                Ok(Expr {
                    kind: ExprKind::Cast(Box::new(ir_inner), ir_target_ty.clone()),
                    ty: ir_target_ty,
                    span,
                })
            }
            syn::Spec::Index(arr, idx) => {
                let ir_arr = self.check_spec(&arr.node, arr.span, None, hoisted)?;
                let elem_ty = match &ir_arr.ty {
                    Type::Array(elem, _) => *elem.clone(),
                    _ => {
                        return Err(SemaError::new(
                            "E0018",
                            "cannot index non-array specification",
                            span,
                        ))
                    }
                };
                let ir_idx =
                    self.check_spec(&idx.node, idx.span, Some(&Type::Int(IntTy::U64)), hoisted)?;
                if !matches!(ir_idx.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0018",
                        "array index must be an integer",
                        idx.span,
                    ));
                }
                Ok(Expr {
                    kind: ExprKind::Index(Box::new(ir_arr), Box::new(ir_idx)),
                    ty: elem_ty,
                    span,
                })
            }
            syn::Spec::Call(name, _) => Err(SemaError::new(
                "E0024",
                format!(
                    "function calls are not allowed in specification expressions: `{}`",
                    name
                ),
                span,
            )),
        }
    }

    fn check_spec_binop(
        &mut self,
        op: syn::BinOp,
        lhs: &syn::Spanned<syn::Spec>,
        rhs: &syn::Spanned<syn::Spec>,
        span: Span,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<Expr, SemaError> {
        match op {
            syn::BinOp::And | syn::BinOp::Or => {
                let ir_lhs = self.check_spec(&lhs.node, lhs.span, Some(&Type::Bool), hoisted)?;
                let ir_rhs = self.check_spec(&rhs.node, rhs.span, Some(&Type::Bool), hoisted)?;
                if ir_lhs.ty != Type::Bool || ir_rhs.ty != Type::Bool {
                    return Err(SemaError::new(
                        "E0010",
                        "logical operators require bool operands",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::And => BinOp::And,
                    syn::BinOp::Or => BinOp::Or,
                    _ => unreachable!(),
                };
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::BinOp::Eq | syn::BinOp::Ne => {
                let (ir_lhs, ir_rhs) = self.infer_spec_binary_operands(lhs, rhs, None, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if matches!(ir_lhs.ty, Type::Array(..)) {
                    return Err(SemaError::new(
                        "E0010",
                        "array comparisons are not supported in v0",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Eq => BinOp::Eq,
                    syn::BinOp::Ne => BinOp::Ne,
                    _ => unreachable!(),
                };
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::BinOp::Lt | syn::BinOp::Le | syn::BinOp::Gt | syn::BinOp::Ge => {
                let (ir_lhs, ir_rhs) = self.infer_spec_binary_operands(lhs, rhs, None, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if !matches!(ir_lhs.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0010",
                        "ordering comparisons are for integers only",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Lt => BinOp::Lt,
                    syn::BinOp::Le => BinOp::Le,
                    syn::BinOp::Gt => BinOp::Gt,
                    syn::BinOp::Ge => BinOp::Ge,
                    _ => unreachable!(),
                };
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: Type::Bool,
                    span,
                })
            }
            syn::BinOp::Add
            | syn::BinOp::Sub
            | syn::BinOp::Mul
            | syn::BinOp::Div
            | syn::BinOp::Rem
            | syn::BinOp::BitAnd
            | syn::BinOp::BitOr
            | syn::BinOp::BitXor
            | syn::BinOp::Shl
            | syn::BinOp::Shr => {
                let (ir_lhs, ir_rhs) =
                    self.infer_spec_binary_operands(lhs, rhs, expected_ty, hoisted)?;
                if ir_lhs.ty != ir_rhs.ty {
                    return Err(SemaError::new(
                        "E0006",
                        format!(
                            "operands must have the same type, found {:?} and {:?}",
                            ir_lhs.ty, ir_rhs.ty
                        ),
                        span,
                    ));
                }
                if !matches!(ir_lhs.ty, Type::Int(_)) {
                    return Err(SemaError::new(
                        "E0010",
                        "arithmetic, bitwise and shift operators require integer operands",
                        span,
                    ));
                }
                let ir_op = match op {
                    syn::BinOp::Add => BinOp::Add,
                    syn::BinOp::Sub => BinOp::Sub,
                    syn::BinOp::Mul => BinOp::Mul,
                    syn::BinOp::Div => BinOp::Div,
                    syn::BinOp::Rem => BinOp::Rem,
                    syn::BinOp::BitAnd => BinOp::BitAnd,
                    syn::BinOp::BitOr => BinOp::BitOr,
                    syn::BinOp::BitXor => BinOp::BitXor,
                    syn::BinOp::Shl => BinOp::Shl,
                    syn::BinOp::Shr => BinOp::Shr,
                    _ => unreachable!(),
                };
                let res_ty = ir_lhs.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(ir_op, Box::new(ir_lhs), Box::new(ir_rhs)),
                    ty: res_ty,
                    span,
                })
            }
        }
    }

    fn infer_spec_binary_operands(
        &mut self,
        lhs: &syn::Spanned<syn::Spec>,
        rhs: &syn::Spanned<syn::Spec>,
        expected_ty: Option<&Type>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<(Expr, Expr), SemaError> {
        if let Some(exp) = expected_ty {
            let ir_lhs = self.check_spec(&lhs.node, lhs.span, Some(exp), hoisted)?;
            let ir_rhs = self.check_spec(&rhs.node, rhs.span, Some(exp), hoisted)?;
            return Ok((ir_lhs, ir_rhs));
        }

        let lhs_res = self.check_spec(&lhs.node, lhs.span, None, hoisted);
        if let Ok(ir_lhs) = lhs_res {
            let ir_rhs = self.check_spec(&rhs.node, rhs.span, Some(&ir_lhs.ty), hoisted)?;
            return Ok((ir_lhs, ir_rhs));
        }

        let ir_rhs = self.check_spec(&rhs.node, rhs.span, None, hoisted)?;
        let ir_lhs = self.check_spec(&lhs.node, lhs.span, Some(&ir_rhs.ty), hoisted)?;
        Ok((ir_lhs, ir_rhs))
    }

    fn infer_spec_bounds(
        &mut self,
        lo: &syn::Spanned<syn::Spec>,
        hi: &syn::Spanned<syn::Spec>,
        hoisted: &mut Vec<Stmt>,
    ) -> Result<(Expr, Expr), SemaError> {
        let lo_res = self.check_spec(&lo.node, lo.span, None, hoisted);
        if let Ok(ir_lo) = lo_res {
            if !matches!(ir_lo.ty, Type::Int(_)) {
                return Err(SemaError::new(
                    "E0021",
                    "quantifier bounds must be integers",
                    lo.span,
                ));
            }
            let ir_hi = self.check_spec(&hi.node, hi.span, Some(&ir_lo.ty), hoisted)?;
            return Ok((ir_lo, ir_hi));
        }

        let ir_hi = self.check_spec(&hi.node, hi.span, None, hoisted)?;
        if !matches!(ir_hi.ty, Type::Int(_)) {
            return Err(SemaError::new(
                "E0021",
                "quantifier bounds must be integers",
                hi.span,
            ));
        }
        let ir_lo = self.check_spec(&lo.node, lo.span, Some(&ir_hi.ty), hoisted)?;
        Ok((ir_lo, ir_hi))
    }
}

fn convert_type(ty: &syn::Ty, span: Span) -> Result<Type, SemaError> {
    match ty {
        syn::Ty::Bool => Ok(Type::Bool),
        syn::Ty::Int(ity) => Ok(Type::Int(*ity)),
        syn::Ty::Array(elem_ty, len) => {
            if *len == 0 {
                return Err(SemaError::new(
                    "E0023",
                    "fixed array length must be greater than zero",
                    span,
                ));
            }
            let ir_elem = convert_type(elem_ty, span)?;
            if matches!(ir_elem, Type::Array(..)) {
                return Err(SemaError::new(
                    "E0023",
                    "nested array types are not supported in v0",
                    span,
                ));
            }
            Ok(Type::Array(Box::new(ir_elem), *len as usize))
        }
    }
}

fn block_definitely_returns(stmts: &[Stmt]) -> bool {
    for s in stmts {
        if stmt_definitely_returns(s) {
            return true;
        }
    }
    false
}

fn stmt_definitely_returns(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return { .. } => true,
        Stmt::If {
            then_block,
            else_block,
            ..
        } => {
            if else_block.is_empty() {
                false
            } else {
                block_definitely_returns(then_block) && block_definitely_returns(else_block)
            }
        }
        // While loops never definitely return (Ruling 5)
        Stmt::While { .. } => false,
        Stmt::Let { .. } | Stmt::Assign { .. } | Stmt::Assert { .. } | Stmt::Call { .. } => false,
    }
}
