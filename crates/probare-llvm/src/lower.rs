//! Lowering: CFG -> path conditions -> obligations in the logic IR (playbook T5).
//!
//! Each instruction with a definedness condition `Def(I)` in block `B` yields
//! the obligation `PC(B) => Def(I)` with label `<fn>:<block>:<instr>:<kind>`.
//! `unreachable` yields `PC(B) => false`. `llvm.assume(c)` conjoins `c` into
//! the path condition for everything after it. Calls to same-file non-recursive
//! functions are inlined by substitution.

use std::collections::HashMap;

use probare_core::mutant;
use probare_ir::predicates::to_twos_complement;
use probare_ir::{Formula, Sort, Term};

use crate::error::{LlvmError, LlvmResult};
use crate::ir::{BinOp, Block, Function, ICmpPred, Inst, Module, Operand, Type};
use crate::labels::obligation_label;

/// A single verification obligation (path condition => goal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obligation {
    /// Canonical `<fn>:<block>:<instr>:<kind>` label.
    pub label: String,
    /// Obligation kind (e.g. `AddNsw`, `DivZero`, `ShiftRange`, `Unreachable`).
    pub kind: String,
    /// Path-condition hypotheses (the antecedent `PC`).
    pub hypotheses: Vec<Formula>,
    /// The definedness goal (the consequent `Def`), or `False` for unreachable.
    pub goal: Formula,
}

/// A function parameter, with its (qualified) SMT variable name and sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamInfo {
    /// Qualified SMT variable name (e.g. `f1.0`).
    pub name: String,
    /// Sort (bit width).
    pub sort: Sort,
}

/// A lowered function: its obligations and parameter metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredFunction {
    /// Function name (no `@`).
    pub name: String,
    /// Parameters (for replay).
    pub params: Vec<ParamInfo>,
    /// Obligations (in source order).
    pub obligations: Vec<Obligation>,
}

/// An SSA value: a bit-vector term or a boolean (i1) formula.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Bv(Term),
    Bool(Formula),
}

/// The control-flow view of a function during lowering.
struct Cfg {
    /// Successors of each block, in terminator order.
    succs: HashMap<String, Vec<String>>,
    /// Predecessors of each block.
    preds: HashMap<String, Vec<String>>,
}

/// Builds the CFG successor/predecessor maps and validates terminators.
fn build_cfg(func: &Function) -> LlvmResult<Cfg> {
    let mut succs: HashMap<String, Vec<String>> = HashMap::new();
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();

    for block in &func.blocks {
        let last = block.insts.last().ok_or_else(|| LlvmError::Lowering {
            msg: format!("block '{}' has no terminator", block.name),
        })?;
        let mut targets = Vec::new();
        match last {
            Inst::BrCond {
                true_label,
                false_label,
                ..
            } => {
                targets.push(true_label.clone());
                targets.push(false_label.clone());
            }
            Inst::BrUncond { dest } => {
                targets.push(dest.clone());
            }
            Inst::Ret { .. } | Inst::Unreachable | Inst::Unwind => {}
            other => {
                return Err(LlvmError::Lowering {
                    msg: format!(
                        "block '{}' does not end in a terminator (last inst: {other:?})",
                        block.name
                    ),
                });
            }
        }
        for t in &targets {
            preds.entry(t.clone()).or_default().push(block.name.clone());
        }
        succs.insert(block.name.clone(), targets);
    }

    // Ensure every referenced block exists.
    for (b, targs) in &succs {
        for t in targs {
            if !succs.contains_key(t) {
                return Err(LlvmError::Lowering {
                    msg: format!("block '{b}' branches to undefined block '{t}'"),
                });
            }
        }
    }

    Ok(Cfg { succs, preds })
}

/// Kahn's algorithm topological order. Returns `Err` if the CFG has a cycle
/// (a back-edge), which T5 reports as `loop_requires_T7`.
fn topo_order(cfg: &Cfg, entry: &str) -> LlvmResult<Vec<String>> {
    let mut indeg: HashMap<String, usize> = cfg.succs.keys().map(|b| (b.clone(), 0)).collect();
    for targets in cfg.succs.values() {
        for t in targets {
            *indeg.entry(t.clone()).or_insert(0) += 1;
        }
    }
    // Entry block has no incoming edges (its indeg should already be 0).
    let mut queue: Vec<String> = indeg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(b, _)| b.clone())
        .collect();
    queue.sort();
    let mut order = Vec::new();
    while let Some(b) = queue.pop() {
        order.push(b.clone());
        if let Some(targets) = cfg.succs.get(&b) {
            for t in targets {
                if let Some(d) = indeg.get_mut(t) {
                    *d -= 1;
                    if *d == 0 {
                        queue.push(t.clone());
                        queue.sort();
                    }
                }
            }
        }
    }
    if order.len() != cfg.succs.len() {
        return Err(LlvmError::Unsupported {
            construct: "loop_requires_T7".to_string(),
            line: 0,
        });
    }
    // Reorder so the entry block comes first.
    if let Some(pos) = order.iter().position(|b| b == entry) {
        let e = order.remove(pos);
        order.insert(0, e);
    }
    Ok(order)
}

/// The bit width of a supported integer type, or an error.
fn int_width(ty: &Type) -> LlvmResult<u32> {
    match ty {
        Type::Int(w) if matches!(w, 1 | 8 | 16 | 32 | 64) => Ok(*w),
        Type::Int(w) => Err(LlvmError::Unsupported {
            construct: format!("i{w}"),
            line: 0,
        }),
        other => Err(LlvmError::Unsupported {
            construct: other.unsupported_name(),
            line: 0,
        }),
    }
}

/// Converts an operand to a `Term` of the given width.
fn operand_to_term(op: &Operand, width: u32, ssa: &HashMap<String, Val>) -> LlvmResult<Term> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Bv(t) => Ok(t.clone()),
                Val::Bool(_) => Err(LlvmError::Lowering {
                    msg: format!("expected bit-vector '%{name}', found boolean"),
                }),
            }
        }
        Operand::ConstInt(v) => Ok(Term::bv_lit(to_twos_complement(*v, width), width)),
        Operand::ConstBool(b) => Ok(Term::bv_lit(if *b { 1 } else { 0 }, width)),
        Operand::ConstNull => Ok(Term::bv_lit(0, width)),
        other => Err(LlvmError::Unsupported {
            construct: format!("operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a boolean-typed operand (i1) to a `Formula`.
fn operand_to_bool(op: &Operand, ssa: &HashMap<String, Val>) -> LlvmResult<Formula> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Bool(f) => Ok(f.clone()),
                Val::Bv(t) => Ok(Formula::eq(t.clone(), Term::bv_lit(1, 1))),
            }
        }
        Operand::ConstBool(b) => Ok(if *b { Formula::True } else { Formula::False }),
        other => Err(LlvmError::Unsupported {
            construct: format!("boolean operand {other:?}"),
            line: 0,
        }),
    }
}

/// A `Term` expression paired with the set of definedness obligations it
/// produced (empty for defined-everywhere operations).
struct LoweredVal {
    val: Val,
    obligations: Vec<(String, String, Formula)>, // (label, kind, goal)
}

/// Lowers one non-terminator, non-phi instruction into its value and obligations.
fn lower_inst(
    inst: &Inst,
    ssa: &HashMap<String, Val>,
    func_name: &str,
    block_name: &str,
    instr_label: &str,
) -> LlvmResult<LoweredVal> {
    let mut obs = Vec::new();
    let push_ob = |obs: &mut Vec<(String, String, Formula)>, kind: &str, goal: Formula| {
        obs.push((
            obligation_label(func_name, block_name, instr_label, kind),
            kind.to_string(),
            goal,
        ));
    };

    let val = match inst {
        Inst::BinOp {
            op,
            nsw,
            nuw,
            ty,
            lhs,
            rhs,
            ..
        } => {
            let w = int_width(ty)?;
            let lt = operand_to_term(lhs, w, ssa)?;
            let rt = operand_to_term(rhs, w, ssa)?;
            let result: Term = match op {
                BinOp::Add => Term::BVAdd(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Sub => Term::BVSub(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Mul => Term::BVMul(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::SDiv => Term::BVSDiv(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::UDiv => Term::BVUDiv(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::SRem => Term::BVSRem(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::URem => Term::BVURem(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Shl => Term::BVShl(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::LShr => Term::BVLshr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::AShr => Term::BVAshr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::And => Term::BVAnd(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Or => Term::BVOr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Xor => Term::BVXor(Box::new(lt.clone()), Box::new(rt.clone())),
            };

            // Definedness obligations.
            let is_neg_zero =
                matches!(op, BinOp::Sub) && *nsw && matches!(lhs, Operand::ConstInt(0));
            match op {
                BinOp::Add => {
                    if mutant!("M110", false, *nsw) {
                        push_ob(
                            &mut obs,
                            "AddNsw",
                            probare_ir::c_add_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "AddNuw",
                            probare_ir::c_add_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::Sub => {
                    if mutant!("M113", false, is_neg_zero) {
                        push_ob(&mut obs, "NegMin", probare_ir::c_neg(rt.clone(), w));
                    } else if *nsw {
                        push_ob(
                            &mut obs,
                            "SubNsw",
                            probare_ir::c_sub_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "SubNuw",
                            probare_ir::c_sub_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::Mul => {
                    if *nsw {
                        push_ob(
                            &mut obs,
                            "MulNsw",
                            probare_ir::c_mul_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "MulNuw",
                            probare_ir::c_mul_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::SDiv => {
                    if mutant!("M111", false, true) {
                        push_ob(
                            &mut obs,
                            "DivZero",
                            probare_ir::c_sdiv(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::SRem => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_srem(lt.clone(), rt.clone(), w),
                ),
                BinOp::UDiv => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_udiv(lt.clone(), rt.clone(), w),
                ),
                BinOp::URem => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_urem(lt.clone(), rt.clone(), w),
                ),
                BinOp::Shl => {
                    if mutant!("M112", false, true) {
                        push_ob(
                            &mut obs,
                            "ShiftRange",
                            probare_ir::c_shl(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::LShr => push_ob(
                    &mut obs,
                    "ShiftRange",
                    probare_ir::c_lshr(lt.clone(), rt.clone(), w),
                ),
                BinOp::AShr => push_ob(
                    &mut obs,
                    "ShiftRange",
                    probare_ir::c_ashr(lt.clone(), rt.clone(), w),
                ),
                BinOp::And | BinOp::Or | BinOp::Xor => {}
            }

            Val::Bv(result)
        }
        Inst::ICmp {
            pred, ty, lhs, rhs, ..
        } => {
            let w = int_width(ty)?;
            let lt = operand_to_term(lhs, w, ssa)?;
            let rt = operand_to_term(rhs, w, ssa)?;
            let f = match pred {
                ICmpPred::Eq => Formula::eq(lt, rt),
                ICmpPred::Ne => Formula::negate(Formula::eq(lt, rt)),
                ICmpPred::Slt => Formula::BvSLt(Box::new(lt), Box::new(rt)),
                ICmpPred::Sle => Formula::BvSLe(Box::new(lt), Box::new(rt)),
                ICmpPred::Sgt => Formula::BvSGt(Box::new(lt), Box::new(rt)),
                ICmpPred::Sge => Formula::BvSGe(Box::new(lt), Box::new(rt)),
                ICmpPred::Ult => Formula::BvULt(Box::new(lt), Box::new(rt)),
                ICmpPred::Ule => Formula::BvULe(Box::new(lt), Box::new(rt)),
                ICmpPred::Ugt => Formula::BvUGt(Box::new(lt), Box::new(rt)),
                ICmpPred::Uge => Formula::BvUGe(Box::new(lt), Box::new(rt)),
            };
            Val::Bool(f)
        }
        Inst::Select { ty, cond, t, f, .. } => {
            let w = int_width(ty)?;
            let cf = operand_to_bool(cond, ssa)?;
            let tt = operand_to_term(t, w, ssa)?;
            let ft = operand_to_term(f, w, ssa)?;
            Val::Bv(Term::Ite(Box::new(cf), Box::new(tt), Box::new(ft)))
        }
        Inst::Trunc { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw > fw {
                return Err(LlvmError::Lowering {
                    msg: "trunc to wider type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            if tw == 1 {
                Val::Bv(Term::Extract(0, 0, Box::new(vt)))
            } else {
                Val::Bv(Term::Extract(tw - 1, 0, Box::new(vt)))
            }
        }
        Inst::ZExt { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw < fw {
                return Err(LlvmError::Lowering {
                    msg: "zext to narrower type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            Val::Bv(Term::ZeroExtend(tw - fw, Box::new(vt)))
        }
        Inst::SExt { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw < fw {
                return Err(LlvmError::Lowering {
                    msg: "sext to narrower type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            Val::Bv(Term::SignExtend(tw - fw, Box::new(vt)))
        }
        Inst::Phi { .. } | Inst::Call { .. } | Inst::Assume { .. } | Inst::Unsupported { .. } => {
            // Phi and Call are handled by the block-level lowering; Assume is a
            // no-op here; Unsupported is rejected before lowering.
            return Err(LlvmError::Lowering {
                msg: "unexpected instruction in lower_inst".to_string(),
            });
        }
        Inst::Ret { .. }
        | Inst::BrCond { .. }
        | Inst::BrUncond { .. }
        | Inst::Unreachable
        | Inst::Unwind => {
            return Err(LlvmError::Lowering {
                msg: "terminator in lower_inst".to_string(),
            });
        }
    };

    let _ = (); // path condition is attached by the caller.
    Ok(LoweredVal {
        val,
        obligations: obs,
    })
}

/// Lowers a single function's body into obligations (excluding calls, which are
/// inlined by the caller of this function).
fn lower_body(
    func: &Function,
    module: &Module,
    stack: &mut Vec<String>,
) -> LlvmResult<(Vec<Obligation>, Option<Term>)> {
    if stack.contains(&func.name) {
        return Err(LlvmError::Unsupported {
            construct: "recursion".to_string(),
            line: 0,
        });
    }
    stack.push(func.name.clone());

    // Unsupported return type check.
    if !func.ret_ty.is_supported() {
        stack.pop();
        return Err(LlvmError::Unsupported {
            construct: func.ret_ty.unsupported_name(),
            line: 0,
        });
    }

    // Reject any unsupported instruction up front, before CFG construction
    // (which requires well-formed terminators).
    for block in &func.blocks {
        for inst in &block.insts {
            if let Inst::Unsupported { opcode } = inst {
                stack.pop();
                return Err(LlvmError::Unsupported {
                    construct: opcode.clone(),
                    line: 0,
                });
            }
        }
    }

    let cfg = build_cfg(func)?;
    let entry = func
        .blocks
        .first()
        .map(|b| b.name.clone())
        .ok_or_else(|| LlvmError::Lowering {
            msg: format!("function '{}' has no blocks", func.name),
        })?;
    let order = topo_order(&cfg, &entry)?;

    // Qualify parameter names to avoid capture across inlined functions.
    let mut ssa: HashMap<String, Val> = HashMap::new();
    let mut params: Vec<ParamInfo> = Vec::new();
    for (pname, pty) in &func.params {
        if !pty.is_supported() {
            stack.pop();
            return Err(LlvmError::Unsupported {
                construct: pty.unsupported_name(),
                line: 0,
            });
        }
        let w = int_width(pty)?;
        let qname = format!("{}.{}", func.name, pname);
        ssa.insert(
            pname.clone(),
            Val::Bv(Term::var(qname.clone(), Sort::BitVec(w))),
        );
        params.push(ParamInfo {
            name: qname,
            sort: Sort::BitVec(w),
        });
    }

    // Map block name -> index into func.blocks for direct access.
    let block_map: HashMap<String, &Block> =
        func.blocks.iter().map(|b| (b.name.clone(), b)).collect();

    // Path conditions and edge conditions.
    let mut edge_cond: HashMap<(String, String), Formula> = HashMap::new();

    let mut obligations: Vec<Obligation> = Vec::new();
    let mut return_value: Option<Term> = None;
    let mut return_set = false;

    for bname in &order {
        let block: &Block = block_map
            .get(bname)
            .copied()
            .ok_or_else(|| LlvmError::Lowering {
                msg: format!("missing block '{bname}'"),
            })?;

        // Entry PC: true for entry, else disjunction of incoming edges.
        let entry_pc = if bname == &entry {
            Formula::True
        } else {
            let preds = cfg.preds.get(bname).cloned().unwrap_or_default();
            let mut disjuncts = Vec::new();
            for p in &preds {
                if let Some(ec) = edge_cond.get(&(p.clone(), bname.clone())) {
                    disjuncts.push(ec.clone());
                }
            }
            if disjuncts.is_empty() {
                return Err(LlvmError::Lowering {
                    msg: format!("block '{bname}' has no incoming edges (unreachable?)"),
                });
            }
            Formula::or(disjuncts)
        };
        // Running path condition within the block (entry PC + assumes so far).
        let mut running_pc: Vec<Formula> = vec![entry_pc.clone()];

        // Phi nodes first: build nested ite over incoming-edge conditions.
        for inst in &block.insts {
            if let Inst::Phi {
                ty,
                incoming,
                result,
            } = inst
            {
                let w = int_width(ty)?;
                // Build ite right-to-left: ite(edge1, v1, ite(edge2, v2, ...)).
                let mut term: Option<Term> = None;
                for (val, from_block) in incoming.iter().rev() {
                    let ec = edge_cond
                        .get(&(from_block.clone(), bname.clone()))
                        .cloned()
                        .unwrap_or(Formula::False);
                    let vt = operand_to_term(val, w, &ssa)?;
                    term = Some(match term {
                        None => vt,
                        Some(rest) => Term::Ite(Box::new(ec), Box::new(vt), Box::new(rest)),
                    });
                }
                let t = term.ok_or_else(|| LlvmError::Lowering {
                    msg: "phi with no incoming".to_string(),
                })?;
                ssa.insert(result.clone(), Val::Bv(t));
            }
        }

        // Process instructions in order.
        for inst in block.insts.iter() {
            match inst {
                Inst::Phi { .. } => continue,
                Inst::Assume { cond } => {
                    let cf = operand_to_bool(cond, &ssa)?;
                    running_pc.push(cf);
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
                    let callee_fn = module
                        .functions
                        .iter()
                        .find(|f| f.name == *callee)
                        .ok_or_else(|| LlvmError::Unsupported {
                            construct: format!("call to external function '@{callee}'"),
                            line: 0,
                        })?;

                    // Inline the callee.
                    let (callee_obs, callee_ret) = lower_body(callee_fn, module, stack)?;

                    // Bind callee parameters to the actual argument terms.
                    let mut subst: Vec<(String, Term)> = Vec::new();
                    if callee_fn.params.len() != args.len() {
                        stack.pop();
                        return Err(LlvmError::Lowering {
                            msg: format!(
                                "call to '@{callee}' with {} args but {} params",
                                args.len(),
                                callee_fn.params.len()
                            ),
                        });
                    }
                    for ((pname, pty), (arg, argty)) in callee_fn.params.iter().zip(args.iter()) {
                        if !argty.is_supported() {
                            stack.pop();
                            return Err(LlvmError::Unsupported {
                                construct: argty.unsupported_name(),
                                line: 0,
                            });
                        }
                        let w = int_width(pty)?;
                        let arg_term = operand_to_term(arg, w, &ssa)?;
                        let qname = format!("{}.{}", callee, pname);
                        subst.push((qname, arg_term));
                    }

                    // Substitute callee obligations and conjoin call-site PC.
                    for ob in callee_obs {
                        let mut hyps = running_pc.clone();
                        for h in &ob.hypotheses {
                            let mut hs = h.clone();
                            for (name, term) in &subst {
                                hs = hs.substitute(name, term);
                            }
                            hyps.push(hs);
                        }
                        let mut goal = ob.goal.clone();
                        for (name, term) in &subst {
                            goal = goal.substitute(name, term);
                        }
                        obligations.push(Obligation {
                            label: ob.label.clone(),
                            kind: ob.kind.clone(),
                            hypotheses: hyps,
                            goal,
                        });
                    }

                    // Bind the call result to the callee return value.
                    if let Some(res_name) = result {
                        let ret_term =
                            callee_ret.clone().ok_or_else(|| LlvmError::Unsupported {
                                construct: format!(
                                    "call to '@{callee}' with unusable return value"
                                ),
                                line: 0,
                            })?;
                        let mut rt = ret_term;
                        for (name, term) in &subst {
                            rt = rt.substitute(name, term);
                        }
                        ssa.insert(res_name.clone(), Val::Bv(rt));
                    } else if !matches!(ret_ty, Type::Void) {
                        // A non-void call whose result is discarded; fine.
                    }
                }
                Inst::BinOp { result, .. }
                | Inst::ICmp { result, .. }
                | Inst::Select { result, .. }
                | Inst::Trunc { result, .. }
                | Inst::ZExt { result, .. }
                | Inst::SExt { result, .. } => {
                    let lowered = lower_inst(inst, &ssa, &func.name, bname, result)?;
                    for (label, kind, goal) in lowered.obligations {
                        obligations.push(Obligation {
                            label,
                            kind,
                            hypotheses: running_pc.clone(),
                            goal,
                        });
                    }
                    ssa.insert(result.clone(), lowered.val);
                }
                Inst::Ret { value } => {
                    if let Some((v, ty)) = value {
                        let w = int_width(ty)?;
                        let t = operand_to_term(v, w, &ssa)?;
                        if return_set {
                            return_value = None; // multiple return blocks: ambiguous
                        } else {
                            return_value = Some(t);
                            return_set = true;
                        }
                    }
                }
                Inst::BrCond {
                    cond,
                    true_label,
                    false_label,
                } => {
                    let cf = operand_to_bool(cond, &ssa)?;
                    // Edge condition = full path condition at the terminator
                    // (entry PC + all assumes) conjoined with the branch
                    // condition (or its negation).
                    let pc_here = mutant!("M114", Formula::True, Formula::and(running_pc.clone()));
                    let ec_true = Formula::and(vec![pc_here.clone(), cf.clone()]);
                    let ec_false = Formula::and(vec![pc_here, Formula::negate(cf)]);
                    edge_cond.insert((bname.clone(), true_label.clone()), ec_true);
                    edge_cond.insert((bname.clone(), false_label.clone()), ec_false);
                }
                Inst::BrUncond { dest } => {
                    let pc_here = Formula::and(running_pc.clone());
                    edge_cond.insert((bname.clone(), dest.clone()), pc_here);
                }
                Inst::Unreachable => {
                    let label = obligation_label(&func.name, bname, "unreachable", "Unreachable");
                    obligations.push(Obligation {
                        label,
                        kind: "Unreachable".to_string(),
                        hypotheses: running_pc.clone(),
                        goal: Formula::False,
                    });
                }
                Inst::Unwind => {
                    let label = obligation_label(&func.name, bname, "unwind", "Unwind");
                    // M115 drops the unwinding assertion entirely (a loop can
                    // then reach PROVED without the Unwind obligation). M116
                    // weakens its goal to `True` (always proved), which has the
                    // same unsound effect.
                    if mutant!("M115", false, true) {
                        obligations.push(Obligation {
                            label,
                            kind: "Unwind".to_string(),
                            hypotheses: running_pc.clone(),
                            goal: mutant!("M116", Formula::True, Formula::False),
                        });
                    }
                }
                Inst::Unsupported { .. } => {
                    // Rejected up front; unreachable here.
                    return Err(LlvmError::Lowering {
                        msg: "unsupported instruction reached lowering".to_string(),
                    });
                }
            }
        }
    }

    stack.pop();
    Ok((obligations, return_value))
}

/// Lowers a single function (inlining its same-file callees).
pub fn lower_function(func: &Function, module: &Module) -> LlvmResult<LoweredFunction> {
    let mut stack = Vec::new();
    let (obligations, _ret) = lower_body(func, module, &mut stack)?;
    let params: Vec<ParamInfo> = func
        .params
        .iter()
        .map(|(pname, pty)| {
            let w = match pty {
                Type::Int(w) => *w,
                _ => 0,
            };
            ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(w),
            }
        })
        .collect();
    Ok(LoweredFunction {
        name: func.name.clone(),
        params,
        obligations,
    })
}

/// Lowers every function in a module.
pub fn lower_module(module: &Module) -> LlvmResult<Vec<LoweredFunction>> {
    module
        .functions
        .iter()
        .map(|f| lower_function(f, module))
        .collect()
}
