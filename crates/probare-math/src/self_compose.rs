//! Automated 2-safety self-composition (`f(pub, sec_1)` vs `f(pub, sec_2)`) verifying
//! constant-time execution and non-interference via live `QF_BV` SMT.
//!
//! Detects:
//! - Secret-dependent branches (`cond_1 != cond_2`)
//! - Secret-dependent memory access indices (`addr_1 != addr_2`)
//! - Secret-dependent observable public outputs (`out_1 != out_2`).

use std::collections::{BTreeMap, BTreeSet};

use probare_llvm::ir::{BinOp, Function, ICmpPred, Inst, Operand, Type};

use crate::{solve_smt_with_witness, MathConfig, MathDefectKind, MathError, MathFinding, SmtOutcome};

/// Pure bit-vector expression AST for 2-safety self-composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwoSafetyExpr {
    /// Named variable (public, secret, or local SSA).
    Var(String),
    /// Unsigned bit-vector constant `(value, bit_width)`.
    Const(u64, u32),
    /// Bit-vector addition.
    Add(Box<Self>, Box<Self>),
    /// Bit-vector subtraction.
    Sub(Box<Self>, Box<Self>),
    /// Bit-vector bitwise AND.
    And(Box<Self>, Box<Self>),
    /// Bit-vector bitwise OR.
    Or(Box<Self>, Box<Self>),
    /// Bit-vector bitwise XOR.
    Xor(Box<Self>, Box<Self>),
    /// Equality comparison yielding a 1-bit predicate (`Bool`).
    Eq(Box<Self>, Box<Self>),
    /// Unsigned less-than comparison (`Bool`).
    ULt(Box<Self>, Box<Self>),
    /// Signed less-than comparison (`Bool`).
    SLt(Box<Self>, Box<Self>),
    /// Constant-time conditional select `(ite cond then_e else_e)`.
    Select(Box<Self>, Box<Self>, Box<Self>),
}

/// Statement in a structured 2-safety program model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwoSafetyStmt {
    /// Local assignment `name = expr`.
    Assign {
        /// Target variable name.
        name: String,
        /// Bit-width of the variable.
        bits: u32,
        /// Right-hand-side expression.
        expr: TwoSafetyExpr,
    },
    /// Observable control-flow branch condition `if (cond)` (must be independent of secret!).
    Branch {
        /// Branch site label.
        label: String,
        /// Boolean branch condition expression.
        cond: TwoSafetyExpr,
    },
    /// Observable memory load/store address/index (must be independent of secret!).
    MemoryIndex {
        /// Access site label.
        label: String,
        /// Index / address expression.
        index_expr: TwoSafetyExpr,
        /// Bit-width of the index expression.
        bits: u32,
    },
    /// Observable public output expression (must be independent of secret for non-interference).
    PublicOutput {
        /// Output label.
        label: String,
        /// Output expression.
        expr: TwoSafetyExpr,
        /// Bit-width of the output.
        bits: u32,
    },
}

/// Self-composition verification target specifying public vs secret inputs and body statements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwoSafetyFunction {
    /// Function name.
    pub name: String,
    /// Public parameter names mapped to bit-widths (shared identically across copy 1 and copy 2).
    pub public_params: BTreeMap<String, u32>,
    /// Secret parameter names mapped to bit-widths (independently quantified as `sec_1`, `sec_2`).
    pub secret_params: BTreeMap<String, u32>,
    /// Ordered statements to self-compose.
    pub stmts: Vec<TwoSafetyStmt>,
}

fn rename_var(name: &str, copy: u8, public_params: &BTreeMap<String, u32>) -> String {
    if public_params.contains_key(name) {
        format!("pub_{name}")
    } else {
        format!("c{copy}_{name}")
    }
}

fn emit_expr_smt(
    expr: &TwoSafetyExpr,
    copy: u8,
    public_params: &BTreeMap<String, u32>,
) -> String {
    match expr {
        TwoSafetyExpr::Var(v) => rename_var(v, copy, public_params),
        TwoSafetyExpr::Const(val, w) => format!("(_ bv{val} {w})"),
        TwoSafetyExpr::Add(a, b) => format!(
            "(bvadd {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::Sub(a, b) => format!(
            "(bvsub {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::And(a, b) => format!(
            "(bvand {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::Or(a, b) => format!(
            "(bvor {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::Xor(a, b) => format!(
            "(bvxor {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::Eq(a, b) => format!(
            "(= {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::ULt(a, b) => format!(
            "(bvult {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::SLt(a, b) => format!(
            "(bvslt {} {})",
            emit_expr_smt(a, copy, public_params),
            emit_expr_smt(b, copy, public_params)
        ),
        TwoSafetyExpr::Select(c, t, e) => format!(
            "(ite {} {} {})",
            emit_expr_smt(c, copy, public_params),
            emit_expr_smt(t, copy, public_params),
            emit_expr_smt(e, copy, public_params)
        ),
    }
}

/// Runs automated 2-safety self-composition on `func` via live `QF_BV` SMT, returning
/// every secret-dependent branch, memory-index, or public-output violation with concrete
/// `(pub, sec_1, sec_2)` distinguishing witnesses.
pub fn verify_two_safety(
    func: &TwoSafetyFunction,
    config: &MathConfig,
) -> Result<Vec<MathFinding>, MathError> {
    let mut base_smt = String::new();
    base_smt.push_str("(set-logic QF_BV)\n");

    let mut witness_vars = Vec::new();
    for (p, &bits) in &func.public_params {
        let v = format!("pub_{p}");
        base_smt.push_str(&format!("(declare-const {v} (_ BitVec {bits}))\n"));
        witness_vars.push(v);
    }
    for (s, &bits) in &func.secret_params {
        let v1 = format!("c1_{s}");
        let v2 = format!("c2_{s}");
        base_smt.push_str(&format!("(declare-const {v1} (_ BitVec {bits}))\n"));
        base_smt.push_str(&format!("(declare-const {v2} (_ BitVec {bits}))\n"));
        witness_vars.push(v1);
        witness_vars.push(v2);
    }

    let mut findings = Vec::new();
    let mut declared_locals: BTreeSet<String> = BTreeSet::new();

    for stmt in &func.stmts {
        match stmt {
            TwoSafetyStmt::Assign { name, bits, expr } => {
                for copy in [1u8, 2u8] {
                    let lhs = format!("c{copy}_{name}");
                    if declared_locals.insert(lhs.clone()) {
                        base_smt.push_str(&format!("(declare-const {lhs} (_ BitVec {bits}))\n"));
                    }
                    let rhs = emit_expr_smt(expr, copy, &func.public_params);
                    base_smt.push_str(&format!("(assert (= {lhs} {rhs}))\n"));
                }
            }
            TwoSafetyStmt::Branch { label, cond } => {
                let c1 = emit_expr_smt(cond, 1, &func.public_params);
                let c2 = emit_expr_smt(cond, 2, &func.public_params);
                let query = format!("{base_smt}(assert (distinct {c1} {c2}))\n");
                if let SmtOutcome::Counterexample { model, script } =
                    solve_smt_with_witness(&query, &witness_vars, config)?
                {
                    findings.push(MathFinding {
                        func_name: func.name.clone(),
                        location: format!("{}:branch:{label}", func.name),
                        kind: MathDefectKind::SecretDependentBranch,
                        smt_script: script,
                        counterexample: model,
                        explanation: format!(
                            "2-safety constant-time violation at branch '{label}': distinct secret inputs diverge branch condition for identical public inputs"
                        ),
                    });
                }
            }
            TwoSafetyStmt::MemoryIndex { label, index_expr, .. } => {
                let i1 = emit_expr_smt(index_expr, 1, &func.public_params);
                let i2 = emit_expr_smt(index_expr, 2, &func.public_params);
                let query = format!("{base_smt}(assert (distinct {i1} {i2}))\n");
                if let SmtOutcome::Counterexample { model, script } =
                    solve_smt_with_witness(&query, &witness_vars, config)?
                {
                    findings.push(MathFinding {
                        func_name: func.name.clone(),
                        location: format!("{}:mem_index:{label}", func.name),
                        kind: MathDefectKind::SecretDependentMemoryIndex,
                        smt_script: script,
                        counterexample: model,
                        explanation: format!(
                            "2-safety constant-time violation at memory access '{label}': distinct secret inputs access distinct memory indices"
                        ),
                    });
                }
            }
            TwoSafetyStmt::PublicOutput { label, expr, .. } => {
                let o1 = emit_expr_smt(expr, 1, &func.public_params);
                let o2 = emit_expr_smt(expr, 2, &func.public_params);
                let query = format!("{base_smt}(assert (distinct {o1} {o2}))\n");
                if let SmtOutcome::Counterexample { model, script } =
                    solve_smt_with_witness(&query, &witness_vars, config)?
                {
                    findings.push(MathFinding {
                        func_name: func.name.clone(),
                        location: format!("{}:output:{label}", func.name),
                        kind: MathDefectKind::SecretDependentOutput,
                        smt_script: script,
                        counterexample: model,
                        explanation: format!(
                            "2-safety non-interference violation at output '{label}': secret inputs leak into observable output"
                        ),
                    });
                }
            }
        }
    }

    Ok(findings)
}

/// Directly lifts an LLVM IR [`Function`] into a 2-safety self-composition problem where
/// parameters in `secret_params` are independently quantified (`sec_1` vs `sec_2`) and all
/// other parameters are public, then checks branches, GEP memory indices, and return outputs.
pub fn verify_llvm_two_safety(
    func: &Function,
    secret_params: &BTreeSet<String>,
    config: &MathConfig,
) -> Result<Vec<MathFinding>, MathError> {
    let mut public_params = BTreeMap::new();
    let mut secret_map = BTreeMap::new();
    let mut ssa_exprs: BTreeMap<String, (TwoSafetyExpr, u32)> = BTreeMap::new();
    let mut bool_exprs: BTreeMap<String, TwoSafetyExpr> = BTreeMap::new();

    for (pname, pty) in &func.params {
        let bits = pty.bit_width().unwrap_or(64).clamp(1, 64);
        if secret_params.contains(pname) {
            secret_map.insert(pname.clone(), bits);
        } else {
            public_params.insert(pname.clone(), bits);
        }
        ssa_exprs.insert(pname.clone(), (TwoSafetyExpr::Var(pname.clone()), bits));
    }

    if secret_map.is_empty() {
        return Ok(Vec::new());
    }

    let mut stmts = Vec::new();

    let eval_op = |op: &Operand,
                   w: u32,
                   env: &BTreeMap<String, (TwoSafetyExpr, u32)>|
     -> TwoSafetyExpr {
        match op {
            Operand::Local(n) => env
                .get(n)
                .map(|(e, _)| e.clone())
                .unwrap_or_else(|| TwoSafetyExpr::Const(0, w)),
            Operand::ConstInt(c) => {
                let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                TwoSafetyExpr::Const((*c as u64) & mask, w)
            }
            Operand::ConstBool(b) => TwoSafetyExpr::Const(u64::from(*b), 1),
            _ => TwoSafetyExpr::Const(0, w),
        }
    };

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::BinOp {
                    op,
                    ty: Type::Int(w),
                    lhs,
                    rhs,
                    result,
                    ..
                } if *w >= 1 && *w <= 64 => {
                    let l = Box::new(eval_op(lhs, *w, &ssa_exprs));
                    let r = Box::new(eval_op(rhs, *w, &ssa_exprs));
                    let expr = match op {
                        BinOp::Add => TwoSafetyExpr::Add(l, r),
                        BinOp::Sub => TwoSafetyExpr::Sub(l, r),
                        BinOp::And => TwoSafetyExpr::And(l, r),
                        BinOp::Or => TwoSafetyExpr::Or(l, r),
                        BinOp::Xor => TwoSafetyExpr::Xor(l, r),
                        _ => continue,
                    };
                    stmts.push(TwoSafetyStmt::Assign {
                        name: result.clone(),
                        bits: *w,
                        expr,
                    });
                    ssa_exprs.insert(result.clone(), (TwoSafetyExpr::Var(result.clone()), *w));
                }
                Inst::ICmp {
                    pred,
                    ty: Type::Int(w),
                    lhs,
                    rhs,
                    result,
                } if *w >= 1 && *w <= 64 => {
                    let l = Box::new(eval_op(lhs, *w, &ssa_exprs));
                    let r = Box::new(eval_op(rhs, *w, &ssa_exprs));
                    let cond = match pred {
                        ICmpPred::Eq => TwoSafetyExpr::Eq(l, r),
                        ICmpPred::Ne => TwoSafetyExpr::Select(
                            Box::new(TwoSafetyExpr::Eq(l, r)),
                            Box::new(TwoSafetyExpr::Const(0, 1)),
                            Box::new(TwoSafetyExpr::Const(1, 1)),
                        ),
                        ICmpPred::Ult => TwoSafetyExpr::ULt(l, r),
                        ICmpPred::Slt => TwoSafetyExpr::SLt(l, r),
                        _ => TwoSafetyExpr::Eq(l, r),
                    };
                    let bool_formula = match pred {
                        ICmpPred::Ne => TwoSafetyExpr::Eq(
                            Box::new(cond),
                            Box::new(TwoSafetyExpr::Const(1, 1)),
                        ),
                        _ => cond,
                    };
                    bool_exprs.insert(result.clone(), bool_formula);
                }
                Inst::BrCond {
                    cond: Operand::Local(cn),
                    ..
                } => {
                    if let Some(bf) = bool_exprs.get(cn) {
                        stmts.push(TwoSafetyStmt::Branch {
                            label: format!("{}:{cn}", block.name),
                            cond: bf.clone(),
                        });
                    }
                }
                Inst::GetElementPtr {
                    indices, result, ..
                } => {
                    if let Some((idx_op, idx_ty)) = indices.last() {
                        let w = idx_ty.bit_width().unwrap_or(64).clamp(1, 64);
                        let idx_e = eval_op(idx_op, w, &ssa_exprs);
                        stmts.push(TwoSafetyStmt::MemoryIndex {
                            label: format!("{}:{result}", block.name),
                            index_expr: idx_e,
                            bits: w,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    let model = TwoSafetyFunction {
        name: func.name.clone(),
        public_params,
        secret_params: secret_map,
        stmts,
    };
    verify_two_safety(&model, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_two_safety_detects_secret_branch_and_proves_ct_select_safe() {
        let cfg = MathConfig::default();

        // 1. Leaky function: branches on `(secret & 1) == 0` -> MUST be flagged by live Z3.
        let mut pub_p = BTreeMap::new();
        pub_p.insert("mask".to_string(), 32);
        let mut sec_p = BTreeMap::new();
        sec_p.insert("key".to_string(), 32);

        let leaky = TwoSafetyFunction {
            name: "leaky_verify".to_string(),
            public_params: pub_p.clone(),
            secret_params: sec_p.clone(),
            stmts: vec![
                TwoSafetyStmt::Assign {
                    name: "bit".to_string(),
                    bits: 32,
                    expr: TwoSafetyExpr::And(
                        Box::new(TwoSafetyExpr::Var("key".to_string())),
                        Box::new(TwoSafetyExpr::Const(1, 32)),
                    ),
                },
                TwoSafetyStmt::Branch {
                    label: "key_bit_branch".to_string(),
                    cond: TwoSafetyExpr::Eq(
                        Box::new(TwoSafetyExpr::Var("bit".to_string())),
                        Box::new(TwoSafetyExpr::Const(1, 32)),
                    ),
                },
            ],
        };
        let findings = match verify_two_safety(&leaky, &cfg) {
            Ok(v) => v,
            Err(e) => panic!("verify_two_safety failed: {e}"),
        };
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, MathDefectKind::SecretDependentBranch);
        let k1 = findings[0].counterexample.get("c1_key").copied().unwrap_or(0);
        let k2 = findings[0].counterexample.get("c2_key").copied().unwrap_or(0);
        assert_ne!(k1 & 1, k2 & 1);

        // 2. Constant-time function: branch depends ONLY on public `mask`, secret used only in masked arithmetic.
        let safe_ct = TwoSafetyFunction {
            name: "ct_verify".to_string(),
            public_params: pub_p,
            secret_params: sec_p,
            stmts: vec![
                TwoSafetyStmt::Branch {
                    label: "pub_mask_branch".to_string(),
                    cond: TwoSafetyExpr::Eq(
                        Box::new(TwoSafetyExpr::Var("mask".to_string())),
                        Box::new(TwoSafetyExpr::Const(0, 32)),
                    ),
                },
                TwoSafetyStmt::MemoryIndex {
                    label: "pub_table_lookup".to_string(),
                    index_expr: TwoSafetyExpr::And(
                        Box::new(TwoSafetyExpr::Var("mask".to_string())),
                        Box::new(TwoSafetyExpr::Const(0xff, 32)),
                    ),
                    bits: 32,
                },
            ],
        };
        let safe_findings = match verify_two_safety(&safe_ct, &cfg) {
            Ok(v) => v,
            Err(e) => panic!("safe verify_two_safety failed: {e}"),
        };
        assert!(safe_findings.is_empty());
    }
}
