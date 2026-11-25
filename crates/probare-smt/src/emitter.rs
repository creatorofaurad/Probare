//! SMT-LIB 2 string emitter for logic IR terms, formulas, and queries.

use std::collections::BTreeMap;

use probare_core::mutant;
use probare_ir::{Formula, Sort, Term};

/// Determines if a symbol name conforms to the SMT-LIB 2.6 simple symbol syntax.
pub fn is_simple_symbol(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let first = name.chars().next().unwrap_or(' ');
    if first.is_ascii_digit() {
        return false;
    }
    name.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '~' | '!'
                    | '@'
                    | '$'
                    | '%'
                    | '^'
                    | '&'
                    | '*'
                    | '_'
                    | '-'
                    | '+'
                    | '='
                    | '<'
                    | '>'
                    | '.'
                    | '?'
                    | '/'
            )
    })
}

/// Formats an identifier as a safe SMT-LIB symbol, enclosing in `|...|` if necessary.
pub fn format_symbol(name: &str) -> String {
    if is_simple_symbol(name) {
        name.to_string()
    } else {
        format!("|{}|", name)
    }
}

/// Emits an SMT-LIB 2 sort.
pub fn emit_sort(sort: &Sort) -> String {
    match sort {
        Sort::Bool => "Bool".to_string(),
        Sort::BitVec(w) => format!("(_ BitVec {w})"),
        Sort::Array(idx, elem) => format!("(Array {} {})", emit_sort(idx), emit_sort(elem)),
    }
}

/// Emits an SMT-LIB 2 term.
pub fn emit_term(term: &Term) -> String {
    match term {
        Term::Var(name, _) => format_symbol(name),
        Term::BoolLit(true) => "true".to_string(),
        Term::BoolLit(false) => "false".to_string(),
        Term::BitVecLit(v, w) => {
            let width = mutant!("M108", w + 1, *w);
            format!("(_ bv{v} {width})")
        }
        Term::BigBitVecLit(bv, w) => bv.to_smt_hex(*w),

        Term::BVAdd(a, b) => {
            if mutant!("M49", true, false) {
                format!("(bvsub {} {})", emit_term(a), emit_term(b))
            } else {
                format!("(bvadd {} {})", emit_term(a), emit_term(b))
            }
        }
        Term::BVSub(a, b) => format!("(bvsub {} {})", emit_term(a), emit_term(b)),
        Term::BVMul(a, b) => format!("(bvmul {} {})", emit_term(a), emit_term(b)),
        Term::BVUDiv(a, b) => format!("(bvudiv {} {})", emit_term(a), emit_term(b)),
        Term::BVSDiv(a, b) => {
            if mutant!("M92", true, false) {
                format!("(bvudiv {} {})", emit_term(a), emit_term(b))
            } else {
                format!("(bvsdiv {} {})", emit_term(a), emit_term(b))
            }
        }
        Term::BVURem(a, b) => format!("(bvurem {} {})", emit_term(a), emit_term(b)),
        Term::BVSRem(a, b) => format!("(bvsrem {} {})", emit_term(a), emit_term(b)),
        Term::BVNeg(a) => format!("(bvneg {})", emit_term(a)),

        Term::BVAnd(a, b) => format!("(bvand {} {})", emit_term(a), emit_term(b)),
        Term::BVOr(a, b) => format!("(bvor {} {})", emit_term(a), emit_term(b)),
        Term::BVXor(a, b) => format!("(bvxor {} {})", emit_term(a), emit_term(b)),
        Term::BVNot(a) => format!("(bvnot {})", emit_term(a)),
        Term::BVShl(a, b) => format!("(bvshl {} {})", emit_term(a), emit_term(b)),
        Term::BVLshr(a, b) => {
            if mutant!("M93", true, false) {
                format!("(bvashr {} {})", emit_term(a), emit_term(b))
            } else {
                format!("(bvlshr {} {})", emit_term(a), emit_term(b))
            }
        }
        Term::BVAshr(a, b) => {
            if mutant!("M93", true, false) {
                format!("(bvlshr {} {})", emit_term(a), emit_term(b))
            } else {
                format!("(bvashr {} {})", emit_term(a), emit_term(b))
            }
        }

        Term::ZeroExtend(k, a) => format!("((_ zero_extend {k}) {})", emit_term(a)),
        Term::SignExtend(k, a) => format!("((_ sign_extend {k}) {})", emit_term(a)),
        Term::Extract(hi, lo, a) => format!("((_ extract {hi} {lo}) {})", emit_term(a)),

        Term::Select(arr, idx) => format!("(select {} {})", emit_term(arr), emit_term(idx)),
        Term::Store(arr, idx, val) => format!(
            "(store {} {} {})",
            emit_term(arr),
            emit_term(idx),
            emit_term(val)
        ),
        Term::BVConcat(a, b) => format!("(concat {} {})", emit_term(a), emit_term(b)),
        Term::Ite(c, a, b) => format!(
            "(ite {} {} {})",
            emit_formula(c),
            emit_term(a),
            emit_term(b)
        ),
        Term::Fma(a, b, c) => crate::fp_emitter::emit_fp_fma_round_nearest(a, b, c),
    }
}

/// Emits an SMT-LIB 2 formula.
pub fn emit_formula(formula: &Formula) -> String {
    match formula {
        Formula::True => {
            if mutant!("M47", true, false) {
                "false".to_string()
            } else {
                "true".to_string()
            }
        }
        Formula::False => {
            if mutant!("M47", true, false) {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Formula::Var(name) => format_symbol(name),
        Formula::Not(p) => format!("(not {})", emit_formula(p)),
        Formula::And(list) => {
            if list.is_empty() {
                "true".to_string()
            } else if list.len() == 1 {
                emit_formula(&list[0])
            } else {
                let parts: Vec<String> = list.iter().map(emit_formula).collect();
                format!("(and {})", parts.join(" "))
            }
        }
        Formula::Or(list) => {
            if list.is_empty() {
                "false".to_string()
            } else if list.len() == 1 {
                emit_formula(&list[0])
            } else {
                let parts: Vec<String> = list.iter().map(emit_formula).collect();
                format!("(or {})", parts.join(" "))
            }
        }
        Formula::Implies(a, b) => format!("(=> {} {})", emit_formula(a), emit_formula(b)),
        Formula::Iff(a, b) => format!("(= {} {})", emit_formula(a), emit_formula(b)),
        Formula::Eq(a, b) => format!("(= {} {})", emit_term(a), emit_term(b)),

        Formula::BvULt(a, b) => {
            if mutant!("M50", true, false) {
                format!("(bvule {} {})", emit_term(a), emit_term(b))
            } else if mutant!("M107", true, false) {
                format!("(bvslt {} {})", emit_term(a), emit_term(b))
            } else {
                format!("(bvult {} {})", emit_term(a), emit_term(b))
            }
        }
        Formula::BvULe(a, b) => format!("(bvule {} {})", emit_term(a), emit_term(b)),
        Formula::BvUGt(a, b) => format!("(bvugt {} {})", emit_term(a), emit_term(b)),
        Formula::BvUGe(a, b) => format!("(bvuge {} {})", emit_term(a), emit_term(b)),

        Formula::BvSLt(a, b) => format!("(bvslt {} {})", emit_term(a), emit_term(b)),
        Formula::BvSLe(a, b) => format!("(bvsle {} {})", emit_term(a), emit_term(b)),
        Formula::BvSGt(a, b) => format!("(bvsgt {} {})", emit_term(a), emit_term(b)),
        Formula::BvSGe(a, b) => format!("(bvsge {} {})", emit_term(a), emit_term(b)),

        Formula::Forall { var, sort, body } => {
            format!(
                "(forall (({} {})) {})",
                format_symbol(var),
                emit_sort(sort),
                emit_formula(body)
            )
        }
        Formula::Exists { var, sort, body } => {
            format!(
                "(exists (({} {})) {})",
                format_symbol(var),
                emit_sort(sort),
                emit_formula(body)
            )
        }
    }
}

/// Recursively collects free variable names and sorts from a Term.
fn collect_term_vars(term: &Term, vars: &mut BTreeMap<String, Sort>) {
    match term {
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

/// Recursively collects free variable names and sorts from a Formula.
pub(crate) fn collect_formula_vars(formula: &Formula, vars: &mut BTreeMap<String, Sort>) {
    match formula {
        Formula::True | Formula::False => {}
        Formula::Var(name) => {
            vars.insert(name.clone(), Sort::Bool);
        }
        Formula::Not(p) => collect_formula_vars(p, vars),
        Formula::And(list) | Formula::Or(list) => {
            for p in list {
                collect_formula_vars(p, vars);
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
            let mut inner_vars = BTreeMap::new();
            collect_formula_vars(body, &mut inner_vars);
            inner_vars.remove(var);
            vars.extend(inner_vars);
        }
    }
}

/// Checks whether a term contains arrays.
fn term_has_arrays(term: &Term) -> bool {
    match term {
        Term::Var(_, Sort::Array(_, _)) | Term::Select(_, _) | Term::Store(_, _, _) => true,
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
        | Term::BVConcat(a, b) => term_has_arrays(a) || term_has_arrays(b),
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => term_has_arrays(a),
        Term::Ite(c, a, b) => formula_has_arrays(c) || term_has_arrays(a) || term_has_arrays(b),
        _ => false,
    }
}

/// Checks whether a formula contains arrays.
fn formula_has_arrays(formula: &Formula) -> bool {
    match formula {
        Formula::Not(p) => formula_has_arrays(p),
        Formula::And(list) | Formula::Or(list) => list.iter().any(formula_has_arrays),
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            formula_has_arrays(a) || formula_has_arrays(b)
        }
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => term_has_arrays(a) || term_has_arrays(b),
        Formula::Forall { body, sort, .. } | Formula::Exists { body, sort, .. } => {
            matches!(sort, Sort::Array(_, _)) || formula_has_arrays(body)
        }
        _ => false,
    }
}

/// Checks whether a formula contains quantifiers.
fn formula_has_quantifiers(formula: &Formula) -> bool {
    match formula {
        Formula::Forall { .. } | Formula::Exists { .. } => true,
        Formula::Not(p) => formula_has_quantifiers(p),
        Formula::And(list) | Formula::Or(list) => list.iter().any(formula_has_quantifiers),
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            formula_has_quantifiers(a) || formula_has_quantifiers(b)
        }
        Formula::Eq(a, b) => term_has_quantifiers(a) || term_has_quantifiers(b),
        _ => false,
    }
}

fn term_has_quantifiers(term: &Term) -> bool {
    match term {
        Term::Ite(c, a, b) => {
            formula_has_quantifiers(c) || term_has_quantifiers(a) || term_has_quantifiers(b)
        }
        _ => false,
    }
}

fn term_has_fp(term: &Term) -> bool {
    match term {
        Term::Fma(_, _, _) => true,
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
        | Term::BVConcat(a, b) => term_has_fp(a) || term_has_fp(b),
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => term_has_fp(a),
        Term::Store(a, b, c) => term_has_fp(a) || term_has_fp(b) || term_has_fp(c),
        Term::Ite(c, a, b) => formula_has_fp(c) || term_has_fp(a) || term_has_fp(b),
        _ => false,
    }
}

fn formula_has_fp(formula: &Formula) -> bool {
    match formula {
        Formula::Not(p) => formula_has_fp(p),
        Formula::And(list) | Formula::Or(list) => list.iter().any(formula_has_fp),
        Formula::Implies(a, b) | Formula::Iff(a, b) => formula_has_fp(a) || formula_has_fp(b),
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => term_has_fp(a) || term_has_fp(b),
        Formula::Forall { body, .. } | Formula::Exists { body, .. } => formula_has_fp(body),
        _ => false,
    }
}

/// Detects the minimal appropriate SMT-LIB logic name for given formulas.
pub fn detect_logic(hypotheses: &[Formula], goal: &Formula) -> &'static str {
    let has_arrays = hypotheses.iter().any(formula_has_arrays) || formula_has_arrays(goal);
    let has_quantifiers =
        hypotheses.iter().any(formula_has_quantifiers) || formula_has_quantifiers(goal);
    let has_fp = hypotheses.iter().any(formula_has_fp) || formula_has_fp(goal);

    if has_fp {
        if has_arrays {
            "QF_AUFFPBV"
        } else {
            "QF_UFFPBV"
        }
    } else {
        match (has_quantifiers, has_arrays) {
            (true, true) => "ABV",
            (true, false) => "BV",
            (false, true) => "QF_ABV",
            (false, false) => "QF_BV",
        }
    }
}

/// Emits an SMT-LIB 2 `(get-value (...))` command for all free variables if any exist.
pub fn emit_get_value(hypotheses: &[Formula], goal: &Formula) -> Option<String> {
    let mut vars = BTreeMap::new();
    for h in hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(goal, &mut vars);

    if vars.is_empty() {
        None
    } else {
        let var_names: Vec<String> = vars.keys().map(|k| format_symbol(k)).collect();
        Some(format!("(get-value ({}))\n", var_names.join(" ")))
    }
}

/// Emits a full SMT-LIB 2 query in refutation form for hypotheses and goal (Phase 1: check-sat only).
pub fn emit_query(hypotheses: &[Formula], goal: &Formula) -> String {
    let mut out = String::new();

    let logic = detect_logic(hypotheses, goal);
    out.push_str(&format!("(set-logic {logic})\n"));
    out.push_str("(set-option :produce-models true)\n");
    if logic == "QF_UFFPBV" || logic == "QF_AUFFPBV" {
        out.push_str("(declare-fun __fp32_bits ((_ FloatingPoint 8 24)) (_ BitVec 32))\n");
    }

    // Collect and declare all free variables deterministically
    let mut vars = BTreeMap::new();
    for h in hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(goal, &mut vars);

    for (name, sort) in &vars {
        out.push_str(&format!(
            "(declare-const {} {})\n",
            format_symbol(name),
            emit_sort(sort)
        ));
    }

    // Assert hypotheses
    for h in hypotheses {
        out.push_str(&format!("(assert {})\n", emit_formula(h)));
    }

    // Refutation form: assert negated goal
    if mutant!("M48", true, false) {
        out.push_str(&format!("(assert {})\n", emit_formula(goal)));
    } else {
        out.push_str(&format!("(assert (not {}))\n", emit_formula(goal)));
    }

    // Check-sat only (Phase 1)
    if mutant!("M46", true, false) {
        out.push_str("(check-sat-assuming (false))\n");
    } else {
        out.push_str("(check-sat)\n");
    }

    out
}
