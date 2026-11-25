//! Chaitin-Briggs graph-coloring register allocator with linear-scan live intervals
//! and explicit spill/fill insertion.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::isel::{MachineInst, Selected, SelectedFn};

/// Allocated function with physical registers and spill slot inventory.
#[derive(Debug, Clone)]
pub struct AllocatedFn {
    pub name: String,
    pub blocks: Vec<Vec<MachineInst>>,
    pub spills: Vec<String>,
}

/// Register allocation output across a module.
#[derive(Debug, Clone, Default)]
pub struct Allocated {
    pub functions: Vec<AllocatedFn>,
}

/// Usable physical general-purpose register count (x86-64: 16 GPRs minus RSP/RBP).
pub const K_REGS: usize = 14;

/// Allocate physical registers for all functions in `sel`.
pub fn allocate(sel: &Selected) -> Allocated {
    let mut out = Allocated::default();
    for f in &sel.functions {
        out.functions.push(allocate_fn(f));
    }
    out
}

fn is_vreg(tok: &str) -> bool {
    tok.starts_with('v') && tok[1..].bytes().all(|b| b.is_ascii_digit()) && tok.len() > 1
}

fn extract_vreg(tok: &str) -> Option<&str> {
    if is_vreg(tok) {
        return Some(tok);
    }
    if let Some(inner) = tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if is_vreg(inner) {
            return Some(inner);
        }
    }
    None
}

fn allocate_fn(f: &SelectedFn) -> AllocatedFn {
    // 1. Compute linear-scan live intervals [start, end] across flattened program points.
    let mut intervals: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut pt = 0usize;
    for b in &f.blocks {
        for i in b {
            for o in &i.operands {
                if let Some(v) = extract_vreg(o) {
                    intervals
                        .entry(v.to_string())
                        .and_modify(|iv| {
                            iv.0 = iv.0.min(pt);
                            iv.1 = iv.1.max(pt);
                        })
                        .or_insert((pt, pt));
                }
            }
            if let Some(d) = &i.dest {
                if let Some(v) = extract_vreg(d) {
                    intervals
                        .entry(v.to_string())
                        .and_modify(|iv| {
                            iv.0 = iv.0.min(pt);
                            iv.1 = iv.1.max(pt);
                        })
                        .or_insert((pt, pt));
                }
            }
            pt += 1;
        }
    }

    // 2. Build exact interval-overlap interference graph (deterministic BTreeMap order).
    let list: Vec<(String, (usize, usize))> = intervals.into_iter().collect();
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (v, _) in &list {
        adj.insert(v.clone(), BTreeSet::new());
    }
    for i in 0..list.len() {
        for j in (i + 1)..list.len() {
            let (ref va, (sa, ea)) = list[i];
            let (ref vb, (sb, eb)) = list[j];
            if sa <= eb && sb <= ea {
                if let Some(s) = adj.get_mut(va) {
                    s.insert(vb.clone());
                }
                if let Some(s) = adj.get_mut(vb) {
                    s.insert(va.clone());
                }
            }
        }
    }

    // 3. Chaitin-Briggs simplify: repeatedly remove low-degree (< K) nodes, else spill-candidate.
    let mut stack: Vec<String> = Vec::with_capacity(list.len());
    let mut work = adj.clone();
    while !work.is_empty() {
        let cand = work
            .iter()
            .find(|(_, n)| n.len() < K_REGS)
            .map(|(v, _)| v.clone());
        let pick = match cand {
            Some(v) => v,
            None => work
                .iter()
                .max_by_key(|(_, n)| n.len())
                .map(|(v, _)| v.clone())
                .unwrap_or_default(),
        };
        work.remove(&pick);
        for n in work.values_mut() {
            n.remove(&pick);
        }
        stack.push(pick);
    }

    // 4. Select: assign lowest unused physical register color; record spills if saturated.
    let mut color: HashMap<String, usize> = HashMap::new();
    let mut spills: Vec<String> = Vec::new();
    while let Some(v) = stack.pop() {
        let used: BTreeSet<usize> = adj[&v]
            .iter()
            .filter_map(|n| color.get(n).copied())
            .collect();
        match (0..K_REGS).find(|c| !used.contains(c)) {
            Some(c) => {
                color.insert(v, c);
            }
            None => spills.push(v),
        }
    }
    let spill_set: BTreeSet<String> = spills.iter().cloned().collect();

    // 5. Rewrite operands to physical registers and emit reload/store fills for spilled vregs.
    let mut blocks = Vec::with_capacity(f.blocks.len());
    for b in &f.blocks {
        let mut nb = Vec::with_capacity(b.len());
        for i in b {
            let mut ni = i.clone();
            let mut new_ops = Vec::with_capacity(i.operands.len());
            for o in &i.operands {
                if let Some(v) = extract_vreg(o) {
                    if let Some(&c) = color.get(v) {
                        if o.starts_with('[') {
                            new_ops.push(format!("[r{c}]"));
                        } else {
                            new_ops.push(format!("r{c}"));
                        }
                    } else {
                        // Insert explicit reload into scratch register r13 before use.
                        nb.push(MachineInst {
                            mnemonic: "MOV".into(),
                            operands: vec![format!("[spill_{v}]")],
                            dest: Some("r13".into()),
                        });
                        new_ops.push(if o.starts_with('[') {
                            "[r13]".into()
                        } else {
                            "r13".into()
                        });
                    }
                } else {
                    new_ops.push(o.clone());
                }
            }
            ni.operands = new_ops;

            let mut spill_store: Option<String> = None;
            ni.dest = i.dest.as_ref().map(|d| {
                if let Some(v) = extract_vreg(d) {
                    if let Some(&c) = color.get(v) {
                        format!("r{c}")
                    } else if spill_set.contains(v) {
                        spill_store = Some(v.to_string());
                        "r12".into()
                    } else {
                        format!("[spill_{v}]")
                    }
                } else {
                    d.clone()
                }
            });
            nb.push(ni);
            if let Some(sv) = spill_store {
                nb.push(MachineInst {
                    mnemonic: "MOV".into(),
                    operands: vec![format!("[spill_{sv}]"), "r12".into()],
                    dest: None,
                });
            }
        }
        blocks.push(nb);
    }

    AllocatedFn {
        name: f.name.clone(),
        blocks,
        spills,
    }
}
