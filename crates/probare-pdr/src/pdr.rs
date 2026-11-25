//! IC3/PDR engine. Frames `F_0 = Init`, `F_i` overapproximate states reachable in <= `i` steps.
//! Each frame is a set of lemmas (negated bad cubes). Blocks bad cubes via recursive
//! obligation discharge, generalizes lemmas via literal dropping, propagates lemmas forward,
//! and converges when `F_i ⊆ F_{i+1}` (inductive invariant found).

/// A literal: `(variable_id, polarity)`.
pub type Lit = (u32, bool);

/// A cube: conjunction of literals.
pub type Cube = Vec<Lit>;

/// PDR verification outcome.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum PdrResult {
    Proved { invariant: Vec<Cube> },
    Refuted { counterexample: Vec<Cube> },
    Unknown,
}

/// SAT oracle abstracting the SMT bridge. Cubes are over current-state variables;
/// primed variables are handled internally by the oracle's transition encoding.
pub trait SatOracle {
    /// `SAT(Init ∧ cube)`?
    fn sat_init(&self, cube: &Cube) -> bool;
    /// `SAT(F_i ∧ T ∧ cube')` where `F_i = ∧_{l ∈ frame} ¬l`.
    /// If SAT, returns a current-state predecessor witness cube.
    fn sat_step(&self, frame: &[Cube], cube: &Cube) -> Option<Cube>;
    /// `SAT(F_i ∧ T ∧ Bad')`? If SAT, returns a current-state predecessor witness cube.
    fn sat_bad(&self, frame: &[Cube]) -> Option<Cube>;
}

/// Maximum recursive blocking steps per frame to guarantee termination on adversarial oracles.
const MAX_BLOCK_ITERS: usize = 4096;

/// THE IC3/PDR ENGINE.
pub fn ic3(oracle: &dyn SatOracle, max_frames: usize) -> PdrResult {
    // frames[0] lazily refines F_0 = Init by blocking non-initial states encountered at depth 0.
    // frames[1..=k] hold inductive lemmas ¬cube valid at depth i.
    let mut frames: Vec<Vec<Cube>> = vec![Vec::new()];

    // Check 0-step violation: does any initial state immediately transition to Bad?
    // (Handled inside k=1 via `sat_init(&witness)` as well.)
    for k in 1..=max_frames {
        while frames.len() <= k {
            frames.push(Vec::new());
        }
        // 1. Block all bad predecessors reachable from F_{k-1}.
        let mut guard = 0usize;
        while let Some(witness) = oracle.sat_bad(&frames[k - 1]) {
            guard += 1;
            if guard > MAX_BLOCK_ITERS {
                return PdrResult::Unknown;
            }
            if k == 1 && !oracle.sat_init(&witness) {
                // Witness is not in F_0 = Init: lazily refine F_0 and retry.
                if !frames[0].contains(&witness) {
                    frames[0].push(witness);
                    continue;
                }
                return PdrResult::Unknown;
            }
            match block(oracle, &mut frames, k - 1, witness) {
                Ok(true) => {}
                Ok(false) => return PdrResult::Unknown,
                Err(cex) => return PdrResult::Refuted { counterexample: cex },
            }
        }
        // 2. Propagate lemmas forward: if inductive rel F_i, copy to F_{i+1}.
        for i in 1..k {
            let lemmas = frames[i].clone();
            for lemma in lemmas {
                if oracle.sat_step(&frames[i], &lemma).is_none() && !frames[i + 1].contains(&lemma)
                {
                    frames[i + 1].push(lemma);
                }
            }
        }
        // 3. Convergence check: F_i ⊆ F_{i+1} syntactically ⇒ F_i = F_{i+1} is inductive.
        // Note: if k >= 2 and frames[1] is empty while sat_bad(&frames[1]) was None,
        // `true` is already an inductive invariant excluding Bad!
        for i in 1..k {
            if frames[i].iter().all(|l| frames[i + 1].contains(l))
                && (!frames[i].is_empty() || oracle.sat_bad(&frames[i]).is_none())
            {
                return PdrResult::Proved {
                    invariant: frames[i].clone(),
                };
            }
        }
    }
    PdrResult::Unknown
}

/// Block `cube` at frame `i`: prove no state in `F_i` satisfies `cube` (by proving `F_{i-1} ∧ T ∧ cube'` UNSAT).
/// Returns `Err(cex)` with the concrete trace starting in `Init` if reachable.
fn block(
    oracle: &dyn SatOracle,
    frames: &mut Vec<Vec<Cube>>,
    i: usize,
    cube: Cube,
) -> Result<bool, Vec<Cube>> {
    if oracle.sat_init(&cube) {
        return Err(vec![cube]);
    }
    if i == 0 {
        if !frames[0].contains(&cube) {
            frames[0].push(cube);
        }
        return Ok(true);
    }
    let mut guard = 0usize;
    loop {
        guard += 1;
        if guard > MAX_BLOCK_ITERS {
            return Ok(false);
        }
        match oracle.sat_step(&frames[i - 1], &cube) {
            None => {
                // Inductive relative to F_{i-1}: generalize and push lemma ¬g into F_1..=F_i.
                let g = generalize(oracle, &frames[i - 1], cube);
                for frame in frames.iter_mut().take(i + 1).skip(1) {
                    if !frame.contains(&g) {
                        frame.push(g.clone());
                    }
                }
                return Ok(true);
            }
            Some(pred) => {
                if i == 1 && !oracle.sat_init(&pred) {
                    // Predecessor is outside F_0 = Init: lazily exclude from F_0 and retry.
                    if !frames[0].contains(&pred) {
                        frames[0].push(pred);
                        continue;
                    }
                    return Ok(false);
                }
                match block(oracle, frames, i - 1, pred) {
                    Ok(true) => {}
                    Ok(false) => return Ok(false),
                    Err(mut cex) => {
                        cex.push(cube);
                        return Err(cex);
                    }
                }
            }
        }
    }
}

/// Generalize: drop literals while `cube` remains excluded by `Init` and inductive relative to `frame`.
fn generalize(oracle: &dyn SatOracle, frame: &[Cube], cube: Cube) -> Cube {
    let mut g = cube;
    let mut idx = 0;
    while idx < g.len() {
        let mut trial = g.clone();
        trial.remove(idx);
        if !trial.is_empty()
            && !oracle.sat_init(&trial)
            && oracle.sat_step(frame, &trial).is_none()
        {
            g = trial;
        } else {
            idx += 1;
        }
    }
    g
}
