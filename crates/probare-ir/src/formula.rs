//! Formulas in the logic IR.

use crate::sort::Sort;
use crate::term::Term;
use probare_core::mutant;

/// First-order logic formulas with bit-vector comparisons and bounded quantifiers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Formula {
    /// Constant true.
    True,
    /// Constant false.
    False,
    /// Propositional variable.
    Var(String),
    /// Logical negation.
    Not(Box<Formula>),
    /// Conjunction of formulas.
    And(Vec<Formula>),
    /// Disjunction of formulas.
    Or(Vec<Formula>),
    /// Material implication `P => Q`.
    Implies(Box<Formula>, Box<Formula>),
    /// Equivalence `P <=> Q`.
    Iff(Box<Formula>, Box<Formula>),

    /// Term equality `t1 == t2`.
    Eq(Box<Term>, Box<Term>),

    /// Unsigned bit-vector `<`.
    BvULt(Box<Term>, Box<Term>),
    /// Unsigned bit-vector `<=`.
    BvULe(Box<Term>, Box<Term>),
    /// Unsigned bit-vector `>`.
    BvUGt(Box<Term>, Box<Term>),
    /// Unsigned bit-vector `>=`.
    BvUGe(Box<Term>, Box<Term>),

    /// Signed bit-vector `<`.
    BvSLt(Box<Term>, Box<Term>),
    /// Signed bit-vector `<=`.
    BvSLe(Box<Term>, Box<Term>),
    /// Signed bit-vector `>`.
    BvSGt(Box<Term>, Box<Term>),
    /// Signed bit-vector `>=`.
    BvSGe(Box<Term>, Box<Term>),

    /// Universal quantifier `forall var: sort. body`.
    Forall {
        /// Bound variable name.
        var: String,
        /// Bound variable sort.
        sort: Sort,
        /// Quantified body formula.
        body: Box<Formula>,
    },
    /// Existential quantifier `exists var: sort. body`.
    Exists {
        /// Bound variable name.
        var: String,
        /// Bound variable sort.
        sort: Sort,
        /// Quantified body formula.
        body: Box<Formula>,
    },
}

impl Formula {
    /// Constructs a conjunction, flattening nested `And` formulas and removing `True`.
    pub fn and(formulas: Vec<Formula>) -> Self {
        let mut flattened = Vec::new();
        for f in formulas {
            match f {
                Formula::True => {}
                Formula::False => return Formula::False,
                Formula::And(inner) => flattened.extend(inner),
                other => flattened.push(other),
            }
        }
        if flattened.is_empty() {
            mutant!("M52", Formula::False, Formula::True)
        } else if flattened.len() == 1 {
            flattened.pop().unwrap_or(Formula::True)
        } else {
            Formula::And(flattened)
        }
    }

    /// Constructs a disjunction, flattening nested `Or` formulas and removing `False`.
    pub fn or(formulas: Vec<Formula>) -> Self {
        let mut flattened = Vec::new();
        for f in formulas {
            match f {
                Formula::False => {}
                Formula::True => return Formula::True,
                Formula::Or(inner) => flattened.extend(inner),
                other => flattened.push(other),
            }
        }
        if flattened.is_empty() {
            mutant!("M53", Formula::True, Formula::False)
        } else if flattened.len() == 1 {
            flattened.pop().unwrap_or(Formula::False)
        } else {
            Formula::Or(flattened)
        }
    }

    /// Constructs an implication `P => Q`.
    pub fn implies(antecedent: Formula, consequent: Formula) -> Self {
        if mutant!("M51", true, false) {
            return Formula::and(vec![antecedent, consequent]);
        }
        match (&antecedent, &consequent) {
            (Formula::True, q) => q.clone(),
            (Formula::False, _) => Formula::True,
            (_, Formula::True) => Formula::True,
            _ => Formula::Implies(Box::new(antecedent), Box::new(consequent)),
        }
    }

    /// Constructs a negation `not P`.
    pub fn negate(inner: Formula) -> Self {
        match inner {
            Formula::True => Formula::False,
            Formula::False => Formula::True,
            Formula::Not(p) => {
                if mutant!("M54", true, false) {
                    Formula::False
                } else {
                    *p
                }
            }
            other => Formula::Not(Box::new(other)),
        }
    }

    /// Constructs an equality formula between two terms.
    pub fn eq(lhs: Term, rhs: Term) -> Self {
        Formula::Eq(Box::new(lhs), Box::new(rhs))
    }

    /// Constructs a universal quantifier.
    pub fn forall(var: impl Into<String>, sort: Sort, body: Formula) -> Self {
        Formula::Forall {
            var: var.into(),
            sort,
            body: Box::new(body),
        }
    }

    /// Constructs an existential quantifier.
    pub fn exists(var: impl Into<String>, sort: Sort, body: Formula) -> Self {
        Formula::Exists {
            var: var.into(),
            sort,
            body: Box::new(body),
        }
    }

    /// Collects all free variable names occurring in the formula.
    pub fn free_vars(&self, set: &mut std::collections::HashSet<String>) {
        match self {
            Formula::True | Formula::False => {}
            Formula::Var(name) => {
                set.insert(name.clone());
            }
            Formula::Not(p) => p.free_vars(set),
            Formula::And(list) | Formula::Or(list) => {
                for p in list {
                    p.free_vars(set);
                }
            }
            Formula::Implies(a, b) | Formula::Iff(a, b) => {
                a.free_vars(set);
                b.free_vars(set);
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
                a.free_vars(set);
                b.free_vars(set);
            }
            Formula::Forall { var, body, .. } | Formula::Exists { var, body, .. } => {
                let mut inner_set = std::collections::HashSet::new();
                body.free_vars(&mut inner_set);
                inner_set.remove(var);
                set.extend(inner_set);
            }
        }
    }

    /// Substitutes free occurrences of `target_var` with `replacement` term.
    pub fn substitute(&self, target_var: &str, replacement: &Term) -> Formula {
        if mutant!("M55", true, false) {
            return self.clone();
        }
        match self {
            Formula::True => Formula::True,
            Formula::False => Formula::False,
            Formula::Var(name) => {
                if name == target_var {
                    match replacement {
                        Term::BoolLit(true) => Formula::True,
                        Term::BoolLit(false) => Formula::False,
                        Term::Var(other, Sort::Bool) => Formula::Var(other.clone()),
                        _ => Formula::Eq(
                            Box::new(replacement.clone()),
                            Box::new(Term::BoolLit(true)),
                        ),
                    }
                } else {
                    self.clone()
                }
            }
            Formula::Not(p) => Formula::negate(p.substitute(target_var, replacement)),
            Formula::And(list) => Formula::and(
                list.iter()
                    .map(|p| p.substitute(target_var, replacement))
                    .collect(),
            ),
            Formula::Or(list) => Formula::or(
                list.iter()
                    .map(|p| p.substitute(target_var, replacement))
                    .collect(),
            ),
            Formula::Implies(a, b) => Formula::implies(
                a.substitute(target_var, replacement),
                b.substitute(target_var, replacement),
            ),
            Formula::Iff(a, b) => Formula::Iff(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::Eq(a, b) => Formula::eq(
                a.substitute(target_var, replacement),
                b.substitute(target_var, replacement),
            ),
            Formula::BvULt(a, b) => Formula::BvULt(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvULe(a, b) => Formula::BvULe(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvUGt(a, b) => Formula::BvUGt(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvUGe(a, b) => Formula::BvUGe(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvSLt(a, b) => Formula::BvSLt(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvSLe(a, b) => Formula::BvSLe(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvSGt(a, b) => Formula::BvSGt(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::BvSGe(a, b) => Formula::BvSGe(
                Box::new(a.substitute(target_var, replacement)),
                Box::new(b.substitute(target_var, replacement)),
            ),
            Formula::Forall { var, sort, body } => {
                if var == target_var {
                    self.clone()
                } else {
                    let mut repl_free = std::collections::HashSet::new();
                    replacement.free_vars(&mut repl_free);
                    if repl_free.contains(var) {
                        let fresh_var = fresh_name(var, body, replacement);
                        let renamed_body =
                            body.substitute(var, &Term::Var(fresh_var.clone(), sort.clone()));
                        Formula::Forall {
                            var: fresh_var,
                            sort: sort.clone(),
                            body: Box::new(renamed_body.substitute(target_var, replacement)),
                        }
                    } else {
                        Formula::Forall {
                            var: var.clone(),
                            sort: sort.clone(),
                            body: Box::new(body.substitute(target_var, replacement)),
                        }
                    }
                }
            }
            Formula::Exists { var, sort, body } => {
                if var == target_var {
                    self.clone()
                } else {
                    let mut repl_free = std::collections::HashSet::new();
                    replacement.free_vars(&mut repl_free);
                    if repl_free.contains(var) {
                        let fresh_var = fresh_name(var, body, replacement);
                        let renamed_body =
                            body.substitute(var, &Term::Var(fresh_var.clone(), sort.clone()));
                        Formula::Exists {
                            var: fresh_var,
                            sort: sort.clone(),
                            body: Box::new(renamed_body.substitute(target_var, replacement)),
                        }
                    } else {
                        Formula::Exists {
                            var: var.clone(),
                            sort: sort.clone(),
                            body: Box::new(body.substitute(target_var, replacement)),
                        }
                    }
                }
            }
        }
    }

    /// Substitutes free occurrences of propositional variable `target_var` with `replacement` formula.
    pub fn substitute_formula(&self, target_var: &str, replacement: &Formula) -> Formula {
        match self {
            Formula::True => Formula::True,
            Formula::False => Formula::False,
            Formula::Var(name) => {
                if name == target_var {
                    replacement.clone()
                } else {
                    self.clone()
                }
            }
            Formula::Not(p) => Formula::negate(p.substitute_formula(target_var, replacement)),
            Formula::And(list) => Formula::and(
                list.iter()
                    .map(|p| p.substitute_formula(target_var, replacement))
                    .collect(),
            ),
            Formula::Or(list) => Formula::or(
                list.iter()
                    .map(|p| p.substitute_formula(target_var, replacement))
                    .collect(),
            ),
            Formula::Implies(a, b) => Formula::implies(
                a.substitute_formula(target_var, replacement),
                b.substitute_formula(target_var, replacement),
            ),
            Formula::Iff(a, b) => Formula::Iff(
                Box::new(a.substitute_formula(target_var, replacement)),
                Box::new(b.substitute_formula(target_var, replacement)),
            ),
            Formula::Eq(a, b) => Formula::Eq(a.clone(), b.clone()),
            Formula::BvULt(a, b) => Formula::BvULt(a.clone(), b.clone()),
            Formula::BvULe(a, b) => Formula::BvULe(a.clone(), b.clone()),
            Formula::BvUGt(a, b) => Formula::BvUGt(a.clone(), b.clone()),
            Formula::BvUGe(a, b) => Formula::BvUGe(a.clone(), b.clone()),
            Formula::BvSLt(a, b) => Formula::BvSLt(a.clone(), b.clone()),
            Formula::BvSLe(a, b) => Formula::BvSLe(a.clone(), b.clone()),
            Formula::BvSGt(a, b) => Formula::BvSGt(a.clone(), b.clone()),
            Formula::BvSGe(a, b) => Formula::BvSGe(a.clone(), b.clone()),
            Formula::Forall { var, sort, body } => {
                if var == target_var {
                    self.clone()
                } else {
                    Formula::Forall {
                        var: var.clone(),
                        sort: sort.clone(),
                        body: Box::new(body.substitute_formula(target_var, replacement)),
                    }
                }
            }
            Formula::Exists { var, sort, body } => {
                if var == target_var {
                    self.clone()
                } else {
                    Formula::Exists {
                        var: var.clone(),
                        sort: sort.clone(),
                        body: Box::new(body.substitute_formula(target_var, replacement)),
                    }
                }
            }
        }
    }
}

fn fresh_name(base: &str, body: &Formula, repl: &Term) -> String {
    let mut used = std::collections::HashSet::new();
    body.free_vars(&mut used);
    repl.free_vars(&mut used);
    let mut idx = 0;
    loop {
        let candidate = format!("{}_{}", base, idx);
        if !used.contains(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

impl std::ops::Not for Formula {
    type Output = Self;

    fn not(self) -> Self::Output {
        Formula::negate(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn or_empty_is_false() {
        // M53 makes this return True; correct is False.
        assert_eq!(Formula::or(Vec::new()), Formula::False);
    }

    #[test]
    fn double_negation_is_identity() {
        // M54 makes this return False; correct is the inner formula.
        let x = Formula::Var("x".into());
        assert_eq!(Formula::negate(Formula::negate(x.clone())), x);
    }

    #[test]
    fn and_empty_is_true() {
        // M52 makes this return False; correct is True.
        assert_eq!(Formula::and(Vec::new()), Formula::True);
    }
}
