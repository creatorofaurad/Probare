//! Craig interpolation SMT-LIB 2 query emitter for MathSAT5 and OpenSMT.
//!
//! Supports both:
//! - **MathSAT5** (`:interpolation-group <g>` + `(get-interpolant (<g0> ...))`)
//! - **OpenSMT** (`:named <p>` + `(get-interpolants <p0> <p1> ...)`)
//!
//! Provides emitters for both `probare-ir` bit-vector/boolean formulas and a
//! dedicated Linear Integer Arithmetic ([`LiaFormula`]) representation used by
//! interpolation-based CEGAR and PDR engines.

use std::collections::BTreeMap;
use std::fmt;

use probare_ir::Formula;

use crate::emitter::{collect_formula_vars, emit_formula, emit_sort, format_symbol};

/// Interpolating SMT solver dialect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InterpolatorDialect {
    /// MathSAT5 5.6.8 (`:interpolation-group` + `(get-interpolant (...))`).
    MathSat5,
    /// OpenSMT (`:named` + `(get-interpolants ...)`).
    OpenSmt,
}

/// SMT-LIB 2 logic for an interpolation query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InterpolationLogic {
    /// Quantifier-free uninterpreted functions & booleans.
    QfUf,
    /// Quantifier-free linear integer arithmetic.
    QfLia,
    /// Quantifier-free linear real arithmetic.
    QfLra,
    /// Quantifier-free uninterpreted functions + linear integer arithmetic.
    QfUflia,
    /// Quantifier-free bit-vectors (supported by MathSAT5).
    QfBv,
    /// Quantifier-free arrays + bit-vectors (supported by MathSAT5).
    QfAbv,
}

impl InterpolationLogic {
    /// Returns the canonical SMT-LIB 2 logic token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QfUf => "QF_UF",
            Self::QfLia => "QF_LIA",
            Self::QfLra => "QF_LRA",
            Self::QfUflia => "QF_UFLIA",
            Self::QfBv => "QF_BV",
            Self::QfAbv => "QF_ABV",
        }
    }
}

/// One named partition in a binary or sequential Craig interpolation query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterpolationPartition {
    /// Partition identifier (e.g. `"A"`, `"B"`, `"step_0"`).
    pub name: String,
    /// Formula asserted inside this partition.
    pub formula: Formula,
}

/// Errors encountered when constructing an interpolation SMT-LIB 2 query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterpolationEmitError {
    /// Interpolation requires at least 2 partitions (`A` and `B`).
    TooFewPartitions(usize),
    /// Duplicate partition name detected.
    DuplicatePartitionName(String),
    /// Requested logic is not supported by the chosen interpolator dialect.
    UnsupportedLogic {
        /// Dialect that rejected the logic.
        dialect: InterpolatorDialect,
        /// Rejected logic.
        logic: InterpolationLogic,
    },
}

impl fmt::Display for InterpolationEmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewPartitions(n) => {
                write!(
                    f,
                    "Craig interpolation requires at least 2 partitions, got {n}"
                )
            }
            Self::DuplicatePartitionName(name) => {
                write!(f, "duplicate interpolation partition name: `{name}`")
            }
            Self::UnsupportedLogic { dialect, logic } => {
                write!(
                    f,
                    "interpolator {dialect:?} does not support logic {}",
                    logic.as_str()
                )
            }
        }
    }
}

impl std::error::Error for InterpolationEmitError {}

/// Emits a Craig interpolation SMT-LIB 2 script for `probare-ir` [`Formula`] partitions.
///
/// For `N >= 2` partitions `[P_0, P_1, ..., P_{N-1}]`:
/// - `MathSat5`: annotates each partition with `:interpolation-group` and emits `N - 1`
///   sequential `(get-interpolant (P_0 ... P_k))` queries (`k = 0..N-1`).
/// - `OpenSmt`: annotates each partition with `:named` and emits
///   `(get-interpolants P_0 P_1 ... P_{N-1})`.
pub fn emit_interpolation_query(
    dialect: InterpolatorDialect,
    logic: InterpolationLogic,
    partitions: &[InterpolationPartition],
) -> Result<String, InterpolationEmitError> {
    if partitions.len() < 2 {
        return Err(InterpolationEmitError::TooFewPartitions(partitions.len()));
    }
    if dialect == InterpolatorDialect::OpenSmt
        && matches!(logic, InterpolationLogic::QfBv | InterpolationLogic::QfAbv)
    {
        return Err(InterpolationEmitError::UnsupportedLogic { dialect, logic });
    }

    let mut seen = BTreeMap::new();
    let mut vars = BTreeMap::new();
    for p in partitions {
        if seen.insert(p.name.clone(), ()).is_some() {
            return Err(InterpolationEmitError::DuplicatePartitionName(
                p.name.clone(),
            ));
        }
        collect_formula_vars(&p.formula, &mut vars);
    }

    let mut out = String::new();
    out.push_str("(set-option :produce-interpolants true)\n");
    out.push_str(&format!("(set-logic {})\n", logic.as_str()));

    for (name, sort) in &vars {
        out.push_str(&format!(
            "(declare-const {} {})\n",
            format_symbol(name),
            emit_sort(sort)
        ));
    }

    match dialect {
        InterpolatorDialect::MathSat5 => {
            for p in partitions {
                out.push_str(&format!(
                    "(assert (! {} :interpolation-group {}))\n",
                    emit_formula(&p.formula),
                    format_symbol(&p.name)
                ));
            }
            out.push_str("(check-sat)\n");
            for split in 1..partitions.len() {
                let prefix: Vec<String> = partitions[..split]
                    .iter()
                    .map(|p| format_symbol(&p.name))
                    .collect();
                out.push_str(&format!("(get-interpolant ({}))\n", prefix.join(" ")));
            }
        }
        InterpolatorDialect::OpenSmt => {
            for p in partitions {
                out.push_str(&format!(
                    "(assert (! {} :named {}))\n",
                    emit_formula(&p.formula),
                    format_symbol(&p.name)
                ));
            }
            out.push_str("(check-sat)\n");
            let names: Vec<String> = partitions.iter().map(|p| format_symbol(&p.name)).collect();
            out.push_str(&format!("(get-interpolants {})\n", names.join(" ")));
        }
    }

    Ok(out)
}

/// Convenience wrapper for binary Craig interpolation `(A, B)` where `A /\ B` is UNSAT.
pub fn emit_binary_interpolation_query(
    dialect: InterpolatorDialect,
    logic: InterpolationLogic,
    prefix_a: Formula,
    suffix_b: Formula,
) -> Result<String, InterpolationEmitError> {
    emit_interpolation_query(
        dialect,
        logic,
        &[
            InterpolationPartition {
                name: "part_A".to_string(),
                formula: prefix_a,
            },
            InterpolationPartition {
                name: "part_B".to_string(),
                formula: suffix_b,
            },
        ],
    )
}

// ---------------------------------------------------------------------------
// Linear Integer Arithmetic (QF_LIA) Craig Interpolation AST
// ---------------------------------------------------------------------------

/// Linear integer arithmetic term for CEGAR / PDR Craig interpolation queries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiaExpr {
    /// Integer variable symbol.
    Var(String),
    /// Concrete signed 64-bit integer constant.
    IntLit(i64),
    /// Addition `a + b`.
    Add(Box<LiaExpr>, Box<LiaExpr>),
    /// Subtraction `a - b`.
    Sub(Box<LiaExpr>, Box<LiaExpr>),
    /// Linear scaling by constant `k * expr`.
    MulConst(i64, Box<LiaExpr>),
    /// Unary negation `-expr`.
    Neg(Box<LiaExpr>),
}

impl LiaExpr {
    fn emit(&self) -> String {
        match self {
            Self::Var(name) => format_symbol(name),
            Self::IntLit(v) => {
                if *v < 0 {
                    format!("(- {})", i128::from(*v).abs())
                } else {
                    v.to_string()
                }
            }
            Self::Add(a, b) => format!("(+ {} {})", a.emit(), b.emit()),
            Self::Sub(a, b) => format!("(- {} {})", a.emit(), b.emit()),
            Self::MulConst(k, e) => {
                let ks = Self::IntLit(*k).emit();
                format!("(* {ks} {})", e.emit())
            }
            Self::Neg(e) => format!("(- {})", e.emit()),
        }
    }

    fn collect_vars(&self, vars: &mut BTreeMap<String, ()>) {
        match self {
            Self::Var(name) => {
                vars.insert(name.clone(), ());
            }
            Self::IntLit(_) => {}
            Self::Add(a, b) | Self::Sub(a, b) => {
                a.collect_vars(vars);
                b.collect_vars(vars);
            }
            Self::MulConst(_, e) | Self::Neg(e) => e.collect_vars(vars),
        }
    }
}

/// Linear integer arithmetic formula for CEGAR / PDR Craig interpolation queries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiaFormula {
    /// Boolean true.
    True,
    /// Boolean false.
    False,
    /// Logical negation.
    Not(Box<LiaFormula>),
    /// Conjunction.
    And(Vec<LiaFormula>),
    /// Disjunction.
    Or(Vec<LiaFormula>),
    /// Equality `a = b`.
    Eq(LiaExpr, LiaExpr),
    /// Strict less-than `a < b`.
    Lt(LiaExpr, LiaExpr),
    /// Less-than-or-equal `a <= b`.
    Le(LiaExpr, LiaExpr),
    /// Strict greater-than `a > b`.
    Gt(LiaExpr, LiaExpr),
    /// Greater-than-or-equal `a >= b`.
    Ge(LiaExpr, LiaExpr),
}

impl LiaFormula {
    fn emit(&self) -> String {
        match self {
            Self::True => "true".to_string(),
            Self::False => "false".to_string(),
            Self::Not(p) => format!("(not {})", p.emit()),
            Self::And(list) => {
                if list.is_empty() {
                    "true".to_string()
                } else if list.len() == 1 {
                    list[0].emit()
                } else {
                    let parts: Vec<String> = list.iter().map(Self::emit).collect();
                    format!("(and {})", parts.join(" "))
                }
            }
            Self::Or(list) => {
                if list.is_empty() {
                    "false".to_string()
                } else if list.len() == 1 {
                    list[0].emit()
                } else {
                    let parts: Vec<String> = list.iter().map(Self::emit).collect();
                    format!("(or {})", parts.join(" "))
                }
            }
            Self::Eq(a, b) => format!("(= {} {})", a.emit(), b.emit()),
            Self::Lt(a, b) => format!("(< {} {})", a.emit(), b.emit()),
            Self::Le(a, b) => format!("(<= {} {})", a.emit(), b.emit()),
            Self::Gt(a, b) => format!("(> {} {})", a.emit(), b.emit()),
            Self::Ge(a, b) => format!("(>= {} {})", a.emit(), b.emit()),
        }
    }

    fn collect_vars(&self, vars: &mut BTreeMap<String, ()>) {
        match self {
            Self::True | Self::False => {}
            Self::Not(p) => p.collect_vars(vars),
            Self::And(list) | Self::Or(list) => {
                for p in list {
                    p.collect_vars(vars);
                }
            }
            Self::Eq(a, b) | Self::Lt(a, b) | Self::Le(a, b) | Self::Gt(a, b) | Self::Ge(a, b) => {
                a.collect_vars(vars);
                b.collect_vars(vars);
            }
        }
    }
}

/// Emits a `QF_LIA` Craig interpolation query for MathSAT5 or OpenSMT.
pub fn emit_lia_interpolation_query(
    dialect: InterpolatorDialect,
    partitions: &[(&str, LiaFormula)],
) -> Result<String, InterpolationEmitError> {
    if partitions.len() < 2 {
        return Err(InterpolationEmitError::TooFewPartitions(partitions.len()));
    }
    let mut seen = BTreeMap::new();
    let mut vars = BTreeMap::new();
    for (name, f) in partitions {
        if seen.insert((*name).to_string(), ()).is_some() {
            return Err(InterpolationEmitError::DuplicatePartitionName(
                (*name).to_string(),
            ));
        }
        f.collect_vars(&mut vars);
    }

    let mut out = String::new();
    out.push_str("(set-option :produce-interpolants true)\n");
    out.push_str("(set-logic QF_LIA)\n");
    for name in vars.keys() {
        out.push_str(&format!("(declare-const {} Int)\n", format_symbol(name)));
    }

    match dialect {
        InterpolatorDialect::MathSat5 => {
            for (name, f) in partitions {
                out.push_str(&format!(
                    "(assert (! {} :interpolation-group {}))\n",
                    f.emit(),
                    format_symbol(name)
                ));
            }
            out.push_str("(check-sat)\n");
            for split in 1..partitions.len() {
                let prefix: Vec<String> = partitions[..split]
                    .iter()
                    .map(|(n, _)| format_symbol(n))
                    .collect();
                out.push_str(&format!("(get-interpolant ({}))\n", prefix.join(" ")));
            }
        }
        InterpolatorDialect::OpenSmt => {
            for (name, f) in partitions {
                out.push_str(&format!(
                    "(assert (! {} :named {}))\n",
                    f.emit(),
                    format_symbol(name)
                ));
            }
            out.push_str("(check-sat)\n");
            let names: Vec<String> = partitions.iter().map(|(n, _)| format_symbol(n)).collect();
            out.push_str(&format!("(get-interpolants {})\n", names.join(" ")));
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_smtlib;
    use probare_ir::{Sort, Term};

    #[test]
    fn test_mathsat5_bv_interpolation_query() {
        let x = Term::var("x", Sort::bitvec(32));
        let a = Formula::BvUGt(Box::new(x.clone()), Box::new(Term::bv_lit(10, 32)));
        let b = Formula::BvULt(Box::new(x), Box::new(Term::bv_lit(5, 32)));
        let script = match emit_binary_interpolation_query(
            InterpolatorDialect::MathSat5,
            InterpolationLogic::QfBv,
            a,
            b,
        ) {
            Ok(s) => s,
            Err(e) => panic!("mathsat5 emit failed: {e}"),
        };
        assert!(validate_smtlib(&script).is_ok());
        assert!(script.contains(":interpolation-group part_A"));
        assert!(script.contains("(get-interpolant (part_A))"));
    }

    #[test]
    fn test_opensmt_lia_interpolation_query() {
        let a = LiaFormula::Gt(LiaExpr::Var("x".to_string()), LiaExpr::IntLit(5));
        let b = LiaFormula::Lt(LiaExpr::Var("x".to_string()), LiaExpr::IntLit(3));
        let script =
            match emit_lia_interpolation_query(InterpolatorDialect::OpenSmt, &[("A", a), ("B", b)])
            {
                Ok(s) => s,
                Err(e) => panic!("opensmt LIA emit failed: {e}"),
            };
        assert!(validate_smtlib(&script).is_ok());
        assert!(script.contains("(set-option :produce-interpolants true)"));
        assert!(script.contains("(get-interpolants A B)"));
    }
}
