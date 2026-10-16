//! Concrete model replay via the logic-IR evaluator (playbook T5).
//!
//! The `.prb` path replays in `probare-interp`; the C path replays by
//! evaluating the obligation's own negated verification condition against the
//! solver's counter-model using the concrete evaluator in `probare-ir`. This is
//! an independent check (a hand-written evaluator, separate from the solvers)
//! that the model genuinely triggers the undefined behaviour.

use std::collections::HashMap;

use probare_driver::{Model, ModelValue};
use probare_ir::eval::{eval_formula, ModelValue as IrModelValue};
use probare_ir::Formula;

/// Whether the model confirms the obligation violation: every hypothesis
/// evaluates true and the goal evaluates false under the model assignment.
pub fn replay_confirms(hypotheses: &[Formula], goal: &Formula, model: &Model) -> bool {
    let env = model_to_env(model);
    let hyps_hold = hypotheses
        .iter()
        .all(|h| matches!(eval_formula(h, &env), Ok(true)));
    let goal_fails = matches!(eval_formula(goal, &env), Ok(false));
    hyps_hold && goal_fails
}

/// Converts a solver model into the logic-IR evaluator's environment.
///
/// Bit-vector values are re-interpreted as their raw (unsigned) bit pattern at
/// the declared width, since the concrete evaluator operates on bit patterns.
/// Array values (the memory model's byte/flag arrays) are converted to the
/// evaluator's `(map, default)` representation so `Select`/`Store` replay.
fn model_to_env(model: &Model) -> HashMap<String, IrModelValue> {
    fn to_u128(v: &ModelValue) -> Option<u128> {
        match v {
            ModelValue::BitVec { value, width } => {
                let mask = if *width >= 128 {
                    u128::MAX
                } else {
                    (1u128 << width) - 1
                };
                Some((*value as u128) & mask)
            }
            ModelValue::Bool(b) => Some(if *b { 1 } else { 0 }),
            _ => None,
        }
    }

    model
        .bindings
        .iter()
        .filter_map(|(name, value)| match value {
            ModelValue::BitVec { value, width } => {
                let mask = if *width >= 128 {
                    u128::MAX
                } else {
                    (1u128 << width) - 1
                };
                let bits = (*value as u128) & mask;
                Some((name.clone(), IrModelValue::BitVec(bits, *width)))
            }
            ModelValue::Bool(b) => Some((name.clone(), IrModelValue::Bool(*b))),
            ModelValue::MapArray { default, stores } => {
                let default_val = to_u128(default)?;
                let mut map: HashMap<u128, u128> = HashMap::new();
                for (idx, val) in stores {
                    map.insert(*idx, to_u128(val)?);
                }
                Some((name.clone(), IrModelValue::Array(map, default_val)))
            }
            ModelValue::Array(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_ir::{Formula, Term};

    #[test]
    fn confirms_when_hypotheses_true_and_goal_false() {
        // hypotheses = [a != 0], goal = false
        let hyps = vec![Formula::True];
        let goal = Formula::False;
        let model = Model::new();
        assert!(replay_confirms(&hyps, &goal, &model));
    }

    #[test]
    fn rejects_when_goal_true() {
        let hyps = vec![Formula::True];
        let goal = Formula::True;
        let model = Model::new();
        assert!(!replay_confirms(&hyps, &goal, &model));
    }

    #[test]
    fn bitvec_negative_value_masked() {
        let mut model = Model::new();
        model.insert(
            "x".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: -1,
            },
        );
        let env = model_to_env(&model);
        match env.get("x") {
            Some(IrModelValue::BitVec(bits, 8)) => assert_eq!(*bits, 0xFF),
            other => panic!("unexpected env value: {other:?}"),
        }
        // x == 255 (bit pattern) should evaluate true with goal x == 255.
        let term = Term::var("x", probare_ir::Sort::BitVec(8));
        let goal = Formula::eq(term, Term::bv_lit(255, 8));
        assert!(matches!(eval_formula(&goal, &env), Ok(true)));
    }
}
