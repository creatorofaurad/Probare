//! Constrained Horn Clause (CHC / `HORN`) SMT-LIB 2 emitter for multi-solver CHC engines.
//!
//! Targets Z3 Spacer, cvc5's CHC engine, and standard SMT-LIB 2 `HORN` scripts for
//! inductive loop invariant synthesis, recursive C functions, and nested-loop verification.

use std::collections::BTreeMap;
use std::fmt;

use probare_ir::{Formula, Sort, Term};

use crate::emitter::{emit_formula, emit_sort, emit_term, format_symbol};

/// Target CHC solver dialect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChcDialect {
    /// Z3 Spacer fixedpoint engine (`(set-logic HORN)` + optional `(get-model)`).
    Z3Spacer,
    /// cvc5 SyGuS/CHC engine (`(set-logic HORN)`).
    Cvc5Chc,
    /// Pure SMT-LIB 2.6 `HORN` standard output.
    StandardHorn,
}

/// Uninterpreted relational predicate declaration `P(s_1, ..., s_k) -> Bool`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChcPredicate {
    /// Predicate symbol name (e.g. `"Inv_loop0"`).
    pub name: String,
    /// Ordered parameter sorts.
    pub param_sorts: Vec<Sort>,
}

/// Application of a declared CHC predicate to argument terms: `(P t_1 ... t_k)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChcPredApp {
    /// Target predicate name (must exist in [`ChcSystem::predicates`]).
    pub predicate: String,
    /// Argument terms matching `param_sorts` arity.
    pub args: Vec<Term>,
}

/// Consequent (head) of a Constrained Horn Clause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChcHead {
    /// Inductive predicate application `P(args...)`.
    Predicate(ChcPredApp),
    /// Safety query head `false` (`body /\ constraint => false`).
    Query,
}

/// A single Constrained Horn Clause: `forall vars. (body_preds /\ constraint) => head`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChcRule {
    /// Optional human-readable comment/label for traceability.
    pub label: Option<String>,
    /// Universally quantified rule variables sorted deterministically via [`BTreeMap`].
    pub vars: BTreeMap<String, Sort>,
    /// Predicate applications in the rule antecedent (empty for base-case fact rules).
    pub body_preds: Vec<ChcPredApp>,
    /// Background theory constraint formula in the rule antecedent.
    pub constraint: Formula,
    /// Consequent predicate or `false` query.
    pub head: ChcHead,
}

/// Complete Constrained Horn Clause verification system.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChcSystem {
    /// Declared uninterpreted relational predicates keyed deterministically by name.
    pub predicates: BTreeMap<String, ChcPredicate>,
    /// Ordered Horn rules (init facts, inductive transitions, safety queries).
    pub rules: Vec<ChcRule>,
}

/// Validation errors detected prior to emitting a CHC script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChcEmitError {
    /// Rule references an undeclared predicate symbol.
    UndeclaredPredicate(String),
    /// Predicate application argument count disagrees with declaration.
    ArityMismatch {
        /// Predicate name.
        predicate: String,
        /// Declared arity.
        expected: usize,
        /// Supplied argument count.
        actual: usize,
    },
    /// CHC system has no safety query (`ChcHead::Query`) rule.
    MissingQueryRule,
}

impl fmt::Display for ChcEmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndeclaredPredicate(p) => write!(f, "undeclared CHC predicate `{p}`"),
            Self::ArityMismatch {
                predicate,
                expected,
                actual,
            } => write!(
                f,
                "CHC predicate `{predicate}` arity mismatch: expected {expected}, got {actual}"
            ),
            Self::MissingQueryRule => write!(f, "CHC system contains no Query (false) clause"),
        }
    }
}

impl std::error::Error for ChcEmitError {}

impl ChcSystem {
    /// Creates an empty [`ChcSystem`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares an uninterpreted relational predicate `name(param_sorts...) -> Bool`.
    pub fn declare_predicate(&mut self, name: impl Into<String>, param_sorts: Vec<Sort>) {
        let sym = name.into();
        self.predicates.insert(
            sym.clone(),
            ChcPredicate {
                name: sym,
                param_sorts,
            },
        );
    }

    /// Appends a Horn clause rule to the system.
    pub fn add_rule(&mut self, rule: ChcRule) {
        self.rules.push(rule);
    }

    /// Validates all predicate references, arities, and presence of at least one safety query.
    pub fn validate(&self) -> Result<(), ChcEmitError> {
        let mut has_query = false;
        for rule in &self.rules {
            for app in &rule.body_preds {
                self.check_app(app)?;
            }
            match &rule.head {
                ChcHead::Predicate(app) => self.check_app(app)?,
                ChcHead::Query => has_query = true,
            }
        }
        if !has_query {
            return Err(ChcEmitError::MissingQueryRule);
        }
        Ok(())
    }

    fn check_app(&self, app: &ChcPredApp) -> Result<(), ChcEmitError> {
        let Some(decl) = self.predicates.get(&app.predicate) else {
            return Err(ChcEmitError::UndeclaredPredicate(app.predicate.clone()));
        };
        if decl.param_sorts.len() != app.args.len() {
            return Err(ChcEmitError::ArityMismatch {
                predicate: app.predicate.clone(),
                expected: decl.param_sorts.len(),
                actual: app.args.len(),
            });
        }
        Ok(())
    }
}

fn emit_pred_app(app: &ChcPredApp) -> String {
    let name = format_symbol(&app.predicate);
    if app.args.is_empty() {
        name
    } else {
        let args: Vec<String> = app.args.iter().map(emit_term).collect();
        format!("({name} {})", args.join(" "))
    }
}

/// Emits a validated SMT-LIB 2 `HORN` script for `system` targeting `dialect`.
pub fn emit_chc_query(
    system: &ChcSystem,
    dialect: ChcDialect,
    produce_model: bool,
) -> Result<String, ChcEmitError> {
    system.validate()?;

    let mut out = String::new();
    if produce_model {
        out.push_str("(set-option :produce-models true)\n");
    }
    out.push_str("(set-logic HORN)\n");

    for pred in system.predicates.values() {
        let sorts: Vec<String> = pred.param_sorts.iter().map(emit_sort).collect();
        out.push_str(&format!(
            "(declare-fun {} ({}) Bool)\n",
            format_symbol(&pred.name),
            sorts.join(" ")
        ));
    }

    for rule in &system.rules {
        if let Some(label) = &rule.label {
            out.push_str(&format!("; {label}\n"));
        }

        let mut body_parts: Vec<String> = rule.body_preds.iter().map(emit_pred_app).collect();
        if rule.constraint != Formula::True {
            body_parts.push(emit_formula(&rule.constraint));
        }

        let body_expr = if body_parts.is_empty() {
            "true".to_string()
        } else if body_parts.len() == 1 {
            body_parts.remove(0)
        } else {
            format!("(and {})", body_parts.join(" "))
        };

        let head_expr = match &rule.head {
            ChcHead::Predicate(app) => emit_pred_app(app),
            ChcHead::Query => "false".to_string(),
        };

        let implication = format!("(=> {body_expr} {head_expr})");

        if rule.vars.is_empty() {
            out.push_str(&format!("(assert {implication})\n"));
        } else {
            let binders: Vec<String> = rule
                .vars
                .iter()
                .map(|(v, s)| format!("({} {})", format_symbol(v), emit_sort(s)))
                .collect();
            out.push_str(&format!(
                "(assert (forall ({}) {implication}))\n",
                binders.join(" ")
            ));
        }
    }

    out.push_str("(check-sat)\n");
    if produce_model && matches!(dialect, ChcDialect::Z3Spacer | ChcDialect::Cvc5Chc) {
        out.push_str("(get-model)\n");
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_smtlib;

    #[test]
    fn test_chc_loop_invariant_emission() {
        let mut sys = ChcSystem::new();
        sys.declare_predicate("Inv", vec![Sort::bitvec(32)]);

        let i = Term::var("i", Sort::bitvec(32));
        let i_next = Term::var("i_next", Sort::bitvec(32));

        // Base: i == 0 => Inv(i)
        let mut v_init = BTreeMap::new();
        v_init.insert("i".to_string(), Sort::bitvec(32));
        sys.add_rule(ChcRule {
            label: Some("init".to_string()),
            vars: v_init,
            body_preds: vec![],
            constraint: Formula::eq(i.clone(), Term::bv_lit(0, 32)),
            head: ChcHead::Predicate(ChcPredApp {
                predicate: "Inv".to_string(),
                args: vec![i.clone()],
            }),
        });

        // Step: Inv(i) /\ i <u 10 /\ i_next == i + 1 => Inv(i_next)
        let mut v_step = BTreeMap::new();
        v_step.insert("i".to_string(), Sort::bitvec(32));
        v_step.insert("i_next".to_string(), Sort::bitvec(32));
        sys.add_rule(ChcRule {
            label: Some("step".to_string()),
            vars: v_step,
            body_preds: vec![ChcPredApp {
                predicate: "Inv".to_string(),
                args: vec![i.clone()],
            }],
            constraint: Formula::and(vec![
                Formula::BvULt(Box::new(i.clone()), Box::new(Term::bv_lit(10, 32))),
                Formula::eq(
                    i_next.clone(),
                    Term::BVAdd(Box::new(i.clone()), Box::new(Term::bv_lit(1, 32))),
                ),
            ]),
            head: ChcHead::Predicate(ChcPredApp {
                predicate: "Inv".to_string(),
                args: vec![i_next],
            }),
        });

        // Query: Inv(i) /\ i >u 10 => false
        let mut v_q = BTreeMap::new();
        v_q.insert("i".to_string(), Sort::bitvec(32));
        sys.add_rule(ChcRule {
            label: Some("safety_query".to_string()),
            vars: v_q,
            body_preds: vec![ChcPredApp {
                predicate: "Inv".to_string(),
                args: vec![i.clone()],
            }],
            constraint: Formula::BvUGt(Box::new(i), Box::new(Term::bv_lit(10, 32))),
            head: ChcHead::Query,
        });

        let script = match emit_chc_query(&sys, ChcDialect::Z3Spacer, false) {
            Ok(s) => s,
            Err(e) => panic!("CHC emission failed: {e}"),
        };
        assert!(validate_smtlib(&script).is_ok());
        assert!(script.contains("(set-logic HORN)"));
        assert!(script.contains("(declare-fun Inv ((_ BitVec 32)) Bool)"));
    }
}
