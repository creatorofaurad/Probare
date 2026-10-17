//! Constrained Horn Clause (CHC) Emitter for Unbounded Verification.
//!
//! Encodes unbounded program loops into standard SMT-LIB2 HORN logic for resolution
//! by Horn/PDR/Spacer engines (such as Z3's fixedpoint solver).
//!
//! # First Principles of Loop Invariant Synthesis (CHC Physics)
//!
//! An unbounded verification problem asks whether a safety property P holds across ALL
//! possible executions of a loop regardless of trip count (k -> ∞).
//!
//! Bounded model checking (BMC) only unrolls a loop K times. If an exploit requires K+1
//! iterations, BMC is blind to it. Conversely, if a loop is safe for all iterations, BMC
//! cannot prove it.
//!
//! CHC solves this by formulating inductive invariant synthesis:
//! We seek an uninterpreted predicate `inv(v_1, ..., v_n)` satisfying 3 constraints:
//!
//! 1. **Base Case (Initiation / Entry Condition):**
//!    `(assert (forall (V) (=> init(V) (inv V))))`
//!    Every concrete state satisfying the precondition/loop entry must be inside the invariant envelope.
//!
//! 2. **Inductive Step (Consecution / Transition Relation):**
//!    `(assert (forall (V V') (=> (and (inv V) trans(V, V')) (inv V'))))`
//!    If the loop starts in a state satisfying `inv`, any valid single execution step `trans(V, V')`
//!    must leave the system in a state that also satisfies `inv`.
//!
//! 3. **Safety Query (Consecution to Property / Error Refutation):**
//!    `(assert (forall (V) (=> (inv V) safe(V))))`
//!    Every state inside the inductive invariant `inv` must strictly satisfy the safety specification.
//!    Equivalently in refutation form: `(=> (and (inv V) (not safe(V))) false)`.

use std::collections::{BTreeMap, BTreeSet};

use probare_ir::{Formula, Sort};

use crate::bridge::{emit_sort, format_symbol, ProbareSmtEmitter};

/// Extracts all free variables and their sorts from a formula.
pub fn collect_formula_vars(formula: &Formula, vars: &mut BTreeMap<String, Sort>) {
    let mut emitter = ProbareSmtEmitter::new();
    emitter.count_formula(formula);
    for (name, sort) in emitter.declared_vars {
        vars.entry(name).or_insert(sort);
    }
}

/// Identifies primary variables from their primed counterparts (e.g., `x` from `x_next` or `x'`).
pub fn split_current_and_next_vars(
    all_vars: &BTreeMap<String, Sort>,
) -> (BTreeMap<String, Sort>, BTreeMap<String, Sort>) {
    let mut current_vars = BTreeMap::new();
    let mut next_vars = BTreeMap::new();

    for (name, sort) in all_vars {
        if name.ends_with("_next") || name.ends_with('\'') {
            next_vars.insert(name.clone(), sort.clone());
        } else {
            current_vars.insert(name.clone(), sort.clone());
        }
    }

    (current_vars, next_vars)
}

/// Emits an SMT-LIB2 Constrained Horn Clause (HORN logic) query for Z3's fixedpoint solver.
///
/// Encodes:
/// - Base Case: `Init(V) => Inv(V)`
/// - Transition Step: `Inv(V) ∧ Trans(V, V') => Inv(V')`
/// - Safety Query: `Inv(V) => Safe(V)`
pub fn emit_chc(
    init_formula: &Formula,
    transition_formula: &Formula,
    safety_query: &Formula,
) -> String {
    let mut all_vars = BTreeMap::new();
    collect_formula_vars(init_formula, &mut all_vars);
    collect_formula_vars(transition_formula, &mut all_vars);
    collect_formula_vars(safety_query, &mut all_vars);

    let (current_vars, next_vars) = split_current_and_next_vars(&all_vars);

    // If next_vars weren't explicitly named with _next, generate synthetic bindings for current_vars
    let mut sorted_current: Vec<(String, Sort)> = current_vars.into_iter().collect();
    // Deterministic ordering
    sorted_current.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = String::with_capacity(4096);

    // 1. Logic and Engine Configuration
    out.push_str("; =========================================================\n");
    out.push_str("; Probare Unbounded Verification - Constrained Horn Clauses\n");
    out.push_str("; Target Engine: Z3 Fixedpoint / Spacer (PDR)\n");
    out.push_str("; =========================================================\n\n");
    out.push_str("(set-logic HORN)\n");
    out.push_str("(set-option :fp.engine spacer)\n");
    out.push_str("(set-option :fp.xform.slice true)\n");
    out.push_str("(set-option :fp.xform.inline_linear true)\n\n");

    // 2. Declare Uninterpreted Relation `inv`
    // Represents the candidate inductive invariant envelope.
    let rel_param_sorts: Vec<String> = sorted_current
        .iter()
        .map(|(_, s)| emit_sort(s))
        .collect();
    let rel_sort_signature = rel_param_sorts.join(" ");

    out.push_str(&format!(
        "(declare-rel inv ({}))\n\n",
        rel_sort_signature
    ));

    // Variable list formatted for relation call: (inv v1 v2 ...)
    let current_call_args: Vec<String> = sorted_current
        .iter()
        .map(|(n, _)| format_symbol(n))
        .collect();
    let inv_current_call = format!("(inv {})", current_call_args.join(" "));

    // Map next state variables: prefer explicit `name_next` if in next_vars, else generate
    let next_call_args: Vec<String> = sorted_current
        .iter()
        .map(|(n, _)| {
            let next_name = format!("{}_next", n);
            if next_vars.contains_key(&next_name) {
                format_symbol(&next_name)
            } else {
                format_symbol(&next_name)
            }
        })
        .collect();
    let inv_next_call = format!("(inv {})", next_call_args.join(" "));

    // Collect all quantified variables for each clause
    // Clause 1: Base Case (Quantified over current_vars)
    let quant_current: Vec<String> = sorted_current
        .iter()
        .map(|(n, s)| format!("({} {})", format_symbol(n), emit_sort(s)))
        .collect();

    // Clause 2: Transition (Quantified over current_vars + next_vars)
    let mut transition_quant_set = BTreeSet::new();
    let mut transition_quant_vars = Vec::new();
    for (n, s) in &sorted_current {
        if transition_quant_set.insert(n.clone()) {
            transition_quant_vars.push(format!("({} {})", format_symbol(n), emit_sort(s)));
        }
        let next_n = format!("{}_next", n);
        if transition_quant_set.insert(next_n.clone()) {
            transition_quant_vars.push(format!("({} {})", format_symbol(&next_n), emit_sort(s)));
        }
    }
    // Also include any other vars discovered in transition_formula
    for (n, s) in &all_vars {
        if transition_quant_set.insert(n.clone()) {
            transition_quant_vars.push(format!("({} {})", format_symbol(n), emit_sort(s)));
        }
    }

    // Pass 2 SMT emitters for subformulas
    let mut emitter_init = ProbareSmtEmitter::new();
    let init_str = emitter_init.emit_formula(init_formula);

    let mut emitter_trans = ProbareSmtEmitter::new();
    let trans_str = emitter_trans.emit_formula(transition_formula);

    let mut emitter_safe = ProbareSmtEmitter::new();
    let safe_str = emitter_safe.emit_formula(safety_query);

    // ------------------------------------------------------------------------
    // CLAUSE 1: BASE CASE (Initiation)
    // ------------------------------------------------------------------------
    // Physics: Every state matching the loop precondition must satisfy the invariant.
    // Init(V) => Inv(V)
    out.push_str("; --- Clause 1: Base Case (Initiation) ---\n");
    if quant_current.is_empty() {
        out.push_str(&format!("(assert (=> {} {}))\n\n", init_str, inv_current_call));
    } else {
        out.push_str(&format!(
            "(assert (forall ({})\n  (=> {}\n      {})))\n\n",
            quant_current.join(" "),
            init_str,
            inv_current_call
        ));
    }

    // ------------------------------------------------------------------------
    // CLAUSE 2: INDUCTIVE STEP (Consecution)
    // ------------------------------------------------------------------------
    // Physics: If Inv holds at state V, and loop transition Trans(V, V') occurs,
    // Inv must hold at state V'.
    // Inv(V) ∧ Trans(V, V') => Inv(V')
    out.push_str("; --- Clause 2: Inductive Transition Step (Consecution) ---\n");
    out.push_str(&format!(
        "(assert (forall ({})\n  (=> (and {}\n           {})\n      {})))\n\n",
        transition_quant_vars.join(" "),
        inv_current_call,
        trans_str,
        inv_next_call
    ));

    // ------------------------------------------------------------------------
    // CLAUSE 3: SAFETY QUERY (Property Consecution)
    // ------------------------------------------------------------------------
    // Physics: Every state enclosed by the inductive invariant envelope must
    // strictly satisfy the safety property. Any violation is unreachable.
    // Inv(V) => Safe(V)
    out.push_str("; --- Clause 3: Safety Invariant Query ---\n");
    if quant_current.is_empty() {
        out.push_str(&format!("(assert (=> {} {}))\n\n", inv_current_call, safe_str));
    } else {
        out.push_str(&format!(
            "(assert (forall ({})\n  (=> {}\n      {})))\n\n",
            quant_current.join(" "),
            inv_current_call,
            safe_str
        ));
    }

    out.push_str("; --- Solver Execution ---\n");
    out.push_str("(check-sat)\n");
    out.push_str("(get-model)\n");

    out
}

/// Parses the inductive invariant model emitted by Z3's fixedpoint engine.
///
/// When Z3 answers `sat` for a CHC query, the property holds for all infinite iterations.
/// `(get-model)` yields a definition of the synthesized invariant:
/// `(define-fun inv ((x (_ BitVec 32))) Bool <EXPRESSION>)`
///
/// This function extracts `<EXPRESSION>` so it can be ingested as an inductive hypothesis / assume.
pub fn parse_invariant(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    if !trimmed.contains("sat") || trimmed.contains("unsat") {
        return None;
    }

    // Find the definition of `inv`
    let target = "(define-fun inv";
    let start_idx = trimmed.find(target)?;
    let slice = &trimmed[start_idx..];

    // Count parenthesis balance to extract the complete define-fun sexpr
    let mut depth = 0;
    let mut end_idx = 0;
    let mut found_open = false;

    for (i, c) in slice.char_indices() {
        if c == '(' {
            depth += 1;
            found_open = true;
        } else if c == ')' {
            depth -= 1;
            if found_open && depth == 0 {
                end_idx = i + 1;
                break;
            }
        }
    }

    if end_idx == 0 {
        return None;
    }

    let def_sexpr = &slice[..end_idx];

    // Extract the body expression:
    // (define-fun inv ((x ...)) Bool <BODY>)
    // Tokenize parentheses at outer level
    let mut tokens = Vec::new();
    let mut curr = String::new();
    let mut paren_depth = 0;

    for ch in def_sexpr.chars() {
        if ch == '(' {
            if paren_depth > 0 {
                curr.push(ch);
            }
            paren_depth += 1;
        } else if ch == ')' {
            paren_depth -= 1;
            if paren_depth == 0 {
                if !curr.trim().is_empty() {
                    tokens.push(curr.trim().to_string());
                    curr.clear();
                }
            } else {
                curr.push(ch);
            }
        } else if paren_depth == 1 && ch.is_whitespace() {
            if !curr.trim().is_empty() {
                tokens.push(curr.trim().to_string());
                curr.clear();
            }
        } else {
            curr.push(ch);
        }
    }

    // The body expression is the last element inside (define-fun ...)
    if tokens.len() >= 4 {
        Some(tokens[tokens.len() - 1].clone())
    } else {
        // Fallback: return the raw define-fun sexpr
        Some(def_sexpr.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_ir::Term;

    #[test]
    fn test_emit_chc_structure() {
        // Loop:
        // x = 0;
        // while (...) { x = x + 1; }
        // assert(x >= 0);

        let x = Term::var("x", Sort::BitVec(32));
        let x_next = Term::var("x_next", Sort::BitVec(32));

        // Init: x == 0
        let init = Formula::Eq(Box::new(x.clone()), Box::new(Term::BitVecLit(0, 32)));

        // Trans: x_next == x + 1
        let trans = Formula::Eq(
            Box::new(x_next.clone()),
            Box::new(Term::BVAdd(Box::new(x.clone()), Box::new(Term::BitVecLit(1, 32)))),
        );

        // Safe: x >= 0 (in unsigned bitvector, always true, or x <= 1000)
        let safe = Formula::BvULe(Box::new(x.clone()), Box::new(Term::BitVecLit(1000, 32)));

        let chc_script = emit_chc(&init, &trans, &safe);

        assert!(chc_script.contains("(set-logic HORN)"));
        assert!(chc_script.contains("(declare-rel inv ((_ BitVec 32)))"));
        assert!(chc_script.contains("; --- Clause 1: Base Case (Initiation) ---"));
        assert!(chc_script.contains("; --- Clause 2: Inductive Transition Step (Consecution) ---"));
        assert!(chc_script.contains("; --- Clause 3: Safety Invariant Query ---"));
        assert!(chc_script.contains("(check-sat)"));
        assert!(chc_script.contains("(get-model)"));
    }

    #[test]
    fn test_parse_invariant_model() {
        let z3_output = r#"
sat
(model
  (define-fun inv ((x!0 (_ BitVec 32))) Bool
    (bvule x!0 (_ bv1000 32)))
)
"#;

        let parsed = parse_invariant(z3_output);
        assert!(parsed.is_some());
        let inv_expr = parsed.unwrap();
        assert!(inv_expr.contains("bvule x!0 (_ bv1000 32)"));
    }
}
