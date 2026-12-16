//! Symbolic loop acceleration (`accelerate.rs`, Primitive 2).
//!
//! Replaces bounded `K`-unrolling on simple/multi-induction and array-recurrence
//! loops with closed-form symbolic jumps (`v' = (v_0 + N * step) mod 2^W`),
//! exposing `uint8_t`/`uint16_t` counter wraparound (`N = 255`, `N = 25000`) and
//! proving horizon-escaping loops (`N = 1000`) in `O(1)` quantifier-free SMT blocks:
//! - Supports positive and negative constant steps, including C integer promotions
//!   (`zext`/`sext` -> `add`/`sub` -> `trunc`).
//! - Supports multiple coupled induction variables (`i++, j--`) sharing symbolic `N`.
//! - Supports early `break` exits (`if (cond) break;`) inside the loop body.
//! - Composes inner-then-outer nested loop acceleration.
//! - Supports contiguous array initialization and linear recurrence (`arr[i] = c` or
//!   `arr[i] = arr[i - 1] + delta`) via quantifier-free `Ite` range acceleration.
//! - Falls back cleanly to standard `K`-unrolling when steps are non-constant or
//!   arbitrary side effects occur in the loop body.

use std::collections::{HashMap, HashSet};

use probare_core::mutant;
use probare_ir::{Formula, Sort, Term};

use crate::error::LlvmResult;
use crate::ir::{BinOp, Block, Function, ICmpPred, Inst, Operand, Type};
use crate::unroll::{find_innermost_loop_pub, unroll_single_pub, MAX_UNROLL_COPIES};

/// Structural descriptor of a natural loop candidate passed to [`detect_induction`].
#[derive(Clone, Debug)]
pub struct LoopInfo {
    /// Dominating header block name.
    pub header: String,
    /// Latch block name branching back to `header`.
    pub back_src: String,
    /// Set of basic block names belonging to the natural loop.
    pub body: HashSet<String>,
}

/// Closed-form descriptor for a single loop-carried induction variable.
#[derive(Clone, Debug)]
pub struct InductionVar {
    /// Header `phi` SSA name (without `%`).
    pub phi_name: String,
    /// Bit width of the induction variable (`8`, `16`, `32`, `64`).
    pub width: u32,
    /// Entry operand arriving from the preheader.
    pub init_op: Operand,
    /// Signed constant per-iteration step (`+1`, `+2`, `-1`, ...).
    pub signed_step: i128,
}

/// Recognized contiguous array write / linear recurrence inside an accelerable loop body.
#[derive(Clone, Debug)]
pub enum ArrayLoopEffect {
    /// `arr[ind] = fill_val` (loop-invariant value written at each visited index).
    ConstantFill {
        /// Base `alloca` SSA name of the target array.
        arr_name: String,
        /// Element byte width (`1`, `2`, `4`, `8`).
        elem_bytes: u64,
        /// Value operand written on each iteration.
        fill_val: Operand,
        /// Element bit width.
        elem_width: u32,
    },
    /// `arr[ind] = arr[ind - 1] + delta` linear recurrence starting from `ind >= 1`.
    LinearRecurrence {
        /// Base `alloca` SSA name of the target array.
        arr_name: String,
        /// Element byte width (`1`, `2`, `4`, `8`).
        elem_bytes: u64,
        /// Constant additive delta per element.
        delta: i128,
        /// Element bit width.
        elem_width: u32,
        /// Whether `nsw` overflow checking applies on the recurrence `add`.
        nsw: bool,
    },
}

/// Public summary of an accelerated loop (`AcceleratedLoop` from specification).
#[derive(Clone, Debug)]
pub struct AcceleratedLoop {
    /// Primary induction variable term (`BV(width)`).
    pub ind_var: Term,
    /// Magnitude of the primary induction step (`|signed_step|` as `u64`).
    pub step: u64,
    /// Signed step of the primary induction variable (`+step` or `-step`).
    pub signed_step: i128,
    /// Bit width of the primary induction variable.
    pub width: u32,
    /// Symbolic iteration-count term (`accel_N_<id> : BV(width)`).
    pub n: Term,
    /// Symbolic header guard formula (`guard(ind_var)`).
    pub guard: Formula,
    /// Coupled scalar `(var, var_after)` transfer pairs.
    pub body_effect: Vec<(Term, Term)>,
    /// Whether the loop body performs an accelerated array write/recurrence.
    pub touches_arrays: bool,
    /// Preheader block name entering `header`.
    pub preheader: String,
    /// Exit target block name when header guard exits.
    pub exit_block: String,
    /// Whether header `BrCond`'s `true_label` enters the loop (`false` means `false_label` enters).
    pub body_on_true: bool,
    /// Header guard condition SSA operand.
    pub guard_cond_op: Operand,
    /// Optional early `break` block and condition `(break_block, break_cond_op, break_on_true)` in body.
    pub early_break: Option<(String, Operand, bool)>,
    /// All coupled induction variables in header declaration order.
    pub induction_vars: Vec<InductionVar>,
    /// Optional recognized array fill/recurrence effect.
    pub array_effect: Option<ArrayLoopEffect>,
}

fn find_def<'a>(blocks: &'a [Block], body: &HashSet<String>, ssa_name: &str) -> Option<&'a Inst> {
    for b in blocks {
        if body.contains(&b.name) {
            for inst in &b.insts {
                if inst.result() == Some(ssa_name) {
                    return Some(inst);
                }
            }
        }
    }
    None
}

/// Checks whether `next_op` equals `phi_name (+|-) const` directly or via C integer promotion
/// (`zext`/`sext` -> `add`/`sub` -> `trunc`).
fn match_constant_step(
    blocks: &[Block],
    body: &HashSet<String>,
    phi_name: &str,
    phi_w: u32,
    next_op: &Operand,
) -> Option<i128> {
    let Operand::Local(next_name) = next_op else {
        return None;
    };
    let inst = find_def(blocks, body, next_name)?;
    match inst {
        Inst::BinOp {
            op: op @ (BinOp::Add | BinOp::Sub),
            nsw,
            nuw,
            lhs,
            rhs,
            ..
        } => {
            if *nsw || *nuw {
                return None;
            }
            match (op, lhs, rhs) {
                (BinOp::Add, Operand::Local(l), Operand::ConstInt(c)) if l == phi_name => Some(*c),
                (BinOp::Add, Operand::ConstInt(c), Operand::Local(r)) if r == phi_name => Some(*c),
                (BinOp::Sub, Operand::Local(l), Operand::ConstInt(c)) if l == phi_name => Some(-*c),
                _ => None,
            }
        }
        Inst::Trunc {
            to: Type::Int(tw),
            val: Operand::Local(bin_name),
            ..
        } if *tw == phi_w => {
            let bin_inst = find_def(blocks, body, bin_name)?;
            let Inst::BinOp {
                op: op @ (BinOp::Add | BinOp::Sub),
                lhs,
                rhs,
                ..
            } = bin_inst
            else {
                return None;
            };
            let is_ext_of_phi = |opnd: &Operand| -> bool {
                let Operand::Local(ename) = opnd else {
                    return false;
                };
                if ename == phi_name {
                    return true;
                }
                matches!(
                    find_def(blocks, body, ename),
                    Some(
                        Inst::ZExt {
                            val: Operand::Local(src),
                            ..
                        } | Inst::SExt {
                            val: Operand::Local(src),
                            ..
                        }
                    ) if src == phi_name
                )
            };
            match (op, lhs, rhs) {
                (BinOp::Add, l, Operand::ConstInt(c)) if is_ext_of_phi(l) => Some(*c),
                (BinOp::Add, Operand::ConstInt(c), r) if is_ext_of_phi(r) => Some(*c),
                (BinOp::Sub, l, Operand::ConstInt(c)) if is_ext_of_phi(l) => Some(-*c),
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_ext_of_var(blocks: &[Block], body: &HashSet<String>, op: &Operand, var: &str) -> bool {
    match op {
        Operand::Local(n) if n == var => true,
        Operand::Local(n) => matches!(
            find_def(blocks, body, n),
            Some(
                Inst::ZExt {
                    val: Operand::Local(src),
                    ..
                } | Inst::SExt {
                    val: Operand::Local(src),
                    ..
                }
            ) if src == var
        ),
        _ => false,
    }
}

fn detect_array_effect(
    blocks: &[Block],
    body: &HashSet<String>,
    primary_phi: &str,
    primary_step: i128,
) -> Result<Option<ArrayLoopEffect>, ()> {
    let mut stores = Vec::new();
    for b in blocks {
        if body.contains(&b.name) {
            for inst in &b.insts {
                match inst {
                    Inst::Store { ty, val, ptr, .. } => stores.push((ty, val, ptr)),
                    Inst::AtomicRmw { .. } => return Err(()),
                    Inst::Call { callee, .. } => {
                        if !callee.starts_with("__probare_sym_bv") {
                            return Err(());
                        }
                    }
                    Inst::IndirectCall { .. } => return Err(()),
                    _ => {}
                }
            }
        }
    }
    if stores.is_empty() {
        return Ok(None);
    }
    if stores.len() > 1 || primary_step != 1 {
        return Err(());
    }
    let (sty, sval, sptr) = stores[0];
    let Type::Int(elem_w) = sty else {
        return Err(());
    };
    let elem_bytes = elem_w.div_ceil(8) as u64;
    let Operand::Local(gep_name) = sptr else {
        return Err(());
    };
    let Some(Inst::GetElementPtr {
        base: Operand::Local(arr_name),
        indices,
        ..
    }) = find_def(blocks, body, gep_name)
    else {
        return Err(());
    };
    if body.iter().any(|bn| {
        blocks
            .iter()
            .find(|blk| &blk.name == bn)
            .is_some_and(|blk| {
                blk.insts
                    .iter()
                    .any(|ins| matches!(ins, Inst::Alloca { result, .. } if result == arr_name))
            })
    }) {
        return Err(());
    }
    let idx_op = if indices.len() == 2 && indices[0].0 == Operand::ConstInt(0) {
        &indices[1].0
    } else if indices.len() == 1 {
        &indices[0].0
    } else {
        return Err(());
    };
    if !is_ext_of_var(blocks, body, idx_op, primary_phi) {
        return Err(());
    }

    // Case 1: loop-invariant scalar or constant fill `arr[i] = c`
    let is_loop_local = |op: &Operand| -> bool {
        matches!(op, Operand::Local(n) if find_def(blocks, body, n).is_some())
    };
    if !is_loop_local(sval) {
        return Ok(Some(ArrayLoopEffect::ConstantFill {
            arr_name: arr_name.clone(),
            elem_bytes,
            fill_val: sval.clone(),
            elem_width: *elem_w,
        }));
    }

    // Case 2: linear recurrence `arr[i] = arr[i - 1] + delta`
    if let Operand::Local(add_name) = sval {
        if let Some(Inst::BinOp {
            op: op @ (BinOp::Add | BinOp::Sub),
            nsw,
            lhs,
            rhs,
            ..
        }) = find_def(blocks, body, add_name)
        {
            let (load_op, delta_val) = match (op, lhs, rhs) {
                (BinOp::Add, Operand::Local(ln), Operand::ConstInt(d)) => (ln, *d),
                (BinOp::Add, Operand::ConstInt(d), Operand::Local(ln)) => (ln, *d),
                (BinOp::Sub, Operand::Local(ln), Operand::ConstInt(d)) => (ln, -*d),
                _ => return Err(()),
            };
            if let Some(Inst::Load {
                ptr: Operand::Local(prev_gep),
                ..
            }) = find_def(blocks, body, load_op)
            {
                if let Some(Inst::GetElementPtr {
                    base: Operand::Local(prev_arr),
                    indices: prev_idx,
                    ..
                }) = find_def(blocks, body, prev_gep)
                {
                    if prev_arr == arr_name {
                        let p_idx_op =
                            if prev_idx.len() == 2 && prev_idx[0].0 == Operand::ConstInt(0) {
                                &prev_idx[1].0
                            } else if prev_idx.len() == 1 {
                                &prev_idx[0].0
                            } else {
                                return Err(());
                            };
                        let prev_name = match p_idx_op {
                            Operand::Local(pn) => match find_def(blocks, body, pn) {
                                Some(
                                    Inst::ZExt {
                                        val: Operand::Local(inner),
                                        ..
                                    }
                                    | Inst::SExt {
                                        val: Operand::Local(inner),
                                        ..
                                    },
                                ) => inner.as_str(),
                                _ => pn.as_str(),
                            },
                            _ => return Err(()),
                        };
                        let is_i_minus_1 = match find_def(blocks, body, prev_name) {
                            Some(Inst::BinOp {
                                op: BinOp::Sub,
                                lhs: Operand::Local(l),
                                rhs: Operand::ConstInt(1),
                                ..
                            }) => l == primary_phi,
                            Some(Inst::BinOp {
                                op: BinOp::Add,
                                lhs: Operand::Local(l),
                                rhs: Operand::ConstInt(-1),
                                ..
                            }) => l == primary_phi,
                            _ => false,
                        };
                        if is_i_minus_1 {
                            return Ok(Some(ArrayLoopEffect::LinearRecurrence {
                                arr_name: arr_name.clone(),
                                elem_bytes,
                                delta: delta_val,
                                elem_width: *elem_w,
                                nsw: *nsw,
                            }));
                        }
                    }
                }
            }
        }
    }

    Err(())
}

/// Returns `true` if `func` contains any instruction that generates safety obligations
/// (`load`, `store`, `getelementptr`, `atomicrmw`, `nsw`/`nuw`, `div`/`rem`, shifts, or calls).
pub fn func_has_safety_targets(func: &Function) -> bool {
    for b in &func.blocks {
        for inst in &b.insts {
            match inst {
                Inst::Load { .. }
                | Inst::Store { .. }
                | Inst::GetElementPtr { .. }
                | Inst::AtomicRmw { .. }
                | Inst::Call { .. }
                | Inst::IndirectCall { .. }
                | Inst::Unreachable => return true,
                Inst::BinOp { op, nsw, nuw, .. } => {
                    if *nsw
                        || *nuw
                        || matches!(
                            op,
                            BinOp::SDiv
                                | BinOp::UDiv
                                | BinOp::SRem
                                | BinOp::URem
                                | BinOp::Shl
                                | BinOp::LShr
                                | BinOp::AShr
                        )
                    {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// Detects whether `loop_info` in `func` has closed-form induction variables suitable
/// for symbolic loop acceleration.
pub fn detect_induction(loop_info: &LoopInfo, func: &Function) -> Option<AcceleratedLoop> {
    if mutant!("M309", true, false) {
        return None;
    }
    detect_induction_in_blocks(loop_info, &func.blocks, 0)
}

fn detect_induction_in_blocks(
    loop_info: &LoopInfo,
    blocks: &[Block],
    accel_idx: u32,
) -> Option<AcceleratedLoop> {
    if mutant!("M309", true, false) {
        return None;
    }

    let header_blk = blocks.iter().find(|b| b.name == loop_info.header)?;
    let mut preheader_opt: Option<String> = None;
    let mut induction_vars: Vec<InductionVar> = Vec::new();

    for inst in &header_blk.insts {
        if let Inst::Phi {
            ty,
            incoming,
            result,
        } = inst
        {
            let Type::Int(w) = ty else {
                return None;
            };
            if incoming.len() != 2 {
                return None;
            }
            let (entry_pair, back_pair) = if incoming[0].1 == loop_info.back_src {
                (&incoming[1], &incoming[0])
            } else if incoming[1].1 == loop_info.back_src {
                (&incoming[0], &incoming[1])
            } else {
                return None;
            };
            if loop_info.body.contains(&entry_pair.1) {
                return None;
            }
            match &preheader_opt {
                None => preheader_opt = Some(entry_pair.1.clone()),
                Some(prev) if prev != &entry_pair.1 => return None,
                Some(_) => {}
            }
            let mut signed_step =
                match_constant_step(blocks, &loop_info.body, result, *w, &back_pair.0)?;
            if signed_step == 0 {
                return None;
            }
            if mutant!("M313", true, false) {
                if signed_step >= 0 {
                    signed_step += 1;
                } else {
                    signed_step -= 1;
                }
            }
            induction_vars.push(InductionVar {
                phi_name: result.clone(),
                width: *w,
                init_op: entry_pair.0.clone(),
                signed_step,
            });
        }
    }

    if induction_vars.is_empty() {
        return None;
    }
    let preheader = preheader_opt?;

    // Reject if any non-header block inside `body` defines a `Phi` (except previously accelerated merges).
    for b in blocks {
        if loop_info.body.contains(&b.name)
            && b.name != loop_info.header
            && !b.name.starts_with("accel")
            && b.insts.iter().any(|i| matches!(i, Inst::Phi { .. }))
        {
            return None;
        }
    }

    // Header terminator must branch between in-loop block and outside exit block.
    let Some(Inst::BrCond {
        cond: guard_cond_op,
        true_label,
        false_label,
    }) = header_blk.insts.last()
    else {
        return None;
    };
    let (body_on_true, exit_block) =
        if loop_info.body.contains(true_label) && !loop_info.body.contains(false_label) {
            (true, false_label.clone())
        } else if loop_info.body.contains(false_label) && !loop_info.body.contains(true_label) {
            (false, true_label.clone())
        } else {
            return None;
        };

    // Check internal body branches: allow unconditional edges, internal accelerated inner-loop branches,
    // or at most ONE early `break` to `exit_block`.
    let mut early_break: Option<(String, Operand, bool)> = None;
    for b in blocks {
        if !loop_info.body.contains(&b.name) || b.name == loop_info.header {
            continue;
        }
        match b.insts.last() {
            Some(Inst::BrUncond { dest }) => {
                if !loop_info.body.contains(dest) && dest != &exit_block {
                    return None;
                }
            }
            Some(Inst::BrCond {
                cond,
                true_label: tl,
                false_label: fl,
            }) => {
                if b.name.starts_with("accel")
                    && loop_info.body.contains(tl)
                    && loop_info.body.contains(fl)
                {
                    continue;
                }
                // Direct break edge or 1-block `if.then: br exit_block` trampoline
                let resolves_to_exit = |lbl: &str| -> bool {
                    if lbl == exit_block {
                        return true;
                    }
                    if let Some(tb) = blocks.iter().find(|x| x.name == lbl) {
                        if tb.insts.len() == 1
                            && matches!(tb.insts.first(), Some(Inst::BrUncond { dest }) if dest == &exit_block)
                        {
                            return true;
                        }
                    }
                    false
                };
                if early_break.is_some() {
                    return None;
                }
                if resolves_to_exit(tl) && loop_info.body.contains(fl) {
                    early_break = Some((b.name.clone(), cond.clone(), true));
                } else if resolves_to_exit(fl) && loop_info.body.contains(tl) {
                    early_break = Some((b.name.clone(), cond.clone(), false));
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    // Ensure no external block after `exit_block` uses an SSA local defined inside `body` OTHER than header `Phi`s.
    let header_phi_names: HashSet<String> = induction_vars
        .iter()
        .map(|iv| iv.phi_name.clone())
        .collect();
    let mut body_non_phi_defs: HashSet<String> = HashSet::new();
    for b in blocks {
        if loop_info.body.contains(&b.name) {
            for inst in &b.insts {
                if let Some(r) = inst.result() {
                    if !header_phi_names.contains(r) {
                        body_non_phi_defs.insert(r.to_string());
                    }
                }
            }
        }
    }
    for b in blocks {
        if !loop_info.body.contains(&b.name) {
            for inst in &b.insts {
                let mut used_outside = false;
                let check_op = |op: &Operand, bad: &mut bool| {
                    if let Operand::Local(n) = op {
                        if body_non_phi_defs.contains(n) {
                            *bad = true;
                        }
                    }
                };
                match inst {
                    Inst::BinOp { lhs, rhs, .. }
                    | Inst::ICmp { lhs, rhs, .. }
                    | Inst::MinMax { lhs, rhs, .. } => {
                        check_op(lhs, &mut used_outside);
                        check_op(rhs, &mut used_outside);
                    }
                    Inst::Trunc { val, .. }
                    | Inst::ZExt { val, .. }
                    | Inst::SExt { val, .. }
                    | Inst::Assume { cond: val }
                    | Inst::Load { ptr: val, .. } => check_op(val, &mut used_outside),
                    Inst::Store { val, ptr, .. } => {
                        check_op(val, &mut used_outside);
                        check_op(ptr, &mut used_outside);
                    }
                    Inst::GetElementPtr { base, indices, .. } => {
                        check_op(base, &mut used_outside);
                        for (iop, _) in indices {
                            check_op(iop, &mut used_outside);
                        }
                    }
                    Inst::Phi { incoming, .. } => {
                        for (iop, _) in incoming {
                            check_op(iop, &mut used_outside);
                        }
                    }
                    Inst::Ret {
                        value: Some((rop, _)),
                    } => check_op(rop, &mut used_outside),
                    _ => {}
                }
                if used_outside {
                    return None;
                }
            }
        }
    }

    let primary = &induction_vars[0];
    let array_effect = match detect_array_effect(
        blocks,
        &loop_info.body,
        &primary.phi_name,
        primary.signed_step,
    ) {
        Ok(eff) => eff,
        Err(()) => return None,
    };

    let ind_term = Term::var(primary.phi_name.clone(), Sort::BitVec(primary.width));
    let n_term = Term::var(format!("accel_N_{accel_idx}"), Sort::BitVec(primary.width));
    let step_mag = primary.signed_step.unsigned_abs() as u64;

    let mut body_effect = Vec::new();
    for iv in &induction_vars {
        let vt = Term::var(iv.phi_name.clone(), Sort::BitVec(iv.width));
        let nv = match iv.width.cmp(&primary.width) {
            std::cmp::Ordering::Equal => n_term.clone(),
            std::cmp::Ordering::Greater => {
                Term::ZeroExtend(iv.width - primary.width, Box::new(n_term.clone()))
            }
            std::cmp::Ordering::Less => Term::Extract(iv.width - 1, 0, Box::new(n_term.clone())),
        };
        let sm = iv.signed_step.unsigned_abs();
        let dt = Term::BVMul(Box::new(nv), Box::new(Term::bv_lit(sm, iv.width)));
        let next_t = if iv.signed_step >= 0 {
            Term::BVAdd(Box::new(vt.clone()), Box::new(dt))
        } else {
            Term::BVSub(Box::new(vt.clone()), Box::new(dt))
        };
        body_effect.push((vt, next_t));
    }

    let guard_formula = Formula::Var(format!("guard_{}", loop_info.header));

    Some(AcceleratedLoop {
        ind_var: ind_term,
        step: step_mag,
        signed_step: primary.signed_step,
        width: primary.width,
        n: n_term,
        guard: guard_formula,
        body_effect,
        touches_arrays: array_effect.is_some(),
        preheader,
        exit_block,
        body_on_true,
        guard_cond_op: guard_cond_op.clone(),
        early_break,
        induction_vars,
        array_effect,
    })
}

fn clone_pure_expr_chain(
    source_insts: &[Inst],
    phi_subst: &HashMap<String, Operand>,
    tag: &str,
) -> Vec<Inst> {
    let mut local_map: HashMap<String, Operand> = phi_subst.clone();
    let mut out = Vec::new();
    let map_op = |op: &Operand, m: &HashMap<String, Operand>| -> Operand {
        match op {
            Operand::Local(n) => m
                .get(n)
                .cloned()
                .unwrap_or_else(|| Operand::Local(n.clone())),
            other => other.clone(),
        }
    };
    for inst in source_insts {
        match inst {
            Inst::Phi { .. } | Inst::BrCond { .. } | Inst::BrUncond { .. } => {}
            Inst::BinOp {
                op,
                nsw,
                nuw,
                ty,
                lhs,
                rhs,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::BinOp {
                    op: *op,
                    nsw: *nsw,
                    nuw: *nuw,
                    ty: ty.clone(),
                    lhs: map_op(lhs, &local_map),
                    rhs: map_op(rhs, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            Inst::ICmp {
                pred,
                ty,
                lhs,
                rhs,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::ICmp {
                    pred: *pred,
                    ty: ty.clone(),
                    lhs: map_op(lhs, &local_map),
                    rhs: map_op(rhs, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            Inst::Select {
                ty,
                cond,
                t,
                f,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::Select {
                    ty: ty.clone(),
                    cond: map_op(cond, &local_map),
                    t: map_op(t, &local_map),
                    f: map_op(f, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            Inst::Trunc {
                from,
                to,
                val,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::Trunc {
                    from: from.clone(),
                    to: to.clone(),
                    val: map_op(val, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            Inst::ZExt {
                from,
                to,
                val,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::ZExt {
                    from: from.clone(),
                    to: to.clone(),
                    val: map_op(val, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            Inst::SExt {
                from,
                to,
                val,
                result,
            } => {
                let nr = format!("{result}.{tag}");
                out.push(Inst::SExt {
                    from: from.clone(),
                    to: to.clone(),
                    val: map_op(val, &local_map),
                    result: nr.clone(),
                });
                local_map.insert(result.clone(), Operand::Local(nr));
            }
            _ => {}
        }
    }
    out
}

fn emit_guard_val(
    out: &mut Vec<Inst>,
    header_insts: &[Inst],
    phi_subst: &HashMap<String, Operand>,
    guard_cond_op: &Operand,
    body_on_true: bool,
    tag: &str,
) -> Operand {
    out.extend(clone_pure_expr_chain(header_insts, phi_subst, tag));
    let raw = match guard_cond_op {
        Operand::Local(n) => phi_subst
            .get(n)
            .cloned()
            .unwrap_or_else(|| Operand::Local(format!("{n}.{tag}"))),
        other => other.clone(),
    };
    if body_on_true {
        raw
    } else {
        let inv = format!("__accel_ginv.{tag}");
        out.push(Inst::ICmp {
            pred: ICmpPred::Eq,
            ty: Type::Int(1),
            lhs: raw,
            rhs: Operand::ConstBool(false),
            result: inv.clone(),
        });
        Operand::Local(inv)
    }
}

fn emit_step_value(
    out: &mut Vec<Inst>,
    iv: &InductionVar,
    count_op: &Operand,
    count_w: u32,
    tag: &str,
) -> Operand {
    let cnt_coerced = match count_w.cmp(&iv.width) {
        std::cmp::Ordering::Equal => count_op.clone(),
        std::cmp::Ordering::Less => {
            let ext = format!("__accel_cext.{}.{tag}", iv.phi_name);
            out.push(Inst::ZExt {
                from: Type::Int(count_w),
                to: Type::Int(iv.width),
                val: count_op.clone(),
                result: ext.clone(),
            });
            Operand::Local(ext)
        }
        std::cmp::Ordering::Greater => {
            let tr = format!("__accel_ctrn.{}.{tag}", iv.phi_name);
            out.push(Inst::Trunc {
                from: Type::Int(count_w),
                to: Type::Int(iv.width),
                val: count_op.clone(),
                result: tr.clone(),
            });
            Operand::Local(tr)
        }
    };
    let mag = iv.signed_step.unsigned_abs() as i128;
    let prod = format!("__accel_mul.{}.{tag}", iv.phi_name);
    out.push(Inst::BinOp {
        op: BinOp::Mul,
        nsw: false,
        nuw: false,
        ty: Type::Int(iv.width),
        lhs: cnt_coerced,
        rhs: Operand::ConstInt(mag),
        result: prod.clone(),
    });
    let res = format!("__accel_val.{}.{tag}", iv.phi_name);
    out.push(Inst::BinOp {
        op: if iv.signed_step >= 0 {
            BinOp::Add
        } else {
            BinOp::Sub
        },
        nsw: false,
        nuw: false,
        ty: Type::Int(iv.width),
        lhs: iv.init_op.clone(),
        rhs: Operand::Local(prod),
        result: res.clone(),
    });
    Operand::Local(res)
}

fn emit_coerce_u64(out: &mut Vec<Inst>, op: &Operand, w: u32, name: &str) -> Operand {
    match w.cmp(&64) {
        std::cmp::Ordering::Equal => op.clone(),
        std::cmp::Ordering::Less => {
            out.push(Inst::ZExt {
                from: Type::Int(w),
                to: Type::Int(64),
                val: op.clone(),
                result: name.to_string(),
            });
            Operand::Local(name.to_string())
        }
        std::cmp::Ordering::Greater => {
            out.push(Inst::Trunc {
                from: Type::Int(w),
                to: Type::Int(64),
                val: op.clone(),
                result: name.to_string(),
            });
            Operand::Local(name.to_string())
        }
    }
}

fn rewrite_accelerated_loop(
    blocks: &[Block],
    lp: &LoopInfo,
    accel: &AcceleratedLoop,
    accel_idx: u32,
) -> Vec<Block> {
    let Some(header_blk) = blocks.iter().find(|b| b.name == lp.header) else {
        return blocks.to_vec();
    };
    let pfx = format!("accel{accel_idx}");
    // Fast flat single-block encoding when there is no early `break`:
    // eliminates the `zero` vs `pos` CFG diamond so array acceleration stays 100% flat (`QF_BV`)!
    if accel.early_break.is_none() {
        let flat_lbl = format!("{pfx}.flat");
        let w = accel.width;
        let mut insts = Vec::new();
        let init_subst: HashMap<String, Operand> = accel
            .induction_vars
            .iter()
            .map(|iv| (iv.phi_name.clone(), iv.init_op.clone()))
            .collect();
        let g0_op = emit_guard_val(
            &mut insts,
            &header_blk.insts,
            &init_subst,
            &accel.guard_cond_op,
            accel.body_on_true,
            &format!("{pfx}_g0"),
        );

        let n_name = format!("{pfx}.N");
        insts.push(Inst::Call {
            ret_ty: Type::Int(w),
            callee: "__probare_sym_bv".to_string(),
            args: vec![(Operand::ConstInt(i128::from(accel_idx * 8)), Type::Int(32))],
            result: Some(n_name.clone()),
        });
        let n_eq_0 = format!("{pfx}.n_eq_0");
        insts.push(Inst::ICmp {
            pred: ICmpPred::Eq,
            ty: Type::Int(w),
            lhs: Operand::Local(n_name.clone()),
            rhs: Operand::ConstInt(0),
            result: n_eq_0.clone(),
        });
        let n_gt_0 = format!("{pfx}.n_gt_0");
        insts.push(Inst::ICmp {
            pred: ICmpPred::Ugt,
            ty: Type::Int(w),
            lhs: Operand::Local(n_name.clone()),
            rhs: Operand::ConstInt(0),
            result: n_gt_0.clone(),
        });
        let mut pos_conj: Vec<Operand> = vec![Operand::Local(n_gt_0)];

        if mutant!("M310", true, false) {
            let half_bound: i128 = 1i128 << (w.saturating_sub(1).min(62));
            let m310_cmp = format!("{pfx}.m310");
            insts.push(Inst::ICmp {
                pred: ICmpPred::Ult,
                ty: Type::Int(w),
                lhs: Operand::Local(n_name.clone()),
                rhs: Operand::ConstInt(half_bound),
                result: m310_cmp.clone(),
            });
            pos_conj.push(Operand::Local(m310_cmp));
        }

        let n_minus_1 = format!("{pfx}.nm1");
        insts.push(Inst::BinOp {
            op: BinOp::Sub,
            nsw: false,
            nuw: false,
            ty: Type::Int(w),
            lhs: Operand::Local(n_name.clone()),
            rhs: Operand::ConstInt(1),
            result: n_minus_1.clone(),
        });

        if w <= 64 {
            let ext_w = (w * 2).clamp(16, 128);
            let nm1_ext = format!("{pfx}.nm1_ext");
            insts.push(Inst::ZExt {
                from: Type::Int(w),
                to: Type::Int(ext_w),
                val: Operand::Local(n_minus_1.clone()),
                result: nm1_ext.clone(),
            });
            let span_ext = format!("{pfx}.span_ext");
            insts.push(Inst::BinOp {
                op: BinOp::Mul,
                nsw: false,
                nuw: false,
                ty: Type::Int(ext_w),
                lhs: Operand::Local(nm1_ext),
                rhs: Operand::ConstInt(i128::from(accel.step.max(1))),
                result: span_ext.clone(),
            });
            let two_pow_w: i128 = if w < 64 {
                1i128 << w
            } else {
                i128::from(u64::MAX)
            };
            let nowrap_ok = format!("{pfx}.nowrap");
            insts.push(Inst::ICmp {
                pred: if w < 64 { ICmpPred::Ult } else { ICmpPred::Ule },
                ty: Type::Int(ext_w),
                lhs: Operand::Local(span_ext),
                rhs: Operand::ConstInt(two_pow_w),
                result: nowrap_ok.clone(),
            });
            pos_conj.push(Operand::Local(nowrap_ok));
        }

        let mut last_subst = HashMap::new();
        let mut after_subst = HashMap::new();
        for iv in &accel.induction_vars {
            let v_last = emit_step_value(
                &mut insts,
                iv,
                &Operand::Local(n_minus_1.clone()),
                w,
                &format!("{pfx}_last"),
            );
            let v_after = emit_step_value(
                &mut insts,
                iv,
                &Operand::Local(n_name.clone()),
                w,
                &format!("{pfx}_after"),
            );
            last_subst.insert(iv.phi_name.clone(), v_last);
            after_subst.insert(iv.phi_name.clone(), v_after);
        }

        let g_last = emit_guard_val(
            &mut insts,
            &header_blk.insts,
            &last_subst,
            &accel.guard_cond_op,
            accel.body_on_true,
            &format!("{pfx}_glast"),
        );
        pos_conj.push(g_last);

        if !mutant!("M311", true, false) {
            let g_after = emit_guard_val(
                &mut insts,
                &header_blk.insts,
                &after_subst,
                &accel.guard_cond_op,
                accel.body_on_true,
                &format!("{pfx}_gafter"),
            );
            let not_gafter = format!("{pfx}.not_gafter");
            insts.push(Inst::ICmp {
                pred: ICmpPred::Eq,
                ty: Type::Int(1),
                lhs: g_after,
                rhs: Operand::ConstBool(false),
                result: not_gafter.clone(),
            });
            pos_conj.push(Operand::Local(not_gafter));
        }

        let mut pos_acc = pos_conj[0].clone();
        for (idx, next_c) in pos_conj.iter().enumerate().skip(1) {
            let and_name = format!("{pfx}.pand_{idx}");
            insts.push(Inst::BinOp {
                op: BinOp::And,
                nsw: false,
                nuw: false,
                ty: Type::Int(1),
                lhs: pos_acc,
                rhs: next_c.clone(),
                result: and_name.clone(),
            });
            pos_acc = Operand::Local(and_name);
        }

        let full_cond = format!("{pfx}.valid");
        insts.push(Inst::Select {
            ty: Type::Int(1),
            cond: g0_op,
            t: pos_acc,
            f: Operand::Local(n_eq_0),
            result: full_cond.clone(),
        });
        insts.push(Inst::Assume {
            cond: Operand::Local(full_cond),
        });

        // Bind original header `Phi` names directly to `init + N * step`!
        for iv in &accel.induction_vars {
            let v_fin = after_subst
                .get(&iv.phi_name)
                .cloned()
                .unwrap_or_else(|| iv.init_op.clone());
            insts.push(Inst::BinOp {
                op: BinOp::Add,
                nsw: false,
                nuw: false,
                ty: Type::Int(iv.width),
                lhs: v_fin,
                rhs: Operand::ConstInt(0),
                result: iv.phi_name.clone(),
            });
        }

        if let Some(ref arr_eff) = accel.array_effect {
            let primary = &accel.induction_vars[0];
            let start64 = emit_coerce_u64(
                &mut insts,
                &primary.init_op,
                primary.width,
                &format!("{pfx}.start64"),
            );
            let n64 = emit_coerce_u64(
                &mut insts,
                &Operand::Local(n_name),
                w,
                &format!("{pfx}.n64"),
            );
            match arr_eff {
                ArrayLoopEffect::ConstantFill {
                    arr_name,
                    elem_bytes,
                    fill_val,
                    elem_width,
                } => {
                    let val64 =
                        emit_coerce_u64(&mut insts, fill_val, *elem_width, &format!("{pfx}.v64"));
                    insts.push(Inst::Call {
                        ret_ty: Type::Void,
                        callee: "__probare_accel_array_fill".to_string(),
                        args: vec![
                            (Operand::Local(arr_name.clone()), Type::Ptr),
                            (Operand::ConstInt(*elem_bytes as i128), Type::Int(64)),
                            (start64, Type::Int(64)),
                            (n64, Type::Int(64)),
                            (val64, Type::Int(64)),
                            (Operand::ConstInt(i128::from(*elem_width)), Type::Int(32)),
                        ],
                        result: None,
                    });
                }
                ArrayLoopEffect::LinearRecurrence {
                    arr_name,
                    elem_bytes,
                    delta,
                    elem_width,
                    ..
                } => {
                    insts.push(Inst::Call {
                        ret_ty: Type::Void,
                        callee: "__probare_accel_array_rec".to_string(),
                        args: vec![
                            (Operand::Local(arr_name.clone()), Type::Ptr),
                            (Operand::ConstInt(*elem_bytes as i128), Type::Int(64)),
                            (start64, Type::Int(64)),
                            (n64, Type::Int(64)),
                            (Operand::ConstInt(*delta), Type::Int(64)),
                            (Operand::ConstInt(i128::from(*elem_width)), Type::Int(32)),
                        ],
                        result: None,
                    });
                }
            }
        }

        insts.push(Inst::BrUncond {
            dest: accel.exit_block.clone(),
        });
        let flat_blk = Block {
            name: flat_lbl.clone(),
            insts,
        };

        let mut out_blocks = Vec::new();
        for b in blocks {
            if lp.body.contains(&b.name) {
                continue;
            }
            let mut new_b = b.clone();
            if new_b.name == accel.preheader {
                if let Some(last) = new_b.insts.last_mut() {
                    match last {
                        Inst::BrUncond { dest } if *dest == lp.header => {
                            *dest = flat_lbl.clone();
                        }
                        Inst::BrCond {
                            true_label,
                            false_label,
                            ..
                        } => {
                            if *true_label == lp.header {
                                *true_label = flat_lbl.clone();
                            }
                            if *false_label == lp.header {
                                *false_label = flat_lbl.clone();
                            }
                        }
                        _ => {}
                    }
                }
                out_blocks.push(new_b);
                out_blocks.push(flat_blk.clone());
                continue;
            }
            if new_b.name == accel.exit_block {
                for inst in &mut new_b.insts {
                    if let Inst::Phi { incoming, .. } = inst {
                        let mut collapsed = Vec::new();
                        let mut saw_loop_edge = false;
                        for (v, from_b) in incoming.iter() {
                            if lp.body.contains(from_b) {
                                if !saw_loop_edge {
                                    collapsed.push((v.clone(), flat_lbl.clone()));
                                    saw_loop_edge = true;
                                }
                            } else {
                                collapsed.push((v.clone(), from_b.clone()));
                            }
                        }
                        *incoming = collapsed;
                    }
                }
            }
            out_blocks.push(new_b);
        }
        return out_blocks;
    }

    let dispatch_lbl = format!("{pfx}.dispatch");
    let zero_lbl = format!("{pfx}.zero");
    let pos_lbl = format!("{pfx}.pos");
    let brk_lbl = format!("{pfx}.brk");
    let merge_lbl = format!("{pfx}.merge");

    // 1. Dispatch block: evaluates G(init)
    let mut disp_insts = Vec::new();
    let init_subst: HashMap<String, Operand> = accel
        .induction_vars
        .iter()
        .map(|iv| (iv.phi_name.clone(), iv.init_op.clone()))
        .collect();
    let g0_op = emit_guard_val(
        &mut disp_insts,
        &header_blk.insts,
        &init_subst,
        &accel.guard_cond_op,
        accel.body_on_true,
        &format!("{pfx}_g0"),
    );

    // If loop has an early break, choose symbolically between normal exit and break exit when G(init) holds.
    let enter_lbl = if accel.early_break.is_some() {
        format!("{pfx}.split")
    } else {
        pos_lbl.clone()
    };
    disp_insts.push(Inst::BrCond {
        cond: g0_op,
        true_label: enter_lbl.clone(),
        false_label: zero_lbl.clone(),
    });

    // 2. Zero-iteration block (`!G(init)`): jumps straight to merge with `init` values.
    let zero_blk = Block {
        name: zero_lbl.clone(),
        insts: vec![Inst::BrUncond {
            dest: merge_lbl.clone(),
        }],
    };

    // Optional split block between normal header-exit and early `break` exit
    let mut extra_blocks = Vec::new();
    if accel.early_break.is_some() {
        let take_brk = format!("{pfx}.take_brk");
        extra_blocks.push(Block {
            name: enter_lbl,
            insts: vec![
                Inst::Call {
                    ret_ty: Type::Int(1),
                    callee: "__probare_sym_bv".to_string(),
                    args: vec![(
                        Operand::ConstInt(i128::from(accel_idx * 8 + 3)),
                        Type::Int(32),
                    )],
                    result: Some(take_brk.clone()),
                },
                Inst::BrCond {
                    cond: Operand::Local(take_brk),
                    true_label: brk_lbl.clone(),
                    false_label: pos_lbl.clone(),
                },
            ],
        });
    }

    // 3. Positive-iteration header-exit block (`N > 0`)
    let w = accel.width;
    let mut pos_insts = Vec::new();
    let n_name = format!("{pfx}.N");
    pos_insts.push(Inst::Call {
        ret_ty: Type::Int(w),
        callee: "__probare_sym_bv".to_string(),
        args: vec![(Operand::ConstInt(i128::from(accel_idx * 8)), Type::Int(32))],
        result: Some(n_name.clone()),
    });
    let n_gt_0 = format!("{pfx}.n_gt_0");
    pos_insts.push(Inst::ICmp {
        pred: ICmpPred::Ugt,
        ty: Type::Int(w),
        lhs: Operand::Local(n_name.clone()),
        rhs: Operand::ConstInt(0),
        result: n_gt_0.clone(),
    });
    pos_insts.push(Inst::Assume {
        cond: Operand::Local(n_gt_0),
    });

    if mutant!("M310", true, false) {
        let half_bound: i128 = 1i128 << (w.saturating_sub(1).min(62));
        let m310_cmp = format!("{pfx}.m310");
        pos_insts.push(Inst::ICmp {
            pred: ICmpPred::Ult,
            ty: Type::Int(w),
            lhs: Operand::Local(n_name.clone()),
            rhs: Operand::ConstInt(half_bound),
            result: m310_cmp.clone(),
        });
        pos_insts.push(Inst::Assume {
            cond: Operand::Local(m310_cmp),
        });
    }

    let n_minus_1 = format!("{pfx}.nm1");
    pos_insts.push(Inst::BinOp {
        op: BinOp::Sub,
        nsw: false,
        nuw: false,
        ty: Type::Int(w),
        lhs: Operand::Local(n_name.clone()),
        rhs: Operand::ConstInt(1),
        result: n_minus_1.clone(),
    });

    // Prevent spurious multi-wrap around 2^w (`zext(N - 1) * zext(step) < 2^w`)
    if w <= 64 {
        let ext_w = (w * 2).clamp(16, 128);
        let nm1_ext = format!("{pfx}.nm1_ext");
        pos_insts.push(Inst::ZExt {
            from: Type::Int(w),
            to: Type::Int(ext_w),
            val: Operand::Local(n_minus_1.clone()),
            result: nm1_ext.clone(),
        });
        let span_ext = format!("{pfx}.span_ext");
        pos_insts.push(Inst::BinOp {
            op: BinOp::Mul,
            nsw: false,
            nuw: false,
            ty: Type::Int(ext_w),
            lhs: Operand::Local(nm1_ext),
            rhs: Operand::ConstInt(i128::from(accel.step.max(1))),
            result: span_ext.clone(),
        });
        let two_pow_w: i128 = if w < 64 {
            1i128 << w
        } else {
            i128::from(u64::MAX)
        };
        let nowrap_ok = format!("{pfx}.nowrap");
        pos_insts.push(Inst::ICmp {
            pred: if w < 64 { ICmpPred::Ult } else { ICmpPred::Ule },
            ty: Type::Int(ext_w),
            lhs: Operand::Local(span_ext),
            rhs: Operand::ConstInt(two_pow_w),
            result: nowrap_ok.clone(),
        });
        pos_insts.push(Inst::Assume {
            cond: Operand::Local(nowrap_ok),
        });
    }

    let mut last_subst = HashMap::new();
    let mut after_subst = HashMap::new();
    for iv in &accel.induction_vars {
        let v_last = emit_step_value(
            &mut pos_insts,
            iv,
            &Operand::Local(n_minus_1.clone()),
            w,
            &format!("{pfx}_last"),
        );
        let v_after = emit_step_value(
            &mut pos_insts,
            iv,
            &Operand::Local(n_name.clone()),
            w,
            &format!("{pfx}_after"),
        );
        last_subst.insert(iv.phi_name.clone(), v_last);
        after_subst.insert(iv.phi_name.clone(), v_after);
    }

    let g_last = emit_guard_val(
        &mut pos_insts,
        &header_blk.insts,
        &last_subst,
        &accel.guard_cond_op,
        accel.body_on_true,
        &format!("{pfx}_glast"),
    );
    pos_insts.push(Inst::Assume { cond: g_last });

    if !mutant!("M311", true, false) {
        let g_after = emit_guard_val(
            &mut pos_insts,
            &header_blk.insts,
            &after_subst,
            &accel.guard_cond_op,
            accel.body_on_true,
            &format!("{pfx}_gafter"),
        );
        let not_gafter = format!("{pfx}.not_gafter");
        pos_insts.push(Inst::ICmp {
            pred: ICmpPred::Eq,
            ty: Type::Int(1),
            lhs: g_after,
            rhs: Operand::ConstBool(false),
            result: not_gafter.clone(),
        });
        pos_insts.push(Inst::Assume {
            cond: Operand::Local(not_gafter),
        });
    }

    // Apply accelerated array effect on `pos` exit path if present.
    if let Some(ref arr_eff) = accel.array_effect {
        let primary = &accel.induction_vars[0];
        let start64 = emit_coerce_u64(
            &mut pos_insts,
            &primary.init_op,
            primary.width,
            &format!("{pfx}.start64"),
        );
        let n64 = emit_coerce_u64(
            &mut pos_insts,
            &Operand::Local(n_name.clone()),
            w,
            &format!("{pfx}.n64"),
        );
        match arr_eff {
            ArrayLoopEffect::ConstantFill {
                arr_name,
                elem_bytes,
                fill_val,
                elem_width,
            } => {
                let val64 =
                    emit_coerce_u64(&mut pos_insts, fill_val, *elem_width, &format!("{pfx}.v64"));
                pos_insts.push(Inst::Call {
                    ret_ty: Type::Void,
                    callee: "__probare_accel_array_fill".to_string(),
                    args: vec![
                        (Operand::Local(arr_name.clone()), Type::Ptr),
                        (Operand::ConstInt(*elem_bytes as i128), Type::Int(64)),
                        (start64, Type::Int(64)),
                        (n64, Type::Int(64)),
                        (val64, Type::Int(64)),
                        (Operand::ConstInt(i128::from(*elem_width)), Type::Int(32)),
                    ],
                    result: None,
                });
            }
            ArrayLoopEffect::LinearRecurrence {
                arr_name,
                elem_bytes,
                delta,
                elem_width,
                ..
            } => {
                pos_insts.push(Inst::Call {
                    ret_ty: Type::Void,
                    callee: "__probare_accel_array_rec".to_string(),
                    args: vec![
                        (Operand::Local(arr_name.clone()), Type::Ptr),
                        (Operand::ConstInt(*elem_bytes as i128), Type::Int(64)),
                        (start64, Type::Int(64)),
                        (n64, Type::Int(64)),
                        (Operand::ConstInt(*delta), Type::Int(64)),
                        (Operand::ConstInt(i128::from(*elem_width)), Type::Int(32)),
                    ],
                    result: None,
                });
            }
        }
    }

    pos_insts.push(Inst::BrUncond {
        dest: merge_lbl.clone(),
    });
    let pos_blk = Block {
        name: pos_lbl.clone(),
        insts: pos_insts,
    };

    // 4. Optional early `break` exit block (`G(v_m) && B(v_m)`)
    let mut brk_subst = HashMap::new();
    let mut dead_trampolines: HashSet<String> = HashSet::new();
    if let Some((ref brk_blk_name, ref brk_cond_op, brk_on_true)) = accel.early_break {
        if let Some(orig_b) = blocks.iter().find(|x| x.name == *brk_blk_name) {
            if let Some(Inst::BrCond {
                true_label: tl,
                false_label: fl,
                ..
            }) = orig_b.insts.last()
            {
                let tramp_cand = if brk_on_true { tl } else { fl };
                if tramp_cand != &accel.exit_block && !lp.body.contains(tramp_cand) {
                    let used_outside = blocks.iter().any(|ob| {
                        !lp.body.contains(&ob.name)
                            && ob.name != *tramp_cand
                            && match ob.insts.last() {
                                Some(Inst::BrUncond { dest }) => dest == tramp_cand,
                                Some(Inst::BrCond {
                                    true_label: otl,
                                    false_label: ofl,
                                    ..
                                }) => otl == tramp_cand || ofl == tramp_cand,
                                _ => false,
                            }
                    });
                    if !used_outside {
                        dead_trampolines.insert(tramp_cand.clone());
                    }
                }
            }
        }
        let mut b_insts = Vec::new();
        let m_name = format!("{pfx}.M");
        b_insts.push(Inst::Call {
            ret_ty: Type::Int(w),
            callee: "__probare_sym_bv".to_string(),
            args: vec![(
                Operand::ConstInt(i128::from(accel_idx * 8 + 4)),
                Type::Int(32),
            )],
            result: Some(m_name.clone()),
        });
        if w <= 64 {
            let ext_w = (w * 2).clamp(16, 128);
            let m_ext = format!("{pfx}.m_ext");
            b_insts.push(Inst::ZExt {
                from: Type::Int(w),
                to: Type::Int(ext_w),
                val: Operand::Local(m_name.clone()),
                result: m_ext.clone(),
            });
            let m_span = format!("{pfx}.m_span");
            b_insts.push(Inst::BinOp {
                op: BinOp::Mul,
                nsw: false,
                nuw: false,
                ty: Type::Int(ext_w),
                lhs: Operand::Local(m_ext),
                rhs: Operand::ConstInt(i128::from(accel.step.max(1))),
                result: m_span.clone(),
            });
            let two_pow_w: i128 = if w < 64 {
                1i128 << w
            } else {
                i128::from(u64::MAX)
            };
            let m_nowrap = format!("{pfx}.m_nowrap");
            b_insts.push(Inst::ICmp {
                pred: if w < 64 { ICmpPred::Ult } else { ICmpPred::Ule },
                ty: Type::Int(ext_w),
                lhs: Operand::Local(m_span),
                rhs: Operand::ConstInt(two_pow_w),
                result: m_nowrap.clone(),
            });
            b_insts.push(Inst::Assume {
                cond: Operand::Local(m_nowrap),
            });
        }
        for iv in &accel.induction_vars {
            let vm = emit_step_value(
                &mut b_insts,
                iv,
                &Operand::Local(m_name.clone()),
                w,
                &format!("{pfx}_brk"),
            );
            brk_subst.insert(iv.phi_name.clone(), vm);
        }
        let gm = emit_guard_val(
            &mut b_insts,
            &header_blk.insts,
            &brk_subst,
            &accel.guard_cond_op,
            accel.body_on_true,
            &format!("{pfx}_gm"),
        );
        b_insts.push(Inst::Assume { cond: gm });

        if let Some(orig_brk_blk) = blocks.iter().find(|x| x.name == *brk_blk_name) {
            let bm = emit_guard_val(
                &mut b_insts,
                &orig_brk_blk.insts,
                &brk_subst,
                brk_cond_op,
                brk_on_true,
                &format!("{pfx}_bm"),
            );
            b_insts.push(Inst::Assume { cond: bm });
        }
        b_insts.push(Inst::BrUncond {
            dest: merge_lbl.clone(),
        });
        extra_blocks.push(Block {
            name: brk_lbl.clone(),
            insts: b_insts,
        });
    }

    // 5. Merge block defining original header `Phi` names for downstream `exit_block` uses!
    let mut merge_insts = Vec::new();
    for iv in &accel.induction_vars {
        let mut inc = vec![
            (iv.init_op.clone(), zero_lbl.clone()),
            (
                after_subst
                    .get(&iv.phi_name)
                    .cloned()
                    .unwrap_or_else(|| iv.init_op.clone()),
                pos_lbl.clone(),
            ),
        ];
        if accel.early_break.is_some() {
            inc.push((
                brk_subst
                    .get(&iv.phi_name)
                    .cloned()
                    .unwrap_or_else(|| iv.init_op.clone()),
                brk_lbl.clone(),
            ));
        }
        merge_insts.push(Inst::Phi {
            ty: Type::Int(iv.width),
            incoming: inc,
            result: iv.phi_name.clone(),
        });
    }
    merge_insts.push(Inst::BrUncond {
        dest: accel.exit_block.clone(),
    });
    let merge_blk = Block {
        name: merge_lbl.clone(),
        insts: merge_insts,
    };

    // Assemble updated block list: redirect preheader -> dispatch_lbl, rewrite exit_block incoming Phis -> merge_lbl.
    let mut out_blocks = Vec::new();
    for b in blocks {
        if lp.body.contains(&b.name) || dead_trampolines.contains(&b.name) {
            continue;
        }
        let mut new_b = b.clone();
        if new_b.name == accel.preheader {
            if let Some(last) = new_b.insts.last_mut() {
                match last {
                    Inst::BrUncond { dest } if *dest == lp.header => {
                        *dest = dispatch_lbl.clone();
                    }
                    Inst::BrCond {
                        true_label,
                        false_label,
                        ..
                    } => {
                        if *true_label == lp.header {
                            *true_label = dispatch_lbl.clone();
                        }
                        if *false_label == lp.header {
                            *false_label = dispatch_lbl.clone();
                        }
                    }
                    _ => {}
                }
            }
            out_blocks.push(new_b);
            out_blocks.push(Block {
                name: dispatch_lbl.clone(),
                insts: disp_insts.clone(),
            });
            out_blocks.extend(extra_blocks.clone());
            out_blocks.push(zero_blk.clone());
            out_blocks.push(pos_blk.clone());
            out_blocks.push(merge_blk.clone());
            continue;
        }
        if new_b.name == accel.exit_block {
            for inst in &mut new_b.insts {
                if let Inst::Phi { incoming, .. } = inst {
                    let mut collapsed = Vec::new();
                    let mut saw_loop_edge = false;
                    for (v, from_b) in incoming.iter() {
                        if lp.body.contains(from_b) || dead_trampolines.contains(from_b) {
                            if !saw_loop_edge {
                                collapsed.push((v.clone(), merge_lbl.clone()));
                                saw_loop_edge = true;
                            }
                        } else {
                            collapsed.push((v.clone(), from_b.clone()));
                        }
                    }
                    *incoming = collapsed;
                }
            }
        }
        out_blocks.push(new_b);
    }
    out_blocks
}

/// Accelerates natural loops in `func` (innermost first), falling back cleanly to
/// `K`-unrolling (`k_fallback`) for any loop whose body or step is not closed-form.
pub fn accelerate_or_unroll_function(func: &Function, k_fallback: u64) -> LlvmResult<Function> {
    if !func_has_safety_targets(func) {
        return crate::unroll::unroll_function(func, k_fallback);
    }

    let mut blocks = func.blocks.clone();
    let mut copies: u64 = 1;
    let mut accelerated_count: u32 = 0;

    while let Some((header, back_src, body)) = find_innermost_loop_pub(&blocks) {
        let linfo = LoopInfo {
            header,
            back_src,
            body,
        };
        let allow_accel = !(accelerated_count >= 1 && mutant!("M312", true, false));
        if allow_accel {
            if let Some(accel) = detect_induction_in_blocks(&linfo, &blocks, accelerated_count) {
                blocks = rewrite_accelerated_loop(&blocks, &linfo, &accel, accelerated_count);
                accelerated_count += 1;
                continue;
            }
        }
        copies = copies.saturating_mul(k_fallback);
        if copies > MAX_UNROLL_COPIES {
            return Err(crate::error::LlvmError::Unsupported {
                construct: "loop_nest_too_large".to_string(),
                line: 0,
            });
        }
        blocks = unroll_single_pub(
            &blocks,
            &linfo.header,
            &linfo.back_src,
            &linfo.body,
            k_fallback,
        )?;
    }

    Ok(Function {
        name: func.name.clone(),
        ret_ty: func.ret_ty.clone(),
        params: func.params.clone(),
        param_addrspaces: func.param_addrspaces.clone(),
        blocks,
        preconditions: func.preconditions.clone(),
        concurrent_peers: func.concurrent_peers.clone(),
        inst_dbg: func.inst_dbg.clone(),
        inst_ranges: func.inst_ranges.clone(),
        assumptions: func.assumptions.clone(),
    })
}
