//! Deterministic A* inter-procedural compositional reachability search gated by live SMT.
//!
//! An edge `D_A -> D_B` in the defect-summary graph is valid iff live SMT proves:
//! `SAT(Effect(D_A) /\ Precondition(D_B))`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};
use std::time::Duration;

use probare_driver::{run_solver, SolverAnswer, SolverConfig};

use crate::summary::{DefectClass, DefectSummary, Scope};
use crate::{ComposeConfig, ComposeError};

/// Live SMT proof witness that `Effect(from) /\ Precondition(to)` is satisfiable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeSmtWitness {
    /// Source defect ID (`D_A`).
    pub from_id: String,
    /// Target defect ID (`D_B`).
    pub to_id: String,
    /// Complete SMT-LIB2 script discharged by live Z3.
    pub smt_script: String,
    /// Concrete state variable bindings satisfying `Effect(D_A) /\ Precondition(D_B)`.
    pub witness_model: BTreeMap<String, i128>,
}

/// Single step in an inter-procedural [`ComposedTrace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedStep {
    /// Defect summary ID.
    pub defect_id: String,
    /// Function name where this step executes.
    pub func_name: String,
    /// Source file path.
    pub source_file: String,
    /// Canonical violated obligation label.
    pub obligation_label: String,
    /// Violated obligation kind.
    pub obligation_kind: String,
    /// Invariant class.
    pub class: DefectClass,
    /// Interaction scope.
    pub scope: Scope,
    /// Concrete state values relevant to this step extracted from the joint SMT witness.
    pub concrete_state: BTreeMap<String, i128>,
}

/// Composed inter-procedural sequence `D_1 -> D_2 -> ... -> D_n` reaching a critical invariant
/// violation, backed by live SMT edge and joint-path witnesses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedTrace {
    /// Ordered sequence of composed defects.
    pub steps: Vec<ComposedStep>,
    /// Live SMT witnesses for every adjacent transition `D_i -> D_{i+1}`.
    pub edge_witnesses: Vec<EdgeSmtWitness>,
    /// Critical invariant violated at the terminal step.
    pub target_invariant: String,
    /// Concrete variable bindings satisfying the entire joint path `/\ (P_i /\ E_i)`.
    pub joint_model: BTreeMap<String, i128>,
    /// Full SMT-LIB2 script proving joint satisfiability of the trace.
    pub joint_smt_script: String,
    /// Total A* path cost (`steps.len() as u32`).
    pub total_cost: u32,
}

/// Pair of `(smt_script, concrete_model_bindings)` extracted from a live joint SMT `SAT` check.
pub type JointSmtWitness = (String, BTreeMap<String, i128>);

fn run_z3_sat_model(
    smt_body: &str,
    witness_vars: &[String],
    config: &ComposeConfig,
) -> Result<Option<JointSmtWitness>, ComposeError> {
    let mut solver_cfg = SolverConfig::z3(Duration::from_secs(config.smt_timeout_secs.max(1)));
    solver_cfg
        .extra_args
        .push(format!("-memory:{}", config.solver_mem_mb));

    let check_script = format!("{smt_body}\n(check-sat)\n");
    let ans = run_solver(&solver_cfg, &check_script)
        .map_err(|e| ComposeError::Solver(format!("z3 edge check failed: {e}")))?;

    match ans {
        SolverAnswer::Sat(_) => {
            if witness_vars.is_empty() {
                return Ok(Some((check_script, BTreeMap::new())));
            }
            let full_script = format!(
                "{smt_body}\n(check-sat)\n(get-value ({}))\n",
                witness_vars.join(" ")
            );
            let ans2 = run_solver(&solver_cfg, &full_script)
                .map_err(|e| ComposeError::Solver(format!("z3 model extract failed: {e}")))?;
            let mut model = BTreeMap::new();
            if let SolverAnswer::Sat(m) = ans2 {
                for (k, v) in m.bindings {
                    if let Some(n) = v.as_i128() {
                        model.insert(k, n);
                    } else if let Some(b) = v.as_bool() {
                        model.insert(k, i128::from(b));
                    }
                }
            }
            Ok(Some((full_script, model)))
        }
        SolverAnswer::Unsat => Ok(None),
        other => Err(ComposeError::Solver(format!(
            "unexpected solver response during compositional check: {other:?}"
        ))),
    }
}

/// Checks via live Z3 SMT whether edge `a -> b` is valid: `SAT(Effect(a) /\ Precondition(b))`.
pub fn check_edge_smt_sat(
    a: &DefectSummary,
    b: &DefectSummary,
    config: &ComposeConfig,
) -> Result<Option<EdgeSmtWitness>, ComposeError> {
    if !a.can_connect_to(b) {
        return Ok(None);
    }

    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    for (k, sort) in &a.state_vars {
        decls.insert(k.clone(), sort.clone());
    }
    for (k, sort) in &b.state_vars {
        if let Some(existing) = decls.get(k) {
            if existing != sort {
                return Ok(None);
            }
        } else {
            decls.insert(k.clone(), sort.clone());
        }
    }

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    let mut vars = Vec::with_capacity(decls.len());
    for (v, sort) in &decls {
        smt.push_str(&format!("(declare-const {v} {sort})\n"));
        vars.push(v.clone());
    }
    smt.push_str(&format!("; Effect({})\n(assert {})\n", a.id, a.postcondition_effect_smt));
    smt.push_str(&format!(
        "; Precondition({})\n(assert {})\n",
        b.id, b.precondition_smt
    ));

    match run_z3_sat_model(&smt, &vars, config)? {
        Some((script, model)) => Ok(Some(EdgeSmtWitness {
            from_id: a.id.clone(),
            to_id: b.id.clone(),
            smt_script: script,
            witness_model: model,
        })),
        None => Ok(None),
    }
}

/// Checks full path-level joint satisfiability `SAT(/\ (P_i /\ E_i))` via live Z3.
pub fn check_path_joint_sat(
    path: &[&DefectSummary],
    config: &ComposeConfig,
) -> Result<Option<JointSmtWitness>, ComposeError> {
    if path.is_empty() {
        return Ok(None);
    }
    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    for d in path {
        for (k, sort) in &d.state_vars {
            if let Some(existing) = decls.get(k) {
                if existing != sort {
                    return Ok(None);
                }
            } else {
                decls.insert(k.clone(), sort.clone());
            }
        }
    }

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    let mut vars = Vec::with_capacity(decls.len());
    for (v, sort) in &decls {
        smt.push_str(&format!("(declare-const {v} {sort})\n"));
        vars.push(v.clone());
    }
    for d in path {
        smt.push_str(&format!(
            "; Step {} ({})\n(assert {})\n(assert {})\n",
            d.id, d.func_name, d.precondition_smt, d.postcondition_effect_smt
        ));
    }

    run_z3_sat_model(&smt, &vars, config)
}

/// Computes an admissible lower-bound heuristic `h(u)` = shortest structural hop distance from `u`
/// to any `is_critical_sink` defect in the candidate scope-compatible graph.
fn compute_admissible_heuristic(
    summaries: &[DefectSummary],
    rev_adj: &BTreeMap<usize, BTreeSet<usize>>,
) -> BTreeMap<usize, u32> {
    let mut dist: BTreeMap<usize, u32> = BTreeMap::new();
    let mut q: VecDeque<usize> = VecDeque::new();

    for (idx, d) in summaries.iter().enumerate() {
        if d.is_critical_sink {
            dist.insert(idx, 0);
            q.push_back(idx);
        }
    }

    while let Some(u) = q.pop_front() {
        let du = dist.get(&u).copied().unwrap_or(u32::MAX);
        if let Some(preds) = rev_adj.get(&u) {
            for &p in preds {
                if let std::collections::btree_map::Entry::Vacant(e) = dist.entry(p) {
                    e.insert(du.saturating_add(1));
                    q.push_back(p);
                }
            }
        }
    }

    dist
}

/// Runs deterministic A* search over `summaries` to discover inter-procedural composed defect
/// traces `D_1 -> D_2 -> ... -> D_n` reaching a critical invariant violation, gating every
/// transition on live SMT `SAT(Effect(D_A) /\ Precondition(D_B))`.
pub fn search_composed_traces(
    summaries: &[DefectSummary],
    config: &ComposeConfig,
) -> Result<Vec<ComposedTrace>, ComposeError> {
    if config.min_trace_len == 0 || config.max_trace_len < config.min_trace_len {
        return Err(ComposeError::InvalidInput(format!(
            "invalid trace length bounds min={} max={}",
            config.min_trace_len, config.max_trace_len
        )));
    }
    if summaries.is_empty() {
        return Ok(Vec::new());
    }

    // Deterministically sort summaries by id before indexing.
    let mut sorted: Vec<&DefectSummary> = summaries.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let owned_sorted: Vec<DefectSummary> = sorted.into_iter().cloned().collect();

    // Build candidate structural adjacency (filtered later by live SMT).
    let mut fwd_cand: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut rev_cand: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for i in 0..owned_sorted.len() {
        for j in 0..owned_sorted.len() {
            if i != j && owned_sorted[i].can_connect_to(&owned_sorted[j]) {
                fwd_cand.entry(i).or_default().insert(j);
                rev_cand.entry(j).or_default().insert(i);
            }
        }
    }

    let heuristic = compute_admissible_heuristic(&owned_sorted, &rev_cand);

    // Deterministic A* priority queue: Reverse<(f_score, g_score, path_indices)>
    let mut open: BinaryHeap<Reverse<(u32, u32, Vec<usize>)>> = BinaryHeap::new();
    for (idx, d) in owned_sorted.iter().enumerate() {
        if d.is_entry_triggerable {
            if let Some(&h) = heuristic.get(&idx) {
                let g = 1u32;
                let f = g.saturating_add(h);
                open.push(Reverse((f, g, vec![idx])));
            }
        }
    }

    // Memoize live SMT edge queries deterministically.
    let mut edge_cache: BTreeMap<(usize, usize), Option<EdgeSmtWitness>> = BTreeMap::new();
    let mut seen_paths: BTreeSet<Vec<usize>> = BTreeSet::new();
    let mut traces: Vec<ComposedTrace> = Vec::new();
    let mut expansions = 0usize;

    while let Some(Reverse((_f, g, path))) = open.pop() {
        if expansions >= config.max_expansions {
            break;
        }
        if !seen_paths.insert(path.clone()) {
            continue;
        }
        expansions += 1;

        let Some(&last_idx) = path.last() else {
            continue;
        };
        let last_defect = &owned_sorted[last_idx];

        if last_defect.is_critical_sink && path.len() >= config.min_trace_len {
            let path_refs: Vec<&DefectSummary> = path.iter().map(|&i| &owned_sorted[i]).collect();
            if let Some((joint_smt_script, joint_model)) =
                check_path_joint_sat(&path_refs, config)?
            {
                let mut edge_witnesses = Vec::with_capacity(path.len().saturating_sub(1));
                for pair in path.windows(2) {
                    if let Some(Some(w)) = edge_cache.get(&(pair[0], pair[1])) {
                        edge_witnesses.push(w.clone());
                    }
                }
                let mut steps = Vec::with_capacity(path.len());
                for &idx in &path {
                    let d = &owned_sorted[idx];
                    let mut concrete_state = BTreeMap::new();
                    for v in d.state_vars.keys() {
                        if let Some(&val) = joint_model.get(v) {
                            concrete_state.insert(v.clone(), val);
                        } else if let Some(&val) = d.witness_values.get(v) {
                            concrete_state.insert(v.clone(), val);
                        }
                    }
                    steps.push(ComposedStep {
                        defect_id: d.id.clone(),
                        func_name: d.func_name.clone(),
                        source_file: d.source_file.clone(),
                        obligation_label: d.obligation_label.clone(),
                        obligation_kind: d.obligation_kind.clone(),
                        class: d.class,
                        scope: d.scope.clone(),
                        concrete_state,
                    });
                }

                traces.push(ComposedTrace {
                    steps,
                    edge_witnesses,
                    target_invariant: format!(
                        "{}:{}",
                        last_defect.func_name, last_defect.obligation_kind
                    ),
                    joint_model,
                    joint_smt_script,
                    total_cost: g,
                });
                continue;
            }
        }

        if path.len() >= config.max_trace_len {
            continue;
        }

        if let Some(neighbors) = fwd_cand.get(&last_idx) {
            for &next_idx in neighbors {
                if path.contains(&next_idx) {
                    continue;
                }
                let Some(&h_next) = heuristic.get(&next_idx) else {
                    continue;
                };
                if let std::collections::btree_map::Entry::Vacant(e) =
                    edge_cache.entry((last_idx, next_idx))
                {
                    let witness = check_edge_smt_sat(
                        &owned_sorted[last_idx],
                        &owned_sorted[next_idx],
                        config,
                    )?;
                    e.insert(witness);
                }
                if edge_cache
                    .get(&(last_idx, next_idx))
                    .is_some_and(Option::is_some)
                {
                    let mut next_path = path.clone();
                    next_path.push(next_idx);
                    let next_g = g.saturating_add(1);
                    let next_f = next_g.saturating_add(h_next);
                    open.push(Reverse((next_f, next_g, next_path)));
                }
            }
        }
    }

    Ok(traces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_astar_composes_two_defects_and_rejects_unsat_edge() {
        let mut vars1 = BTreeMap::new();
        vars1.insert("req_count".to_string(), "(_ BitVec 32)".to_string());
        vars1.insert("alloc_bytes".to_string(), "(_ BitVec 32)".to_string());

        // D1: allocation-size wrap (`req_count * 4` wraps to small `alloc_bytes <= 16` while `req_count >= 16`).
        let d1 = DefectSummary {
            id: "D1_alloc_wrap".to_string(),
            func_name: "calc_alloc_size".to_string(),
            source_file: "compose_demo.c".to_string(),
            obligation_label: "calc_alloc_size:mul:UnsignedOverflow".to_string(),
            obligation_kind: "UnsignedOverflow".to_string(),
            class: DefectClass::MemoryBounds,
            scope: Scope::SharedObject("packet_buf".to_string()),
            state_vars: vars1,
            precondition_smt: "(bvuge req_count (_ bv16 32))".to_string(),
            postcondition_effect_smt:
                "(and (= alloc_bytes (bvmul req_count (_ bv4 32))) (bvugt alloc_bytes (_ bv0 32)) (bvule alloc_bytes (_ bv16 32)))"
                    .to_string(),
            is_entry_triggerable: true,
            is_critical_sink: false,
            witness_values: BTreeMap::new(),
        };

        // D2: OOB write triggers when `alloc_bytes <= 16` and `write_idx = 20 >= alloc_bytes`.
        let mut vars2 = BTreeMap::new();
        vars2.insert("alloc_bytes".to_string(), "(_ BitVec 32)".to_string());
        vars2.insert("write_idx".to_string(), "(_ BitVec 32)".to_string());
        let d2 = DefectSummary {
            id: "D2_oob_write".to_string(),
            func_name: "write_packet".to_string(),
            source_file: "compose_demo.c".to_string(),
            obligation_label: "write_packet:store:Oob".to_string(),
            obligation_kind: "Oob".to_string(),
            class: DefectClass::MemoryBounds,
            scope: Scope::SharedObject("packet_buf".to_string()),
            state_vars: vars2,
            precondition_smt:
                "(and (bvule alloc_bytes (_ bv16 32)) (= write_idx (_ bv20 32)) (bvuge write_idx alloc_bytes))"
                    .to_string(),
            postcondition_effect_smt: "(bvuge write_idx alloc_bytes)".to_string(),
            is_entry_triggerable: false,
            is_critical_sink: true,
            witness_values: BTreeMap::new(),
        };

        // D3: Unreachable decoy sink requiring `alloc_bytes > 1000` (UNSAT with D1's effect!).
        let mut vars3 = BTreeMap::new();
        vars3.insert("alloc_bytes".to_string(), "(_ BitVec 32)".to_string());
        let d3_unsat = DefectSummary {
            id: "D3_unsat_decoy".to_string(),
            func_name: "unreachable_sink".to_string(),
            source_file: "compose_demo.c".to_string(),
            obligation_label: "unreachable_sink:store:Oob".to_string(),
            obligation_kind: "Oob".to_string(),
            class: DefectClass::MemoryBounds,
            scope: Scope::SharedObject("packet_buf".to_string()),
            state_vars: vars3,
            precondition_smt: "(bvugt alloc_bytes (_ bv1000 32))".to_string(),
            postcondition_effect_smt: "true".to_string(),
            is_entry_triggerable: false,
            is_critical_sink: true,
            witness_values: BTreeMap::new(),
        };

        let cfg = ComposeConfig::default();
        let traces = match search_composed_traces(&[d1, d2, d3_unsat], &cfg) {
            Ok(t) => t,
            Err(e) => panic!("search_composed_traces failed: {e}"),
        };

        assert_eq!(traces.len(), 1);
        let tr = &traces[0];
        assert_eq!(tr.steps.len(), 2);
        assert_eq!(tr.steps[0].defect_id, "D1_alloc_wrap");
        assert_eq!(tr.steps[1].defect_id, "D2_oob_write");
        assert_eq!(tr.edge_witnesses.len(), 1);
        let alloc_bytes = tr.joint_model.get("alloc_bytes").copied().unwrap_or(0);
        assert!(alloc_bytes > 0 && alloc_bytes <= 16);
        assert_eq!(tr.joint_model.get("write_idx"), Some(&20));
    }
}
