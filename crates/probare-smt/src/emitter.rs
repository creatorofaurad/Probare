//! SMT-LIB 2 string emitter for logic IR terms, formulas, and queries.

use std::collections::{BTreeMap, HashMap};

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

/// Two-pass DAG `let`-compressing SMT-LIB 2 emitter preventing exponential blowup on
/// shared `Term` and `Formula` subexpressions (e.g. interprocedurally inlined memory arrays).
struct DagEmitter<'a> {
    reserved: &'a BTreeMap<String, Sort>,
    term_counts: HashMap<&'a Term, usize>,
    formula_counts: HashMap<&'a Formula, usize>,
    term_bindings: HashMap<&'a Term, String>,
    formula_bindings: HashMap<&'a Formula, String>,
    binding_defs: Vec<(String, String)>,
    next_id: usize,
    quantifier_depth: usize,
    compress: bool,
}

impl<'a> DagEmitter<'a> {
    fn new(reserved: &'a BTreeMap<String, Sort>, compress: bool) -> Self {
        Self {
            reserved,
            term_counts: HashMap::new(),
            formula_counts: HashMap::new(),
            term_bindings: HashMap::new(),
            formula_bindings: HashMap::new(),
            binding_defs: Vec::new(),
            next_id: 0,
            quantifier_depth: 0,
            compress,
        }
    }

    fn fresh_name(&mut self, prefix: &str) -> String {
        loop {
            self.next_id += 1;
            let cand = format!("__dag_{prefix}{}", self.next_id);
            if !self.reserved.contains_key(&cand) {
                return cand;
            }
        }
    }

    fn is_leaf_term(term: &Term) -> bool {
        matches!(
            term,
            Term::Var(_, _) | Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _)
        )
    }

    fn is_leaf_formula(formula: &Formula) -> bool {
        matches!(formula, Formula::True | Formula::False | Formula::Var(_))
    }

    /// Pass 1: count DAG in-degree of every compound `Term` without re-traversing
    /// already-duplicated subtrees (prevents exponential Pass-1 walks on cloned `Box<Term>`).
    fn count_term(&mut self, term: &'a Term) {
        if self.quantifier_depth > 0 {
            return;
        }
        if !Self::is_leaf_term(term) {
            let entry = self.term_counts.entry(term).or_insert(0);
            *entry += 1;
            if *entry > 1 {
                return;
            }
        }
        match term {
            Term::Var(_, _) | Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) => {}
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
                self.count_term(a);
                self.count_term(b);
            }
            Term::BVNeg(a)
            | Term::BVNot(a)
            | Term::ZeroExtend(_, a)
            | Term::SignExtend(_, a)
            | Term::Extract(_, _, a) => {
                self.count_term(a);
            }
            Term::Store(a, b, c) | Term::Fma(a, b, c) => {
                self.count_term(a);
                self.count_term(b);
                self.count_term(c);
            }
            Term::Ite(c, a, b) => {
                self.count_formula(c);
                self.count_term(a);
                self.count_term(b);
            }
        }
    }

    fn count_formula(&mut self, formula: &'a Formula) {
        if self.quantifier_depth > 0 {
            return;
        }
        if !Self::is_leaf_formula(formula)
            && !matches!(formula, Formula::Forall { .. } | Formula::Exists { .. })
        {
            let entry = self.formula_counts.entry(formula).or_insert(0);
            *entry += 1;
            if *entry > 1 {
                return;
            }
        }
        match formula {
            Formula::True | Formula::False | Formula::Var(_) => {}
            Formula::Not(p) => self.count_formula(p),
            Formula::And(list) | Formula::Or(list) => {
                for f in list {
                    self.count_formula(f);
                }
            }
            Formula::Implies(a, b) | Formula::Iff(a, b) => {
                self.count_formula(a);
                self.count_formula(b);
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
                self.count_term(a);
                self.count_term(b);
            }
            Formula::Forall { .. } | Formula::Exists { .. } => {}
        }
    }

    fn emit_term(&mut self, term: &'a Term) -> String {
        if self.compress && self.quantifier_depth == 0 && !Self::is_leaf_term(term) {
            if let Some(existing) = self.term_bindings.get(term) {
                return existing.clone();
            }
            if self.term_counts.get(term).copied().unwrap_or(0) > 1 {
                let body = self.emit_term_raw(term);
                let name = self.fresh_name("t");
                self.term_bindings.insert(term, name.clone());
                self.binding_defs.push((name.clone(), body));
                return name;
            }
        }
        self.emit_term_raw(term)
    }

    fn emit_term_raw(&mut self, term: &'a Term) -> String {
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
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                if mutant!("M49", true, false) {
                    format!("(bvsub {sa} {sb})")
                } else {
                    format!("(bvadd {sa} {sb})")
                }
            }
            Term::BVSub(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsub {sa} {sb})")
            }
            Term::BVMul(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvmul {sa} {sb})")
            }
            Term::BVUDiv(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvudiv {sa} {sb})")
            }
            Term::BVSDiv(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                if mutant!("M92", true, false) {
                    format!("(bvudiv {sa} {sb})")
                } else {
                    format!("(bvsdiv {sa} {sb})")
                }
            }
            Term::BVURem(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvurem {sa} {sb})")
            }
            Term::BVSRem(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsrem {sa} {sb})")
            }
            Term::BVNeg(a) => {
                let sa = self.emit_term(a);
                format!("(bvneg {sa})")
            }

            Term::BVAnd(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvand {sa} {sb})")
            }
            Term::BVOr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvor {sa} {sb})")
            }
            Term::BVXor(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvxor {sa} {sb})")
            }
            Term::BVNot(a) => {
                let sa = self.emit_term(a);
                format!("(bvnot {sa})")
            }
            Term::BVShl(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvshl {sa} {sb})")
            }
            Term::BVLshr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                if mutant!("M93", true, false) {
                    format!("(bvashr {sa} {sb})")
                } else {
                    format!("(bvlshr {sa} {sb})")
                }
            }
            Term::BVAshr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                if mutant!("M93", true, false) {
                    format!("(bvlshr {sa} {sb})")
                } else {
                    format!("(bvashr {sa} {sb})")
                }
            }

            Term::ZeroExtend(k, a) => {
                let sa = self.emit_term(a);
                format!("((_ zero_extend {k}) {sa})")
            }
            Term::SignExtend(k, a) => {
                let sa = self.emit_term(a);
                format!("((_ sign_extend {k}) {sa})")
            }
            Term::Extract(hi, lo, a) => {
                let sa = self.emit_term(a);
                format!("((_ extract {hi} {lo}) {sa})")
            }

            Term::Select(arr, idx) => {
                let sa = self.emit_term(arr);
                let si = self.emit_term(idx);
                format!("(select {sa} {si})")
            }
            Term::Store(arr, idx, val) => {
                let sa = self.emit_term(arr);
                let si = self.emit_term(idx);
                let sv = self.emit_term(val);
                format!("(store {sa} {si} {sv})")
            }
            Term::BVConcat(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(concat {sa} {sb})")
            }
            Term::Ite(c, a, b) => {
                let sc = self.emit_formula(c);
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(ite {sc} {sa} {sb})")
            }
            Term::Fma(a, b, c) => crate::fp_emitter::emit_fp_fma_round_nearest(a, b, c),
        }
    }

    fn emit_formula(&mut self, formula: &'a Formula) -> String {
        if self.compress
            && self.quantifier_depth == 0
            && !Self::is_leaf_formula(formula)
            && !matches!(formula, Formula::Forall { .. } | Formula::Exists { .. })
        {
            if let Some(existing) = self.formula_bindings.get(formula) {
                return existing.clone();
            }
            if self.formula_counts.get(formula).copied().unwrap_or(0) > 1 {
                let body = self.emit_formula_raw(formula);
                let name = self.fresh_name("f");
                self.formula_bindings.insert(formula, name.clone());
                self.binding_defs.push((name.clone(), body));
                return name;
            }
        }
        self.emit_formula_raw(formula)
    }

    fn emit_formula_raw(&mut self, formula: &'a Formula) -> String {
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
            Formula::Not(p) => {
                let sp = self.emit_formula(p);
                format!("(not {sp})")
            }
            Formula::And(list) => {
                if list.is_empty() {
                    "true".to_string()
                } else if list.len() == 1 {
                    self.emit_formula(&list[0])
                } else {
                    let parts: Vec<String> = list.iter().map(|f| self.emit_formula(f)).collect();
                    format!("(and {})", parts.join(" "))
                }
            }
            Formula::Or(list) => {
                if list.is_empty() {
                    "false".to_string()
                } else if list.len() == 1 {
                    self.emit_formula(&list[0])
                } else {
                    let parts: Vec<String> = list.iter().map(|f| self.emit_formula(f)).collect();
                    format!("(or {})", parts.join(" "))
                }
            }
            Formula::Implies(a, b) => {
                let sa = self.emit_formula(a);
                let sb = self.emit_formula(b);
                format!("(=> {sa} {sb})")
            }
            Formula::Iff(a, b) => {
                let sa = self.emit_formula(a);
                let sb = self.emit_formula(b);
                format!("(= {sa} {sb})")
            }
            Formula::Eq(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(= {sa} {sb})")
            }

            Formula::BvULt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                if mutant!("M50", true, false) {
                    format!("(bvule {sa} {sb})")
                } else if mutant!("M107", true, false) {
                    format!("(bvslt {sa} {sb})")
                } else {
                    format!("(bvult {sa} {sb})")
                }
            }
            Formula::BvULe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvule {sa} {sb})")
            }
            Formula::BvUGt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvugt {sa} {sb})")
            }
            Formula::BvUGe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvuge {sa} {sb})")
            }

            Formula::BvSLt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvslt {sa} {sb})")
            }
            Formula::BvSLe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsle {sa} {sb})")
            }
            Formula::BvSGt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsgt {sa} {sb})")
            }
            Formula::BvSGe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsge {sa} {sb})")
            }

            Formula::Forall { var, sort, body } => {
                self.quantifier_depth += 1;
                let s_body = self.emit_formula(body);
                self.quantifier_depth -= 1;
                format!("(forall (({} {})) {s_body})", format_symbol(var), emit_sort(sort))
            }
            Formula::Exists { var, sort, body } => {
                self.quantifier_depth += 1;
                let s_body = self.emit_formula(body);
                self.quantifier_depth -= 1;
                format!("(exists (({} {})) {s_body})", format_symbol(var), emit_sort(sort))
            }
        }
    }

    fn emit_formula_with_lets(formula: &'a Formula, reserved: &'a BTreeMap<String, Sort>) -> String {
        let mut dag = Self::new(reserved, true);
        dag.count_formula(formula);
        let root = dag.emit_formula(formula);
        if dag.binding_defs.is_empty() {
            return root;
        }
        let mut out = String::new();
        for (name, def) in &dag.binding_defs {
            out.push_str("(let ((");
            out.push_str(name);
            out.push(' ');
            out.push_str(def);
            out.push_str(")) ");
        }
        out.push_str(&root);
        for _ in 0..dag.binding_defs.len() {
            out.push(')');
        }
        out
    }
}

/// Emits an SMT-LIB 2 term.
pub fn emit_term(term: &Term) -> String {
    let empty = BTreeMap::new();
    let mut dag = DagEmitter::new(&empty, false);
    dag.emit_term(term)
}

/// Emits an SMT-LIB 2 formula.
pub fn emit_formula(formula: &Formula) -> String {
    let empty = BTreeMap::new();
    let mut dag = DagEmitter::new(&empty, false);
    dag.emit_formula(formula)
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

    // Assert hypotheses (DAG let-compressed to prevent exponential blowup on shared subterms)
    for h in hypotheses {
        out.push_str(&format!(
            "(assert {})\n",
            DagEmitter::emit_formula_with_lets(h, &vars)
        ));
    }

    // Refutation form: assert negated goal
    let goal_str = DagEmitter::emit_formula_with_lets(goal, &vars);
    if mutant!("M48", true, false) {
        out.push_str(&format!("(assert {goal_str})\n"));
    } else {
        out.push_str(&format!("(assert (not {goal_str}))\n"));
    }

    // Check-sat only (Phase 1)
    if mutant!("M46", true, false) {
        out.push_str("(check-sat-assuming (false))\n");
    } else {
        out.push_str("(check-sat)\n");
    }

    out
}
