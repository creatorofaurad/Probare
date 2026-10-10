//! Canonical pretty-printer for Probare-core AST (spec section 2).

use crate::ast::*;

/// Pretty-prints a [`Program`] into canonical Probare source text.
pub fn print_program(prog: &Program) -> String {
    let mut out = String::new();
    for (i, f) in prog.fns.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        print_fn_decl(f, &mut out);
    }
    out
}

fn print_type(ty: &Ty, out: &mut String) {
    match ty {
        Ty::Bool => out.push_str("bool"),
        Ty::Int(ity) => out.push_str(ity.name()),
        Ty::Array(elem, n) => {
            out.push('[');
            print_type(elem, out);
            out.push_str("; ");
            out.push_str(&n.to_string());
            out.push(']');
        }
    }
}

fn print_fn_decl(f: &FnDecl, out: &mut String) {
    out.push_str("fn ");
    out.push_str(&f.name);
    out.push('(');
    for (i, p) in f.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&p.name);
        out.push_str(": ");
        print_type(&p.ty, out);
    }
    out.push(')');
    if let Some(ret) = &f.ret_ty {
        out.push_str(" -> ");
        print_type(ret, out);
    }
    out.push('\n');

    for req in &f.requires {
        out.push_str("requires ");
        print_spec(&req.node, out);
        out.push_str(";\n");
    }
    for ens in &f.ensures {
        out.push_str("ensures ");
        print_spec(&ens.node, out);
        out.push_str(";\n");
    }

    out.push_str("{\n");
    for stmt in &f.body {
        print_stmt(&stmt.node, 1, out);
    }
    out.push_str("}\n");
}

fn indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push_str("    ");
    }
}

fn print_stmt(stmt: &Stmt, lvl: usize, out: &mut String) {
    match stmt {
        Stmt::Let {
            name,
            ty,
            is_mut,
            init,
        } => {
            indent(lvl, out);
            out.push_str("let ");
            if *is_mut {
                out.push_str("mut ");
            }
            out.push_str(name);
            out.push_str(": ");
            print_type(ty, out);
            out.push_str(" = ");
            print_expr(&init.node, out);
            out.push_str(";\n");
        }
        Stmt::Assign { lhs, rhs } => {
            indent(lvl, out);
            match &lhs.node {
                LValue::Var(name) => out.push_str(name),
                LValue::Index(name, idx) => {
                    out.push_str(name);
                    out.push('[');
                    print_expr(&idx.node, out);
                    out.push(']');
                }
            }
            out.push_str(" = ");
            print_expr(&rhs.node, out);
            out.push_str(";\n");
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
        } => {
            indent(lvl, out);
            out.push_str("if ");
            print_expr(&cond.node, out);
            out.push_str(" {\n");
            for s in then_block {
                print_stmt(&s.node, lvl + 1, out);
            }
            if let Some(else_stmts) = else_block {
                indent(lvl, out);
                out.push_str("} else {\n");
                for s in else_stmts {
                    print_stmt(&s.node, lvl + 1, out);
                }
            }
            indent(lvl, out);
            out.push_str("}\n");
        }
        Stmt::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            indent(lvl, out);
            out.push_str("while ");
            print_expr(&cond.node, out);
            out.push('\n');
            for inv in invariants {
                indent(lvl + 1, out);
                out.push_str("invariant ");
                print_spec(&inv.node, out);
                out.push_str(";\n");
            }
            indent(lvl + 1, out);
            out.push_str("decreases ");
            print_expr(&decreases.node, out);
            out.push_str(";\n");
            indent(lvl, out);
            out.push_str("{\n");
            for s in body {
                print_stmt(&s.node, lvl + 1, out);
            }
            indent(lvl, out);
            out.push_str("}\n");
        }
        Stmt::Assert(spec) => {
            indent(lvl, out);
            out.push_str("assert ");
            print_spec(&spec.node, out);
            out.push_str(";\n");
        }
        Stmt::Return(val) => {
            indent(lvl, out);
            out.push_str("return");
            if let Some(e) = val {
                out.push(' ');
                print_expr(&e.node, out);
            }
            out.push_str(";\n");
        }
        Stmt::Call(name, args) => {
            indent(lvl, out);
            out.push_str(name);
            out.push('(');
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                print_expr(&arg.node, out);
            }
            out.push_str(");\n");
        }
        Stmt::Block(stmts) => {
            indent(lvl, out);
            out.push_str("{\n");
            for s in stmts {
                print_stmt(&s.node, lvl + 1, out);
            }
            indent(lvl, out);
            out.push_str("}\n");
        }
    }
}

fn expr_precedence(expr: &Expr) -> u8 {
    match expr {
        Expr::Literal(_) | Expr::Var(_) | Expr::Call(..) => 30,
        Expr::Index(..) | Expr::Cast(..) => 25,
        Expr::UnOp(..) => 20,
        Expr::BinOp(op, ..) => match op {
            BinOp::Mul | BinOp::Div | BinOp::Rem => 17,
            BinOp::Add | BinOp::Sub => 15,
            BinOp::Shl | BinOp::Shr => 13,
            BinOp::BitAnd => 11,
            BinOp::BitXor => 9,
            BinOp::BitOr => 7,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 5,
            BinOp::And => 3,
            BinOp::Or => 1,
        },
    }
}

fn print_expr(expr: &Expr, out: &mut String) {
    print_expr_with_prec(expr, 0, out);
}

fn print_expr_with_prec(expr: &Expr, parent_prec: u8, out: &mut String) {
    let my_prec = expr_precedence(expr);
    let need_paren = my_prec < parent_prec;
    if need_paren {
        out.push('(');
    }

    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Literal::Int(v, ty) => {
                out.push_str(&v.to_string());
                if let Some(t) = ty {
                    out.push_str(t.name());
                }
            }
        },
        Expr::Var(v) => out.push_str(v),
        Expr::Index(arr, idx) => {
            print_expr_with_prec(&arr.node, 25, out);
            out.push('[');
            print_expr(&idx.node, out);
            out.push(']');
        }
        Expr::Call(name, args) => {
            out.push_str(name);
            out.push('(');
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                print_expr(&arg.node, out);
            }
            out.push(')');
        }
        Expr::Cast(e, ty) => {
            print_expr_with_prec(&e.node, 25, out);
            out.push_str(" as ");
            print_type(ty, out);
        }
        Expr::UnOp(op, inner) => {
            let s = match op {
                UnOp::Neg => "-",
                UnOp::Not => "!",
                UnOp::BitNot => "~",
            };
            out.push_str(s);
            print_expr_with_prec(&inner.node, 20, out);
        }
        Expr::BinOp(op, lhs, rhs) => {
            let op_str = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Rem => "%",
                BinOp::BitAnd => "&",
                BinOp::BitOr => "|",
                BinOp::BitXor => "^",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "&&",
                BinOp::Or => "||",
            };
            // Left associative: lhs uses my_prec, rhs uses my_prec + 1
            print_expr_with_prec(&lhs.node, my_prec, out);
            out.push(' ');
            out.push_str(op_str);
            out.push(' ');
            print_expr_with_prec(&rhs.node, my_prec + 1, out);
        }
    }

    if need_paren {
        out.push(')');
    }
}

fn spec_precedence(spec: &Spec) -> u8 {
    match spec {
        Spec::Literal(_) | Spec::Var(_) | Spec::Result | Spec::Old(_) => 99,
        Spec::Index(..) | Spec::Call(..) => 99,
        Spec::Cast(..) => 21,
        Spec::UnOp(..) => 20,
        Spec::ForAll { .. } | Spec::Exists { .. } => 0,
        Spec::Implies(..) => 1,
        Spec::BinOp(op, _, _) => match op {
            BinOp::Mul | BinOp::Div | BinOp::Rem => 17,
            BinOp::Add | BinOp::Sub => 15,
            BinOp::Shl | BinOp::Shr => 13,
            BinOp::BitAnd => 11,
            BinOp::BitXor => 9,
            BinOp::BitOr => 7,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 5,
            BinOp::And => 3,
            BinOp::Or => 1,
        },
    }
}

fn print_spec(spec: &Spec, out: &mut String) {
    print_spec_with_prec(spec, 0, out);
}

fn print_spec_with_prec(spec: &Spec, parent_prec: u8, out: &mut String) {
    let my_prec = spec_precedence(spec);
    let need_paren = my_prec < parent_prec;
    if need_paren {
        out.push('(');
    }

    match spec {
        Spec::Literal(lit) => match lit {
            Literal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Literal::Int(v, ty) => {
                out.push_str(&v.to_string());
                if let Some(t) = ty {
                    out.push_str(t.name());
                }
            }
        },
        Spec::Var(v) => out.push_str(v),
        Spec::Index(arr, idx) => {
            print_spec_with_prec(&arr.node, 25, out);
            out.push('[');
            print_spec(&idx.node, out);
            out.push(']');
        }
        Spec::Call(name, args) => {
            out.push_str(name);
            out.push('(');
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                print_spec(&arg.node, out);
            }
            out.push(')');
        }
        Spec::Cast(e, ty) => {
            print_spec_with_prec(&e.node, 25, out);
            out.push_str(" as ");
            print_type(ty, out);
        }
        Spec::UnOp(op, inner) => {
            let s = match op {
                UnOp::Neg => "-",
                UnOp::Not => "!",
                UnOp::BitNot => "~",
            };
            out.push_str(s);
            print_spec_with_prec(&inner.node, 20, out);
        }
        Spec::BinOp(op, lhs, rhs) => {
            let op_str = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Rem => "%",
                BinOp::BitAnd => "&",
                BinOp::BitOr => "|",
                BinOp::BitXor => "^",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "&&",
                BinOp::Or => "||",
            };
            print_spec_with_prec(&lhs.node, my_prec, out);
            out.push(' ');
            out.push_str(op_str);
            out.push(' ');
            print_spec_with_prec(&rhs.node, my_prec + 1, out);
        }
        Spec::Result => out.push_str("result"),
        Spec::Old(e) => {
            out.push_str("old(");
            print_spec(&e.node, out);
            out.push(')');
        }
        Spec::Implies(lhs, rhs) => {
            print_spec_with_prec(&lhs.node, my_prec + 1, out); // Right assoc
            out.push_str(" ==> ");
            print_spec_with_prec(&rhs.node, my_prec, out);
        }
        Spec::ForAll { var, lo, hi, body } => {
            out.push_str("forall ");
            out.push_str(var);
            out.push_str(" in ");
            print_spec(&lo.node, out);
            out.push_str("..");
            print_spec(&hi.node, out);
            out.push_str(": ");
            print_spec(&body.node, out);
        }
        Spec::Exists { var, lo, hi, body } => {
            out.push_str("exists ");
            out.push_str(var);
            out.push_str(" in ");
            print_spec(&lo.node, out);
            out.push_str("..");
            print_spec(&hi.node, out);
            out.push_str(": ");
            print_spec(&body.node, out);
        }
    }

    if need_paren {
        out.push(')');
    }
}
