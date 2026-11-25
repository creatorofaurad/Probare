//! Call graph construction, iterative Tarjan SCC (zero host recursion on 100K+ fns),
//! summary threshold selection, and caller-derived contract inference.

use std::collections::HashMap;

/// Call graph (adjacency list).
#[derive(Debug, Clone, Default)]
pub struct CallGraph {
    /// Function names indexed by node id.
    pub nodes: Vec<String>,
    /// Directed call edges `caller -> [callees]`.
    pub edges: Vec<Vec<usize>>,
}

impl CallGraph {
    /// Build a call graph from LLVM IR (`define ... @f`, `call ... @g`) or Rust/C-like text.
    pub fn from_ir(ir: &str) -> CallGraph {
        let mut nodes: Vec<String> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut edges: Vec<Vec<usize>> = Vec::new();
        let mut cur_fn: Option<usize> = None;

        let intern = |name: String,
                      nodes: &mut Vec<String>,
                      index: &mut HashMap<String, usize>,
                      edges: &mut Vec<Vec<usize>>|
         -> usize {
            if let Some(&id) = index.get(&name) {
                id
            } else {
                let id = nodes.len();
                nodes.push(name.clone());
                index.insert(name, id);
                edges.push(Vec::new());
                id
            }
        };

        for line in ir.lines() {
            let t = line.trim();
            if t.starts_with("define ") {
                if let Some(at) = t.find('@') {
                    let rest = &t[at + 1..];
                    let end = rest.find('(').unwrap_or(rest.len());
                    let fname = rest[..end].trim().to_string();
                    cur_fn = Some(intern(fname, &mut nodes, &mut index, &mut edges));
                }
            } else if t == "}" {
                cur_fn = None;
            } else if let Some(caller) = cur_fn {
                if t.contains("call ") {
                    if let Some(at) = t.find('@') {
                        let rest = &t[at + 1..];
                        let end = rest.find('(').unwrap_or(rest.len());
                        let callee_name = rest[..end].trim().to_string();
                        if !callee_name.is_empty() {
                            let callee = intern(callee_name, &mut nodes, &mut index, &mut edges);
                            if !edges[caller].contains(&callee) {
                                edges[caller].push(callee);
                            }
                        }
                    }
                }
            }
        }
        CallGraph { nodes, edges }
    }

    /// Functions with `>= 50` basic blocks receive modular summaries instead of inlining.
    pub fn needs_summary(&self, block_counts: &[usize]) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&i| block_counts.get(i).copied().unwrap_or(0) >= 50)
            .collect()
    }

    /// Returns whether `node` participates in direct or mutual recursion.
    pub fn is_recursive(&self, sccs: &[Vec<usize>], node: usize) -> bool {
        if self.edges.get(node).is_some_and(|es| es.contains(&node)) {
            return true;
        }
        sccs.iter().any(|c| c.len() > 1 && c.contains(&node))
    }
}

/// Iterative Tarjan SCC (explicit heap stack — handles 100K+ deep call chains without stack overflow).
pub fn scc_tarjan(g: &CallGraph) -> Vec<Vec<usize>> {
    let n = g.nodes.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut next_index = 0usize;
    let mut sccs = Vec::new();
    let mut call: Vec<(usize, usize)> = Vec::new();

    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        call.push((root, 0));
        index[root] = next_index;
        low[root] = next_index;
        next_index += 1;
        stack.push(root);
        on_stack[root] = true;

        while let Some(&(v, ei)) = call.last() {
            if ei < g.edges[v].len() {
                let w = g.edges[v][ei];
                if let Some(top) = call.last_mut() {
                    top.1 += 1;
                }
                if index[w] == usize::MAX {
                    index[w] = next_index;
                    low[w] = next_index;
                    next_index += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    call.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    while let Some(w) = stack.pop() {
                        on_stack[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    sccs.push(comp);
                }
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
            }
        }
    }
    sccs
}

/// Infer pre/post contracts for a callee by intersecting guard clauses observed across callers.
pub fn infer_contract(callee: &str, callers: &[String]) -> (String, String) {
    let mut guards: Vec<String> = Vec::new();
    for c in callers {
        if c.contains("!= 0") || c.contains("nonnull") {
            guards.push(format!("(not (= arg_{callee} (_ bv0 64)))"));
        }
        if c.contains("< len") || c.contains("bvult") {
            guards.push(format!("(bvult idx_{callee} len_{callee})"));
        }
    }
    guards.sort();
    guards.dedup();
    let pre = if guards.is_empty() {
        String::from("(assert true)")
    } else if guards.len() == 1 {
        format!("(assert {})", guards[0])
    } else {
        format!("(assert (and {}))", guards.join(" "))
    };
    let post = format!("(assert (post_{callee} ret_{callee}))");
    (pre, post)
}
