//! Lightweight static loop bound estimator (K-estimator).
//!
//! Performs constant propagation and interval analysis on natural loop headers
//! and latches in LLVM IR to estimate lower and upper bounds on loop iterations.

use std::collections::{HashMap, HashSet};

use crate::ir::{Block, Function, ICmpPred, Inst, Operand};

/// Loop bound estimate derived from static pre-pass analysis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopBoundEstimate {
    /// Guaranteed minimum iterations (e.g., loop runs at least N times).
    pub min_iterations: u32,
    /// Proven upper bound from constants (if determinable).
    pub max_known_iterations: Option<u32>,
    /// True if exit condition depends on runtime input (parameters/memory).
    pub has_dynamic_exit: bool,
}

impl LoopBoundEstimate {
    /// Returns the recommended K value for verification.
    pub fn recommended_k(&self, base_k: u64) -> u64 {
        let base_k_u32 = (base_k.min(u32::MAX as u64)) as u32;
        let rec = match self.max_known_iterations {
            Some(max) => (max as u64).saturating_add(2), // Safety margin for off-by-one
            None if self.has_dynamic_exit => (base_k_u32 as u64).saturating_mul(2), // Double default for dynamic loops
            None => base_k, // Conservative fallback
        };
        rec.min(crate::MAX_UNWIND_BOUND)
    }
}

/// CFG predecessor and successor maps.
fn build_cfg_maps(
    blocks: &[Block],
) -> (HashMap<String, Vec<String>>, HashMap<String, Vec<String>>) {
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

/// Computes dominators for natural loop detection.
fn compute_dominators(blocks: &[Block]) -> HashMap<String, HashSet<String>> {
    let (_succs, preds) = build_cfg_maps(blocks);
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
            let Some(ps) = preds.get(&b.name) else {
                continue;
            };
            let mut inter: Option<HashSet<String>> = None;
            for p in ps {
                if let Some(pdom) = dom.get(p) {
                    inter = Some(match inter {
                        None => pdom.clone(),
                        Some(cur) => cur.intersection(pdom).cloned().collect(),
                    });
                }
            }
            let mut new_dom = inter.unwrap_or_default();
            new_dom.insert(b.name.clone());
            if dom.get(&b.name) != Some(&new_dom) {
                dom.insert(b.name.clone(), new_dom);
                changed = true;
            }
        }
    }
    dom
}

/// Estimates loop bounds for a function.
/// Returns None if the function has no loops.
pub fn estimate_function_loop_bounds(func: &Function) -> Option<LoopBoundEstimate> {
    if func.blocks.is_empty() {
        return None;
    }
    let (succs, _) = build_cfg_maps(&func.blocks);
    let dom = compute_dominators(&func.blocks);

    // Find back edges (src -> header where header dominates src)
    let mut back_edges = Vec::new();
    for b in &func.blocks {
        if let Some(targets) = succs.get(&b.name) {
            for t in targets {
                if let Some(dset) = dom.get(&b.name) {
                    if dset.contains(t) {
                        back_edges.push((b.name.clone(), t.clone()));
                    }
                }
            }
        }
    }

    if back_edges.is_empty() {
        return None;
    }

    // Inspect the loops. For multiple loops, combine conservatively.
    let mut overall_min: u32 = 0;
    let mut overall_max: Option<u32> = None;
    let mut overall_dynamic = false;

    // Build constant definitions map for local integers
    let mut const_map: HashMap<String, i128> = HashMap::new();
    for b in &func.blocks {
        for inst in &b.insts {
            if let Inst::Store {
                val: Operand::ConstInt(val),
                ptr: Operand::Local(ptr_name),
                ..
            } = inst
            {
                const_map.insert(ptr_name.clone(), *val);
            }
        }
    }

    for (back_src, header) in &back_edges {
        let (loop_min, loop_max, loop_dynamic) =
            analyze_loop_edge(func, header, back_src, &const_map);
        overall_min = overall_min.max(loop_min);
        overall_dynamic = overall_dynamic || loop_dynamic;
        overall_max = match (overall_max, loop_max) {
            (Some(m1), Some(m2)) => Some(m1.max(m2)),
            (None, Some(m2)) => Some(m2),
            (Some(m1), None) => Some(m1),
            (None, None) => None,
        };
    }

    Some(LoopBoundEstimate {
        min_iterations: overall_min,
        max_known_iterations: overall_max,
        has_dynamic_exit: overall_dynamic,
    })
}

/// Analyzes a single natural loop back-edge to infer bounds.
fn analyze_loop_edge(
    func: &Function,
    header: &str,
    _back_src: &str,
    const_map: &HashMap<String, i128>,
) -> (u32, Option<u32>, bool) {
    let header_block = match func.blocks.iter().find(|b| b.name == header) {
        Some(b) => b,
        None => return (0, None, true),
    };

    // Check header terminator for conditional branch exit
    let cond_op = match header_block.insts.last() {
        Some(Inst::BrCond { cond, .. }) => cond,
        _ => return (0, None, true),
    };

    let cond_local = match cond_op {
        Operand::Local(name) => name,
        _ => return (0, None, true),
    };

    // Look for the icmp defining cond_local
    let icmp_inst = header_block.insts.iter().find(|i| match i {
        Inst::ICmp { result, .. } => result == cond_local,
        _ => false,
    });

    let (pred, _lhs, rhs) = match icmp_inst {
        Some(Inst::ICmp {
            pred, lhs: _, rhs, ..
        }) => (*pred, (), rhs),
        _ => return (0, None, true),
    };

    // Check if bounds can be determined: e.g. icmp slt %i, CONST
    let limit_const: Option<i128> = match rhs {
        Operand::ConstInt(k) => Some(*k),
        Operand::Local(name) => const_map.get(name).copied(),
        _ => None,
    };

    if let Some(limit) = limit_const {
        // Assume non-negative induction starting around 0 unless specified
        let start = 0i128;
        let diff = (limit - start).max(0);
        let count = match pred {
            ICmpPred::Slt | ICmpPred::Ult => diff as u32,
            ICmpPred::Sle | ICmpPred::Ule => (diff + 1) as u32,
            _ => (diff as u32).max(1),
        };
        (0, Some(count), false)
    } else {
        (0, None, true)
    }
}
