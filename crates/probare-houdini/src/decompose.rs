//! Houdini: start with all candidate invariants, iteratively drop any candidate
//! that is not inductive relative to the survivors, until a greatest fixed point.
//! Solver-agnostic via `Oracle` (binds to the 5-solver Pantheon at the boundary).

/// Solver verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Verdict {
    Proved,
    Refuted,
    Unknown,
}

/// A candidate invariant (opaque predicate id + SMT formula).
#[derive(Debug, Clone)]
pub struct Candidate {
    /// Stable candidate index.
    pub id: usize,
    /// Owning component index.
    pub component: usize,
    /// SMT-LIB2 formula string.
    pub formula: String,
    /// Alive flag (monotonically transitions `true -> false`).
    pub alive: bool,
}

/// A system component (function/module/pipeline stage).
#[derive(Debug, Clone)]
pub struct Component {
    /// Component name.
    pub name: String,
    /// Local state variables owned by this component.
    pub local_vars: Vec<String>,
}

/// Oracle abstracting the 5-solver Pantheon (or a finite mock in tests).
pub trait Oracle {
    /// Does `Init` entail candidate `c`? (initiation: `UNSAT(Init ∧ ¬c)`).
    fn init_entails(&self, c: &Candidate) -> Verdict;
    /// Does `(∧ alive) ∧ c ∧ Trans` entail `c'`? (consecution: `UNSAT(∧alive ∧ c ∧ T ∧ ¬c')`).
    fn step_entails(&self, alive: &[&Candidate], c: &Candidate) -> Verdict;
    /// Does `(∧ survivors)` entail the global property `P`? (`UNSAT(∧survivors ∧ ¬P)`).
    fn compose_entails(&self, survivors: &[&Candidate], property: &str) -> Verdict;
}

/// Houdini greatest-fixed-point result.
#[derive(Debug, Clone)]
pub struct HoudiniResult {
    /// Indices of surviving inductive candidates.
    pub survivors: Vec<usize>,
    /// Indices of pruned non-inductive candidates.
    pub dropped: Vec<usize>,
    /// Whether the conjunction of survivors entails the target global property.
    pub property_proved: bool,
    /// Fixed-point iterations executed.
    pub iterations: usize,
}

/// Generate candidate invariants from component variables (range, bounds, pointer alignment).
pub fn generate_candidates(components: &[Component]) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut id = 0;
    for (ci, c) in components.iter().enumerate() {
        for v in &c.local_vars {
            out.push(Candidate {
                id,
                component: ci,
                formula: format!("(bvuge {v} (_ bv0 64))"),
                alive: true,
            });
            id += 1;
            out.push(Candidate {
                id,
                component: ci,
                formula: format!("(bvule {v} (_ bv{} 64))", u64::MAX),
                alive: true,
            });
            id += 1;
            out.push(Candidate {
                id,
                component: ci,
                formula: format!("(= (bvand {v} (_ bv7 64)) (_ bv0 64))"),
                alive: true,
            });
            id += 1;
        }
    }
    out
}

/// Build the SMT-LIB2 initiation query `Init ∧ ¬c` for Pantheon discharge.
pub fn init_query(init_smt: &str, c: &Candidate) -> String {
    format!(
        "(set-logic QF_ABV)\n(assert {init_smt})\n(assert (not {}))\n(check-sat)\n",
        c.formula
    )
}

/// Build the SMT-LIB2 consecution query `(∧ alive) ∧ T ∧ ¬c'` for Pantheon discharge.
pub fn step_query(alive: &[&Candidate], trans_smt: &str, c_prime: &str) -> String {
    let mut smt = String::from("(set-logic QF_ABV)\n");
    for a in alive {
        smt.push_str(&format!("(assert {})\n", a.formula));
    }
    smt.push_str(&format!("(assert {trans_smt})\n"));
    smt.push_str(&format!("(assert (not {c_prime}))\n(check-sat)\n"));
    smt
}

/// Build the SMT-LIB2 composition query `(∧ survivors) ∧ ¬P` for Pantheon discharge.
pub fn compose_query(survivors: &[&Candidate], property: &str) -> String {
    let mut smt = String::from("(set-logic QF_ABV)\n");
    for s in survivors {
        smt.push_str(&format!("(assert {})\n", s.formula));
    }
    smt.push_str(&format!("(assert (not {property}))\n(check-sat)\n"));
    smt
}

/// Run the Houdini greatest-fixed-point pruning engine on an explicit candidate list.
pub fn houdini_with_candidates(
    oracle: &dyn Oracle,
    mut cands: Vec<Candidate>,
    property: &str,
    max_iter: usize,
) -> HoudiniResult {
    let mut dropped = Vec::new();
    let mut iterations = 0;
    loop {
        iterations += 1;
        let mut changed = false;
        let alive_indices: Vec<usize> = cands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.alive)
            .map(|(idx, _)| idx)
            .collect();
        for idx in alive_indices {
            let c = cands[idx].clone();
            if oracle.init_entails(&c) == Verdict::Refuted {
                cands[idx].alive = false;
                dropped.push(c.id);
                changed = true;
                continue;
            }
            let alive: Vec<&Candidate> = cands.iter().filter(|x| x.alive).collect();
            if oracle.step_entails(&alive, &c) == Verdict::Refuted {
                cands[idx].alive = false;
                dropped.push(c.id);
                changed = true;
            }
        }
        if !changed || iterations >= max_iter {
            break;
        }
    }
    let survivors: Vec<usize> = cands.iter().filter(|c| c.alive).map(|c| c.id).collect();
    let alive_refs: Vec<&Candidate> = cands.iter().filter(|c| c.alive).collect();
    let property_proved = oracle.compose_entails(&alive_refs, property) == Verdict::Proved;
    HoudiniResult {
        survivors,
        dropped,
        property_proved,
        iterations,
    }
}

/// THE HOUDINI ENGINE: generate candidates from components and prune to greatest fixed point.
pub fn houdini(
    oracle: &dyn Oracle,
    components: &[Component],
    property: &str,
    max_iter: usize,
) -> HoudiniResult {
    let cands = generate_candidates(components);
    houdini_with_candidates(oracle, cands, property, max_iter)
}
