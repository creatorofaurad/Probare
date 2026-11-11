//! Finite-domain exploration engine for test verification.
//! Test-only support code with zero solver/verdict integration.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use probare_ir::{eval_formula, Formula, ModelValue as IrModelValue, Sort, Term};
use probare_vcgen::Obligation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestFallbackOutcome {
    Counterexample(HashMap<String, IrModelValue>),
    ExhaustedNoCounterexample,
    Inconclusive,
}

pub fn collect_term_vars(t: &Term, vars: &mut BTreeMap<String, Sort>) {
    match t {
        Term::Var(name, sort) => {
            vars.insert(name.clone(), sort.clone());
        }
        Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) => {}
        Term::BVAdd(a, b)
        | Term::BVSub(a, b)
        | Term::BVMul(a, b)
        | Term::BVUDiv(a, b)
        | Term::BVSDiv(a, b)
        | Term::BVURem(a, b)
        | Term::BVSRem(a, b)
        | Term::BVAnd(a, b)
        | Term::BVOr(a, b)
        | Term::BVXor(a, b)
        | Term::BVShl(a, b)
        | Term::BVLshr(a, b)
        | Term::BVAshr(a, b)
        | Term::Select(a, b)
        | Term::BVConcat(a, b) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => {
            collect_term_vars(a, vars);
        }
        Term::Store(a, b, c) | Term::Fma(a, b, c) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
            collect_term_vars(c, vars);
        }
        Term::Ite(c, a, b) => {
            collect_formula_vars(c, vars);
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
    }
}

pub fn collect_formula_vars(f: &Formula, vars: &mut BTreeMap<String, Sort>) {
    match f {
        Formula::Var(name) => {
            vars.insert(name.clone(), Sort::Bool);
        }
        Formula::Not(sub) => collect_formula_vars(sub, vars),
        Formula::And(args) | Formula::Or(args) => {
            for arg in args {
                collect_formula_vars(arg, vars);
            }
        }
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            collect_formula_vars(a, vars);
            collect_formula_vars(b, vars);
        }
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
        Formula::Forall { var, body, .. } | Formula::Exists { var, body, .. } => {
            collect_formula_vars(body, vars);
            vars.remove(var);
        }
        Formula::True | Formula::False => {}
    }
}

fn extract_const_index(t: &Term) -> Option<u128> {
    match t {
        Term::BitVecLit(v, _) => Some(*v),
        Term::ZeroExtend(_, inner) | Term::SignExtend(_, inner) => extract_const_index(inner),
        _ => None,
    }
}

fn collect_select_indices_term(t: &Term, target_arr: &str, indices: &mut BTreeSet<u128>) {
    match t {
        Term::Select(arr, idx) => {
            if let Term::Var(name, Sort::Array(..)) = arr.as_ref() {
                if name == target_arr {
                    if let Some(i) = extract_const_index(idx) {
                        indices.insert(i);
                    }
                }
            }
            collect_select_indices_term(arr, target_arr, indices);
            collect_select_indices_term(idx, target_arr, indices);
        }
        Term::Store(arr, idx, val) | Term::Fma(arr, idx, val) => {
            collect_select_indices_term(arr, target_arr, indices);
            collect_select_indices_term(idx, target_arr, indices);
            collect_select_indices_term(val, target_arr, indices);
        }
        Term::BVAdd(a, b)
        | Term::BVSub(a, b)
        | Term::BVMul(a, b)
        | Term::BVUDiv(a, b)
        | Term::BVSDiv(a, b)
        | Term::BVURem(a, b)
        | Term::BVSRem(a, b)
        | Term::BVAnd(a, b)
        | Term::BVOr(a, b)
        | Term::BVXor(a, b)
        | Term::BVShl(a, b)
        | Term::BVLshr(a, b)
        | Term::BVAshr(a, b)
        | Term::BVConcat(a, b) => {
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => {
            collect_select_indices_term(a, target_arr, indices);
        }
        Term::Ite(c, a, b) => {
            collect_select_indices_formula(c, target_arr, indices);
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Term::Var(..) | Term::BoolLit(..) | Term::BitVecLit(..) | Term::BigBitVecLit(..) => {}
    }
}

fn collect_select_indices_formula(f: &Formula, target_arr: &str, indices: &mut BTreeSet<u128>) {
    match f {
        Formula::Not(sub) => collect_select_indices_formula(sub, target_arr, indices),
        Formula::And(args) | Formula::Or(args) => {
            for arg in args {
                collect_select_indices_formula(arg, target_arr, indices);
            }
        }
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            collect_select_indices_formula(a, target_arr, indices);
            collect_select_indices_formula(b, target_arr, indices);
        }
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => {
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Formula::Forall { body, .. } | Formula::Exists { body, .. } => {
            collect_select_indices_formula(body, target_arr, indices);
        }
        Formula::Var(..) | Formula::True | Formula::False => {}
    }
}

struct VarDomain {
    name: String,
    ir_vals: Vec<IrModelValue>,
    exhaustive: bool,
}

pub fn solve_obligation_test_fallback(ob: &Obligation) -> TestFallbackOutcome {
    let mut vars = BTreeMap::new();
    for h in &ob.hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(&ob.goal, &mut vars);

    if vars.is_empty() {
        let env = HashMap::new();
        let mut hyps_hold = true;
        for h in &ob.hypotheses {
            if eval_formula(h, &env) != Ok(true) {
                hyps_hold = false;
                break;
            }
        }
        if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
            return TestFallbackOutcome::Counterexample(HashMap::new());
        } else {
            return TestFallbackOutcome::ExhaustedNoCounterexample;
        }
    }

    let mut domains: Vec<VarDomain> = Vec::new();

    for (name, sort) in vars {
        match sort {
            Sort::Bool => {
                domains.push(VarDomain {
                    name,
                    ir_vals: vec![IrModelValue::Bool(false), IrModelValue::Bool(true)],
                    exhaustive: true,
                });
            }
            Sort::BitVec(w) if w <= 8 => {
                let count = 1u128 << w;
                let mut ir_v = Vec::with_capacity(count as usize);
                for v in 0..count {
                    ir_v.push(IrModelValue::BitVec(v, w));
                }
                domains.push(VarDomain {
                    name,
                    ir_vals: ir_v,
                    exhaustive: true,
                });
            }
            Sort::Array(_, elem_sort) => {
                let mut indices = BTreeSet::new();
                for h in &ob.hypotheses {
                    collect_select_indices_formula(h, &name, &mut indices);
                }
                collect_select_indices_formula(&ob.goal, &name, &mut indices);
                if indices.is_empty() {
                    indices.insert(0);
                    indices.insert(1);
                }

                let idx_list: Vec<u128> = indices.into_iter().collect();
                let ew = match *elem_sort {
                    Sort::BitVec(w) => w,
                    _ => 8,
                };

                if ew <= 8 && idx_list.len() <= 2 {
                    let e_count = 1u128 << ew;
                    let mut ir_v = Vec::new();

                    if idx_list.len() == 1 {
                        for v in 0..e_count {
                            let mut map = HashMap::new();
                            map.insert(idx_list[0], v);
                            ir_v.push(IrModelValue::Array(map, 0));
                        }
                    } else if idx_list.len() == 2 {
                        for v0 in 0..e_count {
                            for v1 in 0..e_count {
                                let mut map = HashMap::new();
                                map.insert(idx_list[0], v0);
                                map.insert(idx_list[1], v1);
                                ir_v.push(IrModelValue::Array(map, 0));
                            }
                        }
                    }
                    domains.push(VarDomain {
                        name,
                        ir_vals: ir_v,
                        exhaustive: true,
                    });
                } else {
                    let mask = if ew >= 128 { !0 } else { (1u128 << ew) - 1 };
                    let mut cand = vec![0, 1, mask, 1u128 << (ew - 1), (1u128 << (ew - 1)) - 1];
                    for extra in [50, 100, 120, 200, 255] {
                        if extra <= mask {
                            cand.push(extra);
                        }
                    }
                    cand.sort();
                    cand.dedup();

                    let mut ir_v = Vec::new();
                    for &c in &cand {
                        let mut map = HashMap::new();
                        for &idx in &idx_list {
                            map.insert(idx, c);
                        }
                        ir_v.push(IrModelValue::Array(map, 0));
                    }
                    domains.push(VarDomain {
                        name,
                        ir_vals: ir_v,
                        exhaustive: false,
                    });
                }
            }
            Sort::BitVec(w) => {
                let mask = if w >= 128 { !0 } else { (1u128 << w) - 1 };
                let mut v_list = vec![0, 1, mask, 1u128 << (w - 1), (1u128 << (w - 1)) - 1];
                for extra in [50, 100, 120, 200, 255] {
                    if extra <= mask {
                        v_list.push(extra);
                    }
                }
                v_list.sort();
                v_list.dedup();

                let mut ir_v = Vec::new();
                for val in v_list {
                    ir_v.push(IrModelValue::BitVec(val, w));
                }
                domains.push(VarDomain {
                    name,
                    ir_vals: ir_v,
                    exhaustive: false,
                });
            }
        }
    }

    let all_exhaustive = domains.iter().all(|d| d.exhaustive);
    let total_states: u128 = domains.iter().map(|d| d.ir_vals.len() as u128).product();

    if all_exhaustive && total_states <= 150_000 {
        if domains.len() == 1 {
            let d0 = &domains[0];
            for iv in &d0.ir_vals {
                let mut env = HashMap::new();
                env.insert(d0.name.clone(), iv.clone());
                let mut hyps_hold = true;
                for h in &ob.hypotheses {
                    if eval_formula(h, &env) != Ok(true) {
                        hyps_hold = false;
                        break;
                    }
                }
                if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                    return TestFallbackOutcome::Counterexample(env);
                }
            }
            return TestFallbackOutcome::ExhaustedNoCounterexample;
        } else if domains.len() == 2 {
            let d0 = &domains[0];
            let d1 = &domains[1];
            for iv0 in &d0.ir_vals {
                for iv1 in &d1.ir_vals {
                    let mut env = HashMap::new();
                    env.insert(d0.name.clone(), iv0.clone());
                    env.insert(d1.name.clone(), iv1.clone());
                    let mut hyps_hold = true;
                    for h in &ob.hypotheses {
                        if eval_formula(h, &env) != Ok(true) {
                            hyps_hold = false;
                            break;
                        }
                    }
                    if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                        return TestFallbackOutcome::Counterexample(env);
                    }
                }
            }
            return TestFallbackOutcome::ExhaustedNoCounterexample;
        }
    }

    TestFallbackOutcome::Inconclusive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fallback_outcomes_and_coverage() {
        // 1. Tautology over small bitvector exhausts cleanly
        let ob_tautology = Obligation {
            id: probare_vcgen::ObligationId(1),
            label: "taut".into(),
            hypotheses: vec![],
            goal: Formula::Eq(
                Box::new(Term::Var("x".into(), Sort::BitVec(8))),
                Box::new(Term::Var("x".into(), Sort::BitVec(8))),
            ),
            span: probare_core::Span::new(0, 0),
        };
        assert_eq!(
            solve_obligation_test_fallback(&ob_tautology),
            TestFallbackOutcome::ExhaustedNoCounterexample
        );

        // 2. Falsity over small bitvector finds counterexample
        let ob_false = Obligation {
            id: probare_vcgen::ObligationId(2),
            label: "falsity".into(),
            hypotheses: vec![],
            goal: Formula::False,
            span: probare_core::Span::new(0, 0),
        };
        assert!(matches!(
            solve_obligation_test_fallback(&ob_false),
            TestFallbackOutcome::Counterexample(_)
        ));

        // 3. Large 64-bit integer domain is inconclusive (cannot prove without real solver)
        let ob_large = Obligation {
            id: probare_vcgen::ObligationId(3),
            label: "large_u64".into(),
            hypotheses: vec![],
            goal: Formula::Eq(
                Box::new(Term::Var("needle".into(), Sort::BitVec(64))),
                Box::new(Term::BitVecLit(0, 64)),
            ),
            span: probare_core::Span::new(0, 0),
        };
        assert_eq!(
            solve_obligation_test_fallback(&ob_large),
            TestFallbackOutcome::Inconclusive
        );
    }
}
