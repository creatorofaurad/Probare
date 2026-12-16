//! Bottom-up inter-procedural function summary computation (`summary.rs`, Primitive 4).
//!
//! Computes modular (`requires`, `modifies`, `ensures`, `return_rel`) contracts across
//! an entire LLVM [`Module`] in Kahn topological order (leaves first):
//! - Small functions (`< SUMMARY_BLOCK_THRESHOLD` = 50 basic blocks) receive exact
//!   symbolic postcondition and return-value relations.
//! - Large functions (`>= 50` basic blocks) are summarized in $O(|B|)$ linear time
//!   from their exit return expressions and written-global footprints, avoiding
//!   $O(2^D)$ inline path-condition blowup.
//! - Recursive call-graph cycles detected by Kahn's algorithm are marked
//!   `is_recursive = true` (`external_call_havoc`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use probare_core::mutant;
use probare_ir::{Formula, Sort, Term};

use crate::assumptions::{FunctionAssumptions, ParamAssumption};
use crate::ir::{BinOp, Function, ICmpPred, Inst, Module, Operand, Type};

/// Basic-block count threshold separating exact symbolic summaries (`< 50`)
/// from scalable approximate summaries (`>= 50`).
pub const SUMMARY_BLOCK_THRESHOLD: usize = 50;

/// Modular contract summary for a single LLVM function.
#[derive(Debug, Clone)]
pub struct FunctionSummary {
    /// Function symbol name (without `@`).
    pub func_name: String,
    /// Formal parameter list `(param_name, param_type)` for call-site substitution.
    pub params: Vec<(String, Type)>,
    /// Preconditions (`__probare_requires`) over qualified formal symbols `"{func_name}.{param}"`.
    pub requires: Vec<Formula>,
    /// Module-level global variable names (`@g_...`) modified directly or transitively.
    pub modifies: Vec<String>,
    /// Postconditions guaranteed upon normal return (expressed over `"__ret"` and formals).
    pub ensures: Vec<Formula>,
    /// Optional `(ret_placeholder, expr_in_formals)` return-value relation.
    pub return_rel: Option<(Term, Term)>,
    /// `true` when computed by exact symbolic execution (`< 50` blocks), `false` when summarized.
    pub is_exact: bool,
    /// `true` when this function participates in a recursive call-graph cycle (`external_call_havoc`).
    pub is_recursive: bool,
    /// `true` when this function (or a transitive callee) executes an indirect function-pointer call.
    pub has_indirect_call: bool,
}

fn direct_callees_in_module(func: &Function, defined: &HashSet<String>) -> Vec<String> {
    let mut out = BTreeSet::new();
    for b in &func.blocks {
        for inst in &b.insts {
            if let Inst::Call { callee, .. } = inst {
                if defined.contains(callee) {
                    out.insert(callee.clone());
                }
            }
        }
    }
    out.into_iter().collect()
}

fn collect_direct_modified_globals(
    func: &Function,
    module_globals: &HashSet<String>,
) -> BTreeSet<String> {
    let mut local_global_aliases: HashMap<String, String> = HashMap::new();
    let mut written = BTreeSet::new();

    for b in &func.blocks {
        for inst in &b.insts {
            match inst {
                Inst::GetElementPtr {
                    base: Operand::Global(g),
                    result,
                    ..
                } if module_globals.contains(g) => {
                    local_global_aliases.insert(result.clone(), g.clone());
                }
                Inst::GetElementPtr {
                    base: Operand::Local(src),
                    result,
                    ..
                } => {
                    if let Some(g) = local_global_aliases.get(src).cloned() {
                        local_global_aliases.insert(result.clone(), g);
                    }
                }
                Inst::Store { ptr, .. } | Inst::AtomicRmw { ptr, .. } => match ptr {
                    Operand::Global(g) if module_globals.contains(g) => {
                        written.insert(g.clone());
                    }
                    Operand::Local(p) => {
                        if let Some(g) = local_global_aliases.get(p) {
                            written.insert(g.clone());
                        }
                    }
                    _ => {}
                },
                Inst::IndirectCall { .. } => {
                    for g in module_globals {
                        written.insert(g.clone());
                    }
                }
                _ => {}
            }
        }
    }
    written
}

fn func_has_direct_indirect_call(func: &Function) -> bool {
    func.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, Inst::IndirectCall { .. }))
    })
}

/// Linear-time approximate summary extractor for large functions (`>= 50` blocks).
/// Recognizes terminal bitwise masks (`return acc & MASK`) and range clamps (`O(|B|)`).
fn extract_large_approx_summary(
    func: &Function,
    modifies: Vec<String>,
    is_exact_flag: bool,
) -> FunctionSummary {
    let mut ensures = Vec::new();
    let mut return_rel = None;

    if let Some(rw) = func.ret_ty.bit_width() {
        let ret_var = Term::var("__ret", Sort::BitVec(rw));
        // Scan return instructions; if every return value is produced by `and iW _, C`,
        // postcondition `(__ret & ~C) == 0 && __ret <=u C` holds across all paths!
        let mut mask_consts: Vec<u128> = Vec::new();
        let mut all_masked = false;
        let mut def_map: HashMap<&str, &Inst> = HashMap::new();
        for b in &func.blocks {
            for inst in &b.insts {
                if let Some(r) = inst.result() {
                    def_map.insert(r, inst);
                }
            }
        }
        let mut ret_ops = Vec::new();
        for b in &func.blocks {
            for inst in &b.insts {
                if let Inst::Ret {
                    value: Some((op, _)),
                } = inst
                {
                    ret_ops.push(op);
                }
            }
        }
        if !ret_ops.is_empty() {
            all_masked = true;
            for rop in ret_ops {
                match rop {
                    Operand::ConstInt(c) if *c >= 0 => mask_consts.push(*c as u128),
                    Operand::Local(rn) => match def_map.get(rn.as_str()) {
                        Some(Inst::BinOp {
                            op: BinOp::And,
                            rhs: Operand::ConstInt(c),
                            ..
                        }) if *c >= 0 => mask_consts.push(*c as u128),
                        Some(Inst::BinOp {
                            op: BinOp::And,
                            lhs: Operand::ConstInt(c),
                            ..
                        }) if *c >= 0 => mask_consts.push(*c as u128),
                        _ => {
                            all_masked = false;
                            break;
                        }
                    },
                    _ => {
                        all_masked = false;
                        break;
                    }
                }
            }
        }
        if all_masked && !mask_consts.is_empty() {
            let max_mask = mask_consts.into_iter().fold(0u128, |a, b| a | b);
            ensures.push(Formula::BvULe(
                Box::new(ret_var.clone()),
                Box::new(Term::bv_lit(max_mask, rw)),
            ));
            let sym_approx = Term::BVAnd(
                Box::new(Term::var(
                    format!("{}.__approx_ret", func.name),
                    Sort::BitVec(rw),
                )),
                Box::new(Term::bv_lit(max_mask, rw)),
            );
            return_rel = Some((ret_var, sym_approx));
        }
    }

    FunctionSummary {
        func_name: func.name.clone(),
        params: func.params.clone(),
        requires: extract_entry_requires_linear(func),
        modifies,
        ensures,
        return_rel,
        is_exact: is_exact_flag,
        is_recursive: false,
        has_indirect_call: false,
    }
}

/// Extracts `__probare_requires(...)` preconditions from a function's entry block
/// in terms of qualified formal parameters `"{func.name}.{param}"`.
fn extract_entry_requires_linear(func: &Function) -> Vec<Formula> {
    let Some(entry_blk) = func.blocks.first() else {
        return Vec::new();
    };
    let mut env: HashMap<String, (Term, u32)> = HashMap::new();
    let mut slot_env: HashMap<String, (Term, u32)> = HashMap::new();
    let mut bool_env: HashMap<String, Formula> = HashMap::new();

    for (pname, pty) in &func.params {
        if let Some(w) = pty.bit_width() {
            env.insert(
                pname.clone(),
                (
                    Term::var(format!("{}.{pname}", func.name), Sort::BitVec(w)),
                    w,
                ),
            );
        }
    }

    let eval_op = |op: &Operand, w: u32, env: &HashMap<String, (Term, u32)>| -> Option<Term> {
        match op {
            Operand::ConstInt(c) => Some(Term::bv_lit(
                probare_ir::predicates::to_twos_complement(*c, w),
                w,
            )),
            Operand::ConstBool(b) => Some(Term::bv_lit(u128::from(*b), 1)),
            Operand::Local(n) => env.get(n).map(|(t, _)| t.clone()),
            _ => None,
        }
    };

    let mut reqs = Vec::new();
    for inst in &entry_blk.insts {
        match inst {
            Inst::Store {
                ty: Type::Int(w),
                val,
                ptr: Operand::Local(slot),
                ..
            } => {
                if let Some(vt) = eval_op(val, *w, &env) {
                    slot_env.insert(slot.clone(), (vt, *w));
                }
            }
            Inst::Load {
                ty: Type::Int(w),
                ptr: Operand::Local(slot),
                result,
                ..
            } => {
                if let Some((vt, sw)) = slot_env.get(slot) {
                    if *sw == *w {
                        env.insert(result.clone(), (vt.clone(), *w));
                    }
                }
            }
            Inst::ZExt {
                from: Type::Int(fw),
                to: Type::Int(tw),
                val,
                result,
            } => {
                if *fw == 1 {
                    if let Operand::Local(bn) = val {
                        if let Some(bf) = bool_env.get(bn) {
                            let ite = Term::Ite(
                                Box::new(bf.clone()),
                                Box::new(Term::bv_lit(1, *tw)),
                                Box::new(Term::bv_lit(0, *tw)),
                            );
                            env.insert(result.clone(), (ite, *tw));
                        }
                    }
                } else if let Some(vt) = eval_op(val, *fw, &env) {
                    env.insert(
                        result.clone(),
                        (Term::ZeroExtend(tw - fw, Box::new(vt)), *tw),
                    );
                }
            }
            Inst::Trunc {
                from: Type::Int(fw),
                to: Type::Int(tw),
                val,
                result,
            } => {
                if let Some(vt) = eval_op(val, *fw, &env) {
                    let tr = Term::Extract(tw - 1, 0, Box::new(vt));
                    if *tw == 1 {
                        bool_env
                            .insert(result.clone(), Formula::eq(tr.clone(), Term::bv_lit(1, 1)));
                    }
                    env.insert(result.clone(), (tr, *tw));
                }
            }
            Inst::ICmp {
                pred,
                ty: Type::Int(w),
                lhs,
                rhs,
                result,
            } => {
                if let (Some(lt), Some(rt)) = (eval_op(lhs, *w, &env), eval_op(rhs, *w, &env)) {
                    let f = match pred {
                        ICmpPred::Eq => Formula::eq(lt, rt),
                        ICmpPred::Ne => Formula::negate(Formula::eq(lt, rt)),
                        ICmpPred::Ult => Formula::BvULt(Box::new(lt), Box::new(rt)),
                        ICmpPred::Ule => Formula::BvULe(Box::new(lt), Box::new(rt)),
                        ICmpPred::Ugt => Formula::BvUGt(Box::new(lt), Box::new(rt)),
                        ICmpPred::Uge => Formula::BvUGe(Box::new(lt), Box::new(rt)),
                        ICmpPred::Slt => Formula::BvSLt(Box::new(lt), Box::new(rt)),
                        ICmpPred::Sle => Formula::BvSLe(Box::new(lt), Box::new(rt)),
                        ICmpPred::Sgt => Formula::BvSGt(Box::new(lt), Box::new(rt)),
                        ICmpPred::Sge => Formula::BvSGe(Box::new(lt), Box::new(rt)),
                    };
                    bool_env.insert(result.clone(), f);
                }
            }
            Inst::Call { callee, args, .. }
                if callee == "__probare_requires" || callee.ends_with("__probare_requires") =>
            {
                if let Some((cond_op, cond_ty)) = args.first() {
                    if *cond_ty == Type::Int(1) {
                        match cond_op {
                            Operand::ConstBool(b) => {
                                reqs.push(if *b { Formula::True } else { Formula::False });
                            }
                            Operand::Local(n) => {
                                if let Some(bf) = bool_env.get(n) {
                                    reqs.push(bf.clone());
                                }
                            }
                            _ => {}
                        }
                    } else if let Type::Int(w) = cond_ty {
                        if let Some(vt) = eval_op(cond_op, *w, &env) {
                            reqs.push(Formula::negate(Formula::eq(vt, Term::bv_lit(0, *w))));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    reqs
}

/// Computes modular [`FunctionSummary`] contracts for all functions in `module`
/// bottom-up in Kahn topological order.
pub fn compute_summaries(module: &Module) -> HashMap<String, FunctionSummary> {
    let defined: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    let module_globals: HashSet<String> = module.globals.iter().map(|(g, _)| g.clone()).collect();
    let func_map: HashMap<String, &Function> = module
        .functions
        .iter()
        .map(|f| (f.name.clone(), f))
        .collect();

    // Build caller -> callees and callee -> callers for bottom-up Kahn sort (leaves have out-degree 0).
    let mut callees_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut callers_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut out_deg: BTreeMap<String, usize> = BTreeMap::new();

    for f in &module.functions {
        let cs = direct_callees_in_module(f, &defined);
        out_deg.insert(f.name.clone(), cs.len());
        for c in &cs {
            callers_of
                .entry(c.clone())
                .or_default()
                .push(f.name.clone());
        }
        callees_of.insert(f.name.clone(), cs);
    }

    let mut queue: VecDeque<String> = out_deg
        .iter()
        .filter_map(|(k, &d)| if d == 0 { Some(k.clone()) } else { None })
        .collect();
    let mut bottom_up_order: Vec<String> = Vec::new();

    while let Some(leaf) = queue.pop_front() {
        bottom_up_order.push(leaf.clone());
        if let Some(callers) = callers_of.get(&leaf) {
            for caller in callers {
                if let Some(deg) = out_deg.get_mut(caller) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push_back(caller.clone());
                    }
                }
            }
        }
    }

    let sorted_set: HashSet<String> = bottom_up_order.iter().cloned().collect();
    let mut summaries: HashMap<String, FunctionSummary> = HashMap::new();

    // 1. Mark any functions remaining with out_deg > 0 as recursive cycles (`external_call_havoc`).
    for f in &module.functions {
        if !sorted_set.contains(&f.name) {
            let direct_mods: Vec<String> = collect_direct_modified_globals(f, &module_globals)
                .into_iter()
                .collect();
            summaries.insert(
                f.name.clone(),
                FunctionSummary {
                    func_name: f.name.clone(),
                    params: f.params.clone(),
                    requires: extract_entry_requires_linear(f),
                    modifies: direct_mods,
                    ensures: Vec::new(),
                    return_rel: None,
                    is_exact: false,
                    is_recursive: true,
                    has_indirect_call: func_has_direct_indirect_call(f),
                },
            );
        }
    }

    // 2. Process acyclic functions bottom-up (leaves first).
    for fname in &bottom_up_order {
        let Some(&func) = func_map.get(fname) else {
            continue;
        };
        let mut mod_set = collect_direct_modified_globals(func, &module_globals);
        let mut has_indirect = func_has_direct_indirect_call(func);
        if let Some(cs) = callees_of.get(fname) {
            for c in cs {
                if let Some(csum) = summaries.get(c) {
                    if csum.has_indirect_call {
                        has_indirect = true;
                    }
                    for g in &csum.modifies {
                        mod_set.insert(g.clone());
                    }
                }
            }
        }
        let modifies: Vec<String> = mod_set.into_iter().collect();

        if has_indirect {
            summaries.insert(
                fname.clone(),
                FunctionSummary {
                    func_name: fname.clone(),
                    params: func.params.clone(),
                    requires: extract_entry_requires_linear(func),
                    modifies,
                    ensures: Vec::new(),
                    return_rel: None,
                    is_exact: false,
                    is_recursive: false,
                    has_indirect_call: true,
                },
            );
            continue;
        }

        let is_small = func.blocks.len() < SUMMARY_BLOCK_THRESHOLD
            && crate::verify::count_cfg_merge_blocks(func) < 4;
        let is_exact_flag = if mutant!("M322", true, false) {
            true
        } else {
            is_small
        };

        // Second pass check
        if !is_small {
            let approx = extract_large_approx_summary(func, modifies, is_exact_flag);
            summaries.insert(fname.clone(), approx);
            continue;
        }

        // Small function (`< 50` blocks): run exact symbolic return extraction with already-computed callee summaries.
        let reqs = extract_entry_requires_linear(func);
        let ret_opt = crate::lower::extract_function_return_term(func, module, &summaries);
        let mut ensures = Vec::new();
        let mut return_rel = None;
        if let (Some(ret_expr), Some(rw)) = (ret_opt, func.ret_ty.bit_width()) {
            let ret_sym = Term::var("__ret", Sort::BitVec(rw));
            ensures.push(Formula::eq(ret_sym.clone(), ret_expr.clone()));
            return_rel = Some((ret_sym, ret_expr));
        }

        summaries.insert(
            fname.clone(),
            FunctionSummary {
                func_name: fname.clone(),
                params: func.params.clone(),
                requires: reqs,
                modifies,
                ensures,
                return_rel,
                is_exact: is_exact_flag,
                is_recursive: false,
                has_indirect_call: false,
            },
        );
    }

    // Mutant M321: collapse all non-recursive summaries onto the first function's return relation/ensures.
    if mutant!("M321", true, false) {
        if let Some(first_fn) = module.functions.first() {
            if let Some(first_sum) = summaries.get(&first_fn.name).cloned() {
                for sum in summaries.values_mut() {
                    if !sum.is_recursive && sum.params.len() == first_sum.params.len() {
                        sum.ensures = first_sum.ensures.clone();
                        sum.return_rel = first_sum.return_rel.clone();
                    }
                }
            }
        }
    }

    summaries
}

/// Computes sound caller-aware upper/lower parameter bounds across all in-module call sites.
///
/// Only tightens parameter `(min, max)` when every in-module call site targeting `callee`
/// guarantees a bound (via constants, bitmasks `& C`, `umin`, `llvm.assume`, or guarding
/// branches along the caller path to the call).
pub fn compute_caller_bounds(module: &Module) -> BTreeMap<String, FunctionAssumptions> {
    let func_map: HashMap<&str, &Function> = module
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    // Map callee -> Vec<SiteBoundRecord> per call site arg bounds.
    type SiteBoundRecord = Vec<(Option<i128>, Option<i128>)>;
    type BlockGuardMap = HashMap<String, Vec<(String, Option<i128>, Option<i128>)>>;
    let mut site_records: HashMap<String, Vec<SiteBoundRecord>> = HashMap::new();

    for caller in &module.functions {
        let mut pred_counts: HashMap<&str, usize> = HashMap::new();
        for blk in &caller.blocks {
            if let Some(term) = blk.insts.last() {
                match term {
                    Inst::BrUncond { dest } => *pred_counts.entry(dest.as_str()).or_insert(0) += 1,
                    Inst::BrCond {
                        true_label,
                        false_label,
                        ..
                    } => {
                        *pred_counts.entry(true_label.as_str()).or_insert(0) += 1;
                        if false_label != true_label {
                            *pred_counts.entry(false_label.as_str()).or_insert(0) += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        // Track intra-block constant/mask/dominator-guard bounds per local.
        let mut base_bounds: HashMap<String, (Option<i128>, Option<i128>)> = HashMap::new();
        let mut cmp_defs: HashMap<String, (ICmpPred, String, i128)> = HashMap::new();
        let mut block_guard: BlockGuardMap = HashMap::new();

        for blk in &caller.blocks {
            let mut local_bounds = base_bounds.clone();
            if pred_counts.get(blk.name.as_str()).copied().unwrap_or(0) == 1 {
                if let Some(guards) = block_guard.get(&blk.name) {
                    for (var, lo, hi) in guards {
                        let e = local_bounds.entry(var.clone()).or_insert((None, None));
                        if let Some(l) = lo {
                            e.0 = Some(e.0.map_or(*l, |c| c.max(*l)));
                        }
                        if let Some(h) = hi {
                            e.1 = Some(e.1.map_or(*h, |c| c.min(*h)));
                        }
                    }
                }
            }

            let op_range = |op: &Operand,
                            bmap: &HashMap<String, (Option<i128>, Option<i128>)>|
             -> (Option<i128>, Option<i128>) {
                match op {
                    Operand::ConstInt(k) => (Some(*k), Some(*k)),
                    Operand::ConstBool(b) => {
                        let v = i128::from(*b);
                        (Some(v), Some(v))
                    }
                    Operand::ConstNull => (Some(0), Some(0)),
                    Operand::Local(n) => bmap.get(n).copied().unwrap_or((None, None)),
                    _ => (None, None),
                }
            };

            for inst in &blk.insts {
                match inst {
                    Inst::BinOp {
                        op: BinOp::And,
                        lhs,
                        rhs,
                        result,
                        ..
                    } => {
                        let mask = match (lhs, rhs) {
                            (_, Operand::ConstInt(m)) | (Operand::ConstInt(m), _) if *m >= 0 => {
                                Some(*m)
                            }
                            _ => None,
                        };
                        if let Some(m) = mask {
                            local_bounds.insert(result.clone(), (Some(0), Some(m)));
                            base_bounds.insert(result.clone(), (Some(0), Some(m)));
                        }
                    }
                    Inst::ZExt { val, result, .. } | Inst::Freeze { val, result, .. } => {
                        let r = op_range(val, &local_bounds);
                        if r != (None, None) {
                            local_bounds.insert(result.clone(), r);
                            base_bounds.insert(result.clone(), r);
                        }
                    }
                    Inst::MinMax {
                        pred,
                        lhs,
                        rhs,
                        result,
                        ..
                    } => {
                        if matches!(pred, ICmpPred::Ult | ICmpPred::Ule) {
                            let (l_min, l_max) = op_range(lhs, &local_bounds);
                            let (r_min, r_max) = op_range(rhs, &local_bounds);
                            let lo = match (l_min, r_min) {
                                (Some(a), Some(b)) => Some(a.min(b)),
                                _ => Some(0),
                            };
                            let hi = match (l_max, r_max) {
                                (Some(a), Some(b)) => Some(a.min(b)),
                                (Some(a), None) | (None, Some(a)) => Some(a),
                                _ => None,
                            };
                            local_bounds.insert(result.clone(), (lo, hi));
                            base_bounds.insert(result.clone(), (lo, hi));
                        }
                    }
                    Inst::ICmp {
                        pred,
                        lhs: Operand::Local(var),
                        rhs: Operand::ConstInt(c),
                        result,
                        ..
                    } => {
                        cmp_defs.insert(result.clone(), (*pred, var.clone(), *c));
                    }
                    Inst::Assume {
                        cond: Operand::Local(cvar),
                    } => {
                        if let Some((pred, var, c)) = cmp_defs.get(cvar) {
                            let e = local_bounds.entry(var.clone()).or_insert((None, None));
                            match pred {
                                ICmpPred::Ule => {
                                    e.0 = Some(e.0.map_or(0, |v| v.max(0)));
                                    e.1 = Some(e.1.map_or(*c, |v| v.min(*c)));
                                }
                                ICmpPred::Ult if *c > 0 => {
                                    e.0 = Some(e.0.map_or(0, |v| v.max(0)));
                                    e.1 = Some(e.1.map_or(*c - 1, |v| v.min(*c - 1)));
                                }
                                ICmpPred::Sle => e.1 = Some(e.1.map_or(*c, |v| v.min(*c))),
                                ICmpPred::Slt => e.1 = Some(e.1.map_or(*c - 1, |v| v.min(*c - 1))),
                                ICmpPred::Uge | ICmpPred::Sge => {
                                    e.0 = Some(e.0.map_or(*c, |v| v.max(*c)))
                                }
                                _ => {}
                            }
                        }
                    }
                    Inst::BrCond {
                        cond: Operand::Local(cvar),
                        true_label,
                        false_label,
                    } => {
                        if let Some((pred, var, c)) = cmp_defs.get(cvar) {
                            match pred {
                                ICmpPred::Ule => {
                                    block_guard.entry(true_label.clone()).or_default().push((
                                        var.clone(),
                                        Some(0),
                                        Some(*c),
                                    ));
                                    block_guard.entry(false_label.clone()).or_default().push((
                                        var.clone(),
                                        Some(c.saturating_add(1)),
                                        None,
                                    ));
                                }
                                ICmpPred::Ult => {
                                    if *c > 0 {
                                        block_guard.entry(true_label.clone()).or_default().push((
                                            var.clone(),
                                            Some(0),
                                            Some(*c - 1),
                                        ));
                                    }
                                    block_guard.entry(false_label.clone()).or_default().push((
                                        var.clone(),
                                        Some(*c),
                                        None,
                                    ));
                                }
                                ICmpPred::Ugt => {
                                    block_guard.entry(false_label.clone()).or_default().push((
                                        var.clone(),
                                        Some(0),
                                        Some(*c),
                                    ));
                                }
                                ICmpPred::Uge if *c > 0 => {
                                    block_guard.entry(false_label.clone()).or_default().push((
                                        var.clone(),
                                        Some(0),
                                        Some(*c - 1),
                                    ));
                                }
                                ICmpPred::Sle => {
                                    block_guard.entry(true_label.clone()).or_default().push((
                                        var.clone(),
                                        None,
                                        Some(*c),
                                    ));
                                }
                                ICmpPred::Slt => {
                                    block_guard.entry(true_label.clone()).or_default().push((
                                        var.clone(),
                                        None,
                                        Some(*c - 1),
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                    Inst::Call { callee, args, .. } => {
                        if let Some(target_fn) = func_map.get(callee.as_str()) {
                            let arg_bounds: Vec<(Option<i128>, Option<i128>)> = target_fn
                                .params
                                .iter()
                                .enumerate()
                                .map(|(idx, _)| {
                                    args.get(idx)
                                        .map(|(op, _)| op_range(op, &local_bounds))
                                        .unwrap_or((None, None))
                                })
                                .collect();
                            site_records
                                .entry(callee.clone())
                                .or_default()
                                .push(arg_bounds);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let mut out = BTreeMap::new();
    for (callee, sites) in site_records {
        let Some(target_fn) = func_map.get(callee.as_str()) else {
            continue;
        };
        if sites.is_empty() {
            continue;
        }
        let mut fa = FunctionAssumptions::default();
        for (pidx, (pname, pty)) in target_fn.params.iter().enumerate() {
            if !matches!(pty, Type::Int(_)) {
                continue;
            }
            let all_have_min = sites
                .iter()
                .all(|s| s.get(pidx).and_then(|r| r.0).is_some());
            let all_have_max = sites
                .iter()
                .all(|s| s.get(pidx).and_then(|r| r.1).is_some());
            let min = if all_have_min {
                sites.iter().filter_map(|s| s[pidx].0).min()
            } else {
                None
            };
            let max = if all_have_max {
                sites.iter().filter_map(|s| s[pidx].1).max()
            } else {
                None
            };
            if min.is_some() || max.is_some() {
                fa.params.insert(
                    pname.clone(),
                    ParamAssumption {
                        min,
                        max,
                        ..Default::default()
                    },
                );
            }
        }
        if !fa.params.is_empty() {
            out.insert(callee, fa);
        }
    }
    out
}
