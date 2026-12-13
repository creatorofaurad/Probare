//! Bounded loop unrolling (playbook T7, decision D8).
//!
//! Detects natural loops (back-edges to a dominating header), unrolls each loop
//! `K` times (innermost first), and replaces the `K`-th back-edge with an
//! [`Inst::Unwind`] assertion. The resulting CFG is acyclic, so the ordinary T5
//! lowering applies unchanged.

use std::collections::{HashMap, HashSet};

use crate::error::{LlvmError, LlvmResult};
use crate::ir::{Block, Function, Inst, Operand};

/// Maximum number of unrolled loop copies before a loop nest is rejected.
pub const MAX_UNROLL_COPIES: u64 = 4096;

/// A detected natural loop.
struct Loop {
    /// Header block name.
    header: String,
    /// Back-edge source block name.
    back_src: String,
    /// Loop body block names (including the header).
    body: HashSet<String>,
}

/// Builds successor and predecessor maps for a block list.
fn cfg_maps(blocks: &[Block]) -> (HashMap<String, Vec<String>>, HashMap<String, Vec<String>>) {
    let mut succs: HashMap<String, Vec<String>> = HashMap::new();
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();
    for b in blocks {
        let mut targets = Vec::new();
        if let Some(last) = b.insts.last() {
            match last {
                Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    targets.push(true_label.clone());
                    targets.push(false_label.clone());
                }
                Inst::BrUncond { dest } => targets.push(dest.clone()),
                _ => {}
            }
        }
        for t in &targets {
            preds.entry(t.clone()).or_default().push(b.name.clone());
        }
        succs.insert(b.name.clone(), targets);
    }
    (succs, preds)
}

/// Computes the dominator set of every block (iterative dataflow).
fn dominators(blocks: &[Block]) -> HashMap<String, HashSet<String>> {
    let (succs, preds) = cfg_maps(blocks);
    let entry = blocks[0].name.clone();
    let all: HashSet<String> = blocks.iter().map(|b| b.name.clone()).collect();

    let mut dom: HashMap<String, HashSet<String>> = HashMap::new();
    dom.insert(entry.clone(), {
        let mut s = HashSet::new();
        s.insert(entry.clone());
        s
    });
    for b in blocks.iter().skip(1) {
        dom.insert(b.name.clone(), all.clone());
    }

    let mut changed = true;
    while changed {
        changed = false;
        for b in blocks.iter().skip(1) {
            let pred_list = preds.get(&b.name).cloned().unwrap_or_default();
            let mut new_set: Option<HashSet<String>> = None;
            for p in &pred_list {
                if let Some(pdom) = dom.get(p) {
                    new_set = Some(match new_set {
                        None => pdom.clone(),
                        Some(s) => s.intersection(pdom).cloned().collect(),
                    });
                }
            }
            let mut merged = new_set.unwrap_or_default();
            merged.insert(b.name.clone());
            if dom.get(&b.name) != Some(&merged) {
                dom.insert(b.name.clone(), merged);
                changed = true;
            }
        }
        let _ = succs;
    }
    dom
}

/// Finds back-edges `(back_src -> header)` where `header` dominates `back_src`.
fn find_back_edges(blocks: &[Block]) -> Vec<(String, String)> {
    let dom = dominators(blocks);
    let (succs, _) = cfg_maps(blocks);
    let mut out = Vec::new();
    for b in blocks {
        if let Some(targets) = succs.get(&b.name) {
            for t in targets {
                // Back-edge: target dominates source.
                if let Some(dset) = dom.get(&b.name) {
                    if dset.contains(t) {
                        out.push((b.name.clone(), t.clone()));
                    }
                }
            }
        }
    }
    out
}

/// Computes the natural loop body for a back-edge `(back_src -> header)`.
///
/// Backward reachability from `back_src` (the textbook definition) finds every
/// block on a path to the back-edge. After an inner loop has been unrolled, its
/// final copy's back-edge becomes an [`Inst::Unwind`] terminator, which leaves
/// that tail block (and any block that only reaches it) off every path to
/// `back_src` and therefore outside the backward set — even though it still
/// executes on each outer iteration. A forward closure re-adds those
/// header-dominated tail blocks that reach an `Unwind` terminator.
fn natural_loop(blocks: &[Block], header: &str, back_src: &str) -> HashSet<String> {
    let (succs, preds) = cfg_maps(blocks);
    let mut loop_set: HashSet<String> = HashSet::new();
    loop_set.insert(header.to_string());
    let mut worklist = vec![back_src.to_string()];
    while let Some(x) = worklist.pop() {
        if loop_set.insert(x.clone()) {
            if let Some(ps) = preds.get(&x) {
                for p in ps {
                    if p != header {
                        worklist.push(p.clone());
                    }
                }
            }
        }
    }

    // Forward closure over the header's dominance region: pull in loop tails
    // that were severed into `Unwind` terminators by a nested unroll.
    // `dominators()` maps each block to the set of blocks that dominate it, so
    // the region we want is the set of blocks dominated BY the header.
    let dom = dominators(blocks);
    let header_dom: HashSet<String> = dom
        .iter()
        .filter(|(_, ds)| ds.contains(header))
        .map(|(b, _)| b.clone())
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        let mut to_add: Vec<String> = Vec::new();
        for b in blocks {
            if !loop_set.contains(&b.name) {
                continue;
            }
            let Some(targets) = succs.get(&b.name) else {
                continue;
            };
            for t in targets {
                if !loop_set.contains(t)
                    && header_dom.contains(t)
                    && reaches_unwind(blocks, t, &header_dom)
                {
                    to_add.push(t.clone());
                }
            }
        }
        for a in to_add {
            if loop_set.insert(a.clone()) {
                changed = true;
            }
        }
    }
    loop_set
}

/// Whether `start` (or any block reachable from it without leaving `region`)
/// terminates in an [`Inst::Unwind`].
fn reaches_unwind(blocks: &[Block], start: &str, region: &HashSet<String>) -> bool {
    let (succs, _) = cfg_maps(blocks);
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![start.to_string()];
    while let Some(x) = stack.pop() {
        if !seen.insert(x.clone()) {
            continue;
        }
        let Some(b) = blocks.iter().find(|b| b.name == x) else {
            continue;
        };
        if matches!(b.insts.last(), Some(Inst::Unwind)) {
            return true;
        }
        if let Some(ts) = succs.get(&x) {
            for t in ts {
                if region.contains(t) {
                    stack.push(t.clone());
                }
            }
        }
    }
    false
}

/// Public helper finding an innermost natural loop `(header, back_src, body)`.
pub fn find_innermost_loop_pub(blocks: &[Block]) -> Option<(String, String, HashSet<String>)> {
    find_innermost_loop(blocks).map(|l| (l.header, l.back_src, l.body))
}

/// Public crate helper unrolling a single natural loop `k` times.
pub(crate) fn unroll_single_pub(
    blocks: &[Block],
    header: &str,
    back_src: &str,
    body: &HashSet<String>,
    k: u64,
) -> LlvmResult<Vec<Block>> {
    let lp = Loop {
        header: header.to_string(),
        back_src: back_src.to_string(),
        body: body.clone(),
    };
    unroll_single(blocks, &lp, k)
}

/// Finds an innermost loop: one whose body contains no other loop's back-edge.
fn find_innermost_loop(blocks: &[Block]) -> Option<Loop> {
    let back_edges = find_back_edges(blocks);
    if back_edges.is_empty() {
        return None;
    }
    let loops: Vec<Loop> = back_edges
        .iter()
        .map(|(back_src, header)| Loop {
            header: header.clone(),
            back_src: back_src.clone(),
            body: natural_loop(blocks, header, back_src),
        })
        .collect();

    // Innermost: no OTHER loop's back-edge source lies inside this loop's body.
    loops.into_iter().find(|l| {
        !back_edges
            .iter()
            .any(|(other_back, _)| other_back != &l.back_src && l.body.contains(other_back))
    })
}

/// Appends the copy index to an SSA or block name.
fn with_copy(name: &str, i: u64) -> String {
    format!("{name}.{i}")
}

/// Appends the copy index to a loop-local SSA reference in an operand. Names
/// defined outside the loop (parameters, pre-loop values) are left unchanged.
fn rename_operand(op: &Operand, i: u64, loop_locals: &HashSet<String>) -> Operand {
    match op {
        Operand::Local(s) if loop_locals.contains(s) => Operand::Local(with_copy(s, i)),
        other => other.clone(),
    }
}

/// Unrolls a single loop `k` times, returning the new block list.
fn unroll_single(blocks: &[Block], lp: &Loop, k: u64) -> LlvmResult<Vec<Block>> {
    let header = &lp.header;
    let back_src = &lp.back_src;
    let body = &lp.body;

    // Names of SSA values defined INSIDE the loop (must be renamed per copy).
    // Parameters and values defined before the loop are left unchanged.
    let mut loop_locals: HashSet<String> = HashSet::new();
    let mut loop_local_types: HashMap<String, crate::ir::Type> = HashMap::new();
    for b in blocks {
        if body.contains(&b.name) {
            for inst in &b.insts {
                if let Some(r) = inst.result() {
                    loop_locals.insert(r.to_string());
                    if let Some(ty) = inst.result_ty() {
                        loop_local_types.insert(r.to_string(), ty.clone());
                    }
                }
            }
        }
    }

    // Header phi result names (loop-carried values), in order.
    let header_block =
        blocks
            .iter()
            .find(|b| b.name == *header)
            .ok_or_else(|| LlvmError::Lowering {
                msg: format!("missing header block '{header}'"),
            })?;

    // For each header phi, split its incoming edges into (entry incoming) and
    // (back-edge incoming).
    // entry incoming: from a predecessor NOT equal to back_src.
    // back-edge incoming: from back_src.
    let mut phi_entry: HashMap<String, (Operand, String)> = HashMap::new();
    let mut phi_back: HashMap<String, (Operand, String)> = HashMap::new();
    for i in &header_block.insts {
        if let Inst::Phi {
            result, incoming, ..
        } = i
        {
            for (val, from) in incoming {
                if from == back_src {
                    phi_back.insert(result.clone(), (val.clone(), from.clone()));
                } else {
                    phi_entry.insert(result.clone(), (val.clone(), from.clone()));
                }
            }
        }
    }

    let mut out: Vec<Block> = Vec::new();

    // Copy non-loop blocks unchanged (except the entry block's edge to the
    // header, and the exit block's header-phi uses — handled after).
    let mut non_loop_blocks: Vec<Block> = Vec::new();
    for b in blocks {
        if !body.contains(&b.name) {
            non_loop_blocks.push(b.clone());
        }
    }

    // Emit loop-block copies 0..k-1.
    for i in 0..k {
        for b in blocks {
            if !body.contains(&b.name) {
                continue;
            }
            let new_name = with_copy(&b.name, i);
            let mut new_insts: Vec<Inst> = Vec::new();

            for inst in &b.insts {
                let rewritten = match inst {
                    Inst::Phi {
                        ty,
                        incoming: _,
                        result,
                    } if b.name == *header => {
                        // Header phi: entry incoming for copy 0, back-edge
                        // incoming for copies > 0.
                        if i == 0 {
                            match phi_entry.get(result) {
                                Some((val, from)) => Inst::Phi {
                                    ty: ty.clone(),
                                    incoming: vec![(val.clone(), from.clone())],
                                    result: with_copy(result, i),
                                },
                                None => Inst::Phi {
                                    ty: ty.clone(),
                                    incoming: Vec::new(),
                                    result: with_copy(result, i),
                                },
                            }
                        } else {
                            match phi_back.get(result) {
                                Some((val, from)) => Inst::Phi {
                                    ty: ty.clone(),
                                    incoming: vec![(
                                        rename_operand(val, i - 1, &loop_locals),
                                        with_copy(from, i - 1),
                                    )],
                                    result: with_copy(result, i),
                                },
                                None => Inst::Phi {
                                    ty: ty.clone(),
                                    incoming: Vec::new(),
                                    result: with_copy(result, i),
                                },
                            }
                        }
                    }
                    Inst::Phi {
                        ty,
                        incoming,
                        result,
                    } => Inst::Phi {
                        ty: ty.clone(),
                        incoming: incoming
                            .iter()
                            .map(|(val, from)| {
                                (rename_operand(val, i, &loop_locals), with_copy(from, i))
                            })
                            .collect(),
                        result: with_copy(result, i),
                    },
                    Inst::BinOp {
                        op,
                        nsw,
                        nuw,
                        ty,
                        lhs,
                        rhs,
                        result,
                    } => Inst::BinOp {
                        op: *op,
                        nsw: *nsw,
                        nuw: *nuw,
                        ty: ty.clone(),
                        lhs: rename_operand(lhs, i, &loop_locals),
                        rhs: rename_operand(rhs, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::ICmp {
                        pred,
                        ty,
                        lhs,
                        rhs,
                        result,
                    } => Inst::ICmp {
                        pred: *pred,
                        ty: ty.clone(),
                        lhs: rename_operand(lhs, i, &loop_locals),
                        rhs: rename_operand(rhs, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::Select {
                        ty,
                        cond,
                        t,
                        f,
                        result,
                    } => Inst::Select {
                        ty: ty.clone(),
                        cond: rename_operand(cond, i, &loop_locals),
                        t: rename_operand(t, i, &loop_locals),
                        f: rename_operand(f, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::MinMax {
                        pred,
                        ty,
                        lhs,
                        rhs,
                        result,
                    } => Inst::MinMax {
                        pred: *pred,
                        ty: ty.clone(),
                        lhs: rename_operand(lhs, i, &loop_locals),
                        rhs: rename_operand(rhs, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::Trunc {
                        from,
                        to,
                        val,
                        result,
                    } => Inst::Trunc {
                        from: from.clone(),
                        to: to.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::ZExt {
                        from,
                        to,
                        val,
                        result,
                    } => Inst::ZExt {
                        from: from.clone(),
                        to: to.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::SExt {
                        from,
                        to,
                        val,
                        result,
                    } => Inst::SExt {
                        from: from.clone(),
                        to: to.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::Call {
                        ret_ty,
                        callee,
                        args,
                        result,
                    } => Inst::Call {
                        ret_ty: ret_ty.clone(),
                        callee: callee.clone(),
                        args: args
                            .iter()
                            .map(|(a, t)| (rename_operand(a, i, &loop_locals), t.clone()))
                            .collect(),
                        result: result.as_deref().map(|r| with_copy(r, i)),
                    },
                    Inst::Assume { cond } => Inst::Assume {
                        cond: rename_operand(cond, i, &loop_locals),
                    },
                    Inst::Ret { value } => Inst::Ret {
                        value: value
                            .as_ref()
                            .map(|(v, t)| (rename_operand(v, i, &loop_locals), t.clone())),
                    },
                    Inst::BrCond {
                        cond,
                        true_label,
                        false_label,
                    } => {
                        let tl = if b.name == *back_src && true_label == header {
                            if i + 1 < k {
                                with_copy(header, i + 1)
                            } else {
                                format!("{header}.unwind")
                            }
                        } else if body.contains(true_label) {
                            with_copy(true_label, i)
                        } else {
                            true_label.clone()
                        };
                        let fl = if b.name == *back_src && false_label == header {
                            if i + 1 < k {
                                with_copy(header, i + 1)
                            } else {
                                format!("{header}.unwind")
                            }
                        } else if body.contains(false_label) {
                            with_copy(false_label, i)
                        } else {
                            false_label.clone()
                        };
                        Inst::BrCond {
                            cond: rename_operand(cond, i, &loop_locals),
                            true_label: tl,
                            false_label: fl,
                        }
                    }
                    Inst::BrUncond { dest } => {
                        // The back-edge: route to the next copy, or unwind.
                        if b.name == *back_src && dest == header {
                            if i + 1 < k {
                                Inst::BrUncond {
                                    dest: with_copy(header, i + 1),
                                }
                            } else {
                                Inst::Unwind
                            }
                        } else if body.contains(dest) {
                            Inst::BrUncond {
                                dest: with_copy(dest, i),
                            }
                        } else {
                            Inst::BrUncond { dest: dest.clone() }
                        }
                    }
                    Inst::Unreachable => Inst::Unreachable,
                    Inst::Unwind => Inst::Unwind,
                    Inst::Alloca { ty, result } => Inst::Alloca {
                        ty: ty.clone(),
                        result: with_copy(result, i),
                    },
                    Inst::Load {
                        atomic,
                        volatile,
                        addrspace,
                        ty,
                        ptr,
                        result,
                    } => Inst::Load {
                        atomic: *atomic,
                        volatile: *volatile,
                        addrspace: *addrspace,
                        ty: ty.clone(),
                        ptr: rename_operand(ptr, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::Store {
                        atomic,
                        volatile,
                        addrspace,
                        ty,
                        val,
                        ptr,
                    } => Inst::Store {
                        atomic: *atomic,
                        volatile: *volatile,
                        addrspace: *addrspace,
                        ty: ty.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        ptr: rename_operand(ptr, i, &loop_locals),
                    },
                    Inst::GetElementPtr {
                        inbounds,
                        ty,
                        base,
                        indices,
                        result,
                    } => Inst::GetElementPtr {
                        inbounds: *inbounds,
                        ty: ty.clone(),
                        base: rename_operand(base, i, &loop_locals),
                        indices: indices
                            .iter()
                            .map(|(v, t)| (rename_operand(v, i, &loop_locals), t.clone()))
                            .collect(),
                        result: with_copy(result, i),
                    },
                    Inst::AtomicRmw {
                        op,
                        ptr,
                        ty,
                        val,
                        ordering,
                        result,
                    } => Inst::AtomicRmw {
                        op: *op,
                        ptr: rename_operand(ptr, i, &loop_locals),
                        ty: ty.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        ordering: ordering.clone(),
                        result: with_copy(result, i),
                    },
                    Inst::Fence { ordering } => Inst::Fence {
                        ordering: ordering.clone(),
                    },
                    Inst::PtrToInt { val, to, result } => Inst::PtrToInt {
                        val: rename_operand(val, i, &loop_locals),
                        to: to.clone(),
                        result: with_copy(result, i),
                    },
                    Inst::Freeze { ty, val, result } => Inst::Freeze {
                        ty: ty.clone(),
                        val: rename_operand(val, i, &loop_locals),
                        result: with_copy(result, i),
                    },
                    Inst::ExtractValue {
                        agg_ty,
                        agg,
                        index,
                        result,
                    } => Inst::ExtractValue {
                        agg_ty: agg_ty.clone(),
                        agg: rename_operand(agg, i, &loop_locals),
                        index: *index,
                        result: with_copy(result, i),
                    },
                    Inst::Unsupported { opcode } => Inst::Unsupported {
                        opcode: opcode.clone(),
                    },
                };
                new_insts.push(rewritten);
            }

            out.push(Block {
                name: new_name,
                insts: new_insts,
            });
        }
    }

    let unwind_block_name = format!("{header}.unwind");
    let needs_unwind = out.iter().any(|b| {
        b.insts.iter().any(|inst| match inst {
            Inst::BrCond {
                true_label,
                false_label,
                ..
            } => true_label == &unwind_block_name || false_label == &unwind_block_name,
            Inst::BrUncond { dest } => dest == &unwind_block_name,
            _ => false,
        })
    });
    if needs_unwind {
        out.push(Block {
            name: unwind_block_name.clone(),
            insts: vec![Inst::Unwind],
        });
    }

    // Rewrite the non-loop blocks: the entry block's edge to the header goes to
    // copy 0, and exit blocks referencing header phis get merge phis.
    for b in &mut non_loop_blocks {
        let mut new_insts: Vec<Inst> = Vec::new();
        for inst in &b.insts {
            let rewritten = match inst {
                Inst::BrUncond { dest } if dest == header => Inst::BrUncond {
                    dest: with_copy(header, 0),
                },
                Inst::BrCond {
                    cond,
                    true_label,
                    false_label,
                } => Inst::BrCond {
                    cond: cond.clone(),
                    true_label: if true_label == header {
                        with_copy(header, 0)
                    } else {
                        true_label.clone()
                    },
                    false_label: if false_label == header {
                        with_copy(header, 0)
                    } else {
                        false_label.clone()
                    },
                },
                other => other.clone(),
            };
            new_insts.push(rewritten);
        }
        b.insts = new_insts;
    }

    // Identify the loop's exit blocks (successors of loop blocks that are
    // outside the loop) and which header-phi values are used outside.
    let mut exit_blocks: Vec<String> = Vec::new();
    for b in blocks {
        if !body.contains(&b.name) {
            continue;
        }
        if let Some(last) = b.insts.last() {
            match last {
                Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    if !body.contains(true_label)
                        && true_label != &unwind_block_name
                        && !exit_blocks.contains(true_label)
                    {
                        exit_blocks.push(true_label.clone());
                    }
                    if !body.contains(false_label)
                        && false_label != &unwind_block_name
                        && !exit_blocks.contains(false_label)
                    {
                        exit_blocks.push(false_label.clone());
                    }
                }
                Inst::BrUncond { dest } => {
                    if !body.contains(dest)
                        && dest != &unwind_block_name
                        && !exit_blocks.contains(dest)
                    {
                        exit_blocks.push(dest.clone());
                    }
                }
                _ => {}
            }
        }
    }

    // Collect loop-local names referenced in non-phi instructions of any non-loop block.
    let mut used_outside: Vec<String> = Vec::new();
    for b in blocks {
        if body.contains(&b.name) {
            continue;
        }
        for inst in &b.insts {
            if matches!(inst, Inst::Phi { .. }) {
                continue;
            }
            let mut add = |op: &Operand| {
                if let Operand::Local(s) = op {
                    if loop_locals.contains(s) && !used_outside.contains(s) {
                        used_outside.push(s.clone());
                    }
                }
            };
            match inst {
                Inst::Ret {
                    value: Some((v, _)),
                } => add(v),
                Inst::BinOp { lhs, rhs, .. } => {
                    add(lhs);
                    add(rhs);
                }
                Inst::ICmp { lhs, rhs, .. } => {
                    add(lhs);
                    add(rhs);
                }
                Inst::Select { cond, t, f, .. } => {
                    add(cond);
                    add(t);
                    add(f);
                }
                Inst::Trunc { val, .. }
                | Inst::ZExt { val, .. }
                | Inst::SExt { val, .. }
                | Inst::PtrToInt { val, .. }
                | Inst::Freeze { val, .. } => add(val),
                Inst::ExtractValue { agg, .. } => add(agg),
                Inst::Assume { cond } => add(cond),
                Inst::BrCond { cond, .. } => add(cond),
                Inst::Call { args, .. } => {
                    for (a, _) in args {
                        add(a);
                    }
                }
                Inst::Load { ptr, .. } => add(ptr),
                Inst::Store { val, ptr, .. } | Inst::AtomicRmw { ptr, val, .. } => {
                    add(val);
                    add(ptr);
                }
                Inst::GetElementPtr { base, indices, .. } => {
                    add(base);
                    for (v, _) in indices {
                        add(v);
                    }
                }
                _ => {}
            }
        }
    }

    // Prepend merge phis for each used-outside value at every exit block,
    // and rewrite all non-loop uses to the merge names.
    for b in &mut non_loop_blocks {
        if exit_blocks.contains(&b.name) {
            let mut merge_phis: Vec<Inst> = Vec::new();
            let b_name = b.name.clone();
            let exiting_block = blocks
                .iter()
                .find(|src_b| {
                    if !body.contains(&src_b.name) {
                        return false;
                    }
                    if let Some(last) = src_b.insts.last() {
                        match last {
                            Inst::BrCond {
                                true_label,
                                false_label,
                                ..
                            } => true_label == &b_name || false_label == &b_name,
                            Inst::BrUncond { dest } => dest == &b_name,
                            _ => false,
                        }
                    } else {
                        false
                    }
                })
                .map(|b| b.name.as_str())
                .unwrap_or(header);

            for u in &used_outside {
                let ty = loop_local_types
                    .get(u)
                    .cloned()
                    .ok_or_else(|| LlvmError::Lowering {
                        msg: format!("loop value '{u}' has no type"),
                    })?;
                let incoming: Vec<(Operand, String)> = (0..k)
                    .map(|i| (Operand::Local(with_copy(u, i)), with_copy(exiting_block, i)))
                    .collect();
                merge_phis.push(Inst::Phi {
                    ty,
                    incoming,
                    result: format!("{u}.merge"),
                });
            }
            let mut merged = merge_phis;
            merged.append(&mut b.insts.clone());
            b.insts = merged;
        }

        // Rewrite non-loop block instructions:
        // - expand incoming phi entries from loop blocks across all copies
        // - rewrite references to used_outside names -> .merge names
        b.insts = b
            .insts
            .iter()
            .map(|i| rewrite_non_loop_inst(i, &used_outside, body, &loop_locals, k))
            .collect();
    }

    // Ensure the entry block is at blocks[0], followed by other non-loop blocks and unrolled blocks.
    let entry_name = &blocks[0].name;
    let mut final_blocks = Vec::new();
    if let Some(pos) = non_loop_blocks.iter().position(|b| &b.name == entry_name) {
        final_blocks.push(non_loop_blocks.remove(pos));
    }
    final_blocks.extend(non_loop_blocks);
    final_blocks.extend(out);
    Ok(final_blocks)
}

/// Rewrites references in a non-loop block:
/// - loop-local names used in non-phi instructions -> merge names
/// - incoming edges in phis from loop body blocks -> expanded across copies 0..k
fn rewrite_non_loop_inst(
    inst: &Inst,
    used: &[String],
    body: &HashSet<String>,
    loop_locals: &HashSet<String>,
    k: u64,
) -> Inst {
    let rename = |op: &Operand| -> Operand {
        match op {
            Operand::Local(s) if used.contains(s) => Operand::Local(format!("{s}.merge")),
            other => other.clone(),
        }
    };
    match inst {
        Inst::Ret { value } => Inst::Ret {
            value: value.as_ref().map(|(v, t)| (rename(v), t.clone())),
        },
        Inst::BinOp {
            op,
            nsw,
            nuw,
            ty,
            lhs,
            rhs,
            result,
        } => Inst::BinOp {
            op: *op,
            nsw: *nsw,
            nuw: *nuw,
            ty: ty.clone(),
            lhs: rename(lhs),
            rhs: rename(rhs),
            result: result.clone(),
        },
        Inst::ICmp {
            pred,
            ty,
            lhs,
            rhs,
            result,
        } => Inst::ICmp {
            pred: *pred,
            ty: ty.clone(),
            lhs: rename(lhs),
            rhs: rename(rhs),
            result: result.clone(),
        },
        Inst::Select {
            ty,
            cond,
            t,
            f,
            result,
        } => Inst::Select {
            ty: ty.clone(),
            cond: rename(cond),
            t: rename(t),
            f: rename(f),
            result: result.clone(),
        },
        Inst::MinMax {
            pred,
            ty,
            lhs,
            rhs,
            result,
        } => Inst::MinMax {
            pred: *pred,
            ty: ty.clone(),
            lhs: rename(lhs),
            rhs: rename(rhs),
            result: result.clone(),
        },
        Inst::Trunc {
            from,
            to,
            val,
            result,
        } => Inst::Trunc {
            from: from.clone(),
            to: to.clone(),
            val: rename(val),
            result: result.clone(),
        },
        Inst::ZExt {
            from,
            to,
            val,
            result,
        } => Inst::ZExt {
            from: from.clone(),
            to: to.clone(),
            val: rename(val),
            result: result.clone(),
        },
        Inst::SExt {
            from,
            to,
            val,
            result,
        } => Inst::SExt {
            from: from.clone(),
            to: to.clone(),
            val: rename(val),
            result: result.clone(),
        },
        Inst::PtrToInt { val, to, result } => Inst::PtrToInt {
            val: rename(val),
            to: to.clone(),
            result: result.clone(),
        },
        Inst::Freeze { ty, val, result } => Inst::Freeze {
            ty: ty.clone(),
            val: rename(val),
            result: result.clone(),
        },
        Inst::ExtractValue {
            agg_ty,
            agg,
            index,
            result,
        } => Inst::ExtractValue {
            agg_ty: agg_ty.clone(),
            agg: rename(agg),
            index: *index,
            result: result.clone(),
        },
        Inst::Call {
            ret_ty,
            callee,
            args,
            result,
        } => Inst::Call {
            ret_ty: ret_ty.clone(),
            callee: callee.clone(),
            args: args.iter().map(|(a, t)| (rename(a), t.clone())).collect(),
            result: result.clone(),
        },
        Inst::Assume { cond } => Inst::Assume { cond: rename(cond) },
        Inst::Phi {
            ty,
            incoming,
            result,
        } => {
            let mut new_incoming = Vec::new();
            for (v, from) in incoming {
                if body.contains(from) {
                    for i in 0..k {
                        let new_v = match v {
                            Operand::Local(s) if loop_locals.contains(s) => {
                                Operand::Local(with_copy(s, i))
                            }
                            other => other.clone(),
                        };
                        new_incoming.push((new_v, with_copy(from, i)));
                    }
                } else {
                    new_incoming.push((rename(v), from.clone()));
                }
            }
            Inst::Phi {
                ty: ty.clone(),
                incoming: new_incoming,
                result: result.clone(),
            }
        }
        Inst::BrCond {
            cond,
            true_label,
            false_label,
        } => Inst::BrCond {
            cond: rename(cond),
            true_label: true_label.clone(),
            false_label: false_label.clone(),
        },
        Inst::Alloca { ty, result } => Inst::Alloca {
            ty: ty.clone(),
            result: result.clone(),
        },
        Inst::Load {
            atomic,
            volatile,
            addrspace,
            ty,
            ptr,
            result,
        } => Inst::Load {
            atomic: *atomic,
            volatile: *volatile,
            addrspace: *addrspace,
            ty: ty.clone(),
            ptr: rename(ptr),
            result: result.clone(),
        },
        Inst::Store {
            atomic,
            volatile,
            addrspace,
            ty,
            val,
            ptr,
        } => Inst::Store {
            atomic: *atomic,
            volatile: *volatile,
            addrspace: *addrspace,
            ty: ty.clone(),
            val: rename(val),
            ptr: rename(ptr),
        },
        Inst::AtomicRmw {
            op,
            ptr,
            ty,
            val,
            ordering,
            result,
        } => Inst::AtomicRmw {
            op: *op,
            ptr: rename(ptr),
            ty: ty.clone(),
            val: rename(val),
            ordering: ordering.clone(),
            result: result.clone(),
        },
        Inst::GetElementPtr {
            inbounds,
            ty,
            base,
            indices,
            result,
        } => Inst::GetElementPtr {
            inbounds: *inbounds,
            ty: ty.clone(),
            base: rename(base),
            indices: indices
                .iter()
                .map(|(v, t)| (rename(v), t.clone()))
                .collect(),
            result: result.clone(),
        },
        other => other.clone(),
    }
}

/// Whether a function contains any loop (back-edge).
pub fn has_loop(func: &Function) -> bool {
    find_innermost_loop(&func.blocks).is_some()
}

/// Unrolls every loop in a function up to the copy limit.
pub fn unroll_function(func: &Function, k: u64) -> LlvmResult<Function> {
    if k == 0 {
        return Err(LlvmError::Lowering {
            msg: "unwind bound must be >= 1".to_string(),
        });
    }
    let mut blocks = func.blocks.clone();
    let mut copies: u64 = 1;
    loop {
        let lp = find_innermost_loop(&blocks);
        match lp {
            None => break,
            Some(l) => {
                copies = copies.saturating_mul(k);
                if copies > MAX_UNROLL_COPIES {
                    return Err(LlvmError::Unsupported {
                        construct: "loop_nest_too_large".to_string(),
                        line: 0,
                    });
                }
                blocks = unroll_single(&blocks, &l, k)?;
            }
        }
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
    })
}
