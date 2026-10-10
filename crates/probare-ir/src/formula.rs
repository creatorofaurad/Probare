//! Formulas in the logic IR.

use crate::sort::Sort;
use crate::term::Term;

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
            Formula::True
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
            Formula::False
        } else if flattened.len() == 1 {
            flattened.pop().unwrap_or(Formula::False)
        } else {
            Formula::Or(flattened)
        }
    }

    /// Constructs an implication `P => Q`.
    pub fn implies(antecedent: Formula, consequent: Formula) -> Self {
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
            Formula::Not(p) => *p,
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
}

impl std::ops::Not for Formula {
    type Output = Self;

    fn not(self) -> Self::Output {
        Formula::negate(self)
    }
}
