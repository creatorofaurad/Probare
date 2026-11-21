//! Bridge from core `probare_ir` AST to the DAG-compressed SMT-LIB2 emitter.
//! Handles exhaustive Term and Formula variants with topological let-bindings.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use probare_ir::{Formula, Sort, Term};

/// SMT-LIB2 identifier safety formatter.
pub fn format_symbol(name: &str) -> String {
    if is_simple_symbol(name) {
        name.to_string()
    } else {
        format!("|{}|", name)
    }
}

/// Returns `true` if `name` is a valid unquoted SMT-LIB2 simple symbol.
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

/// Formats a [`Sort`] into its SMT-LIB2 sort expression.
pub fn emit_sort(sort: &Sort) -> String {
    match sort {
        Sort::Bool => "Bool".to_string(),
        Sort::BitVec(w) => format!("(_ BitVec {})", w),
        Sort::Array(idx, elem) => format!("(Array {} {})", emit_sort(idx), emit_sort(elem)),
    }
}

/// SmtEmitter specifically mapped to `probare_ir` AST.
#[derive(Default)]
pub struct ProbareSmtEmitter {
    /// Reference counts per hashed `Term` node.
    pub node_counts: HashMap<u64, usize>,
    /// Memoized `?vN` let-binding names for shared subterms.
    pub let_bindings: HashMap<u64, String>,
    /// Topologically ordered `(binding_name, smt_expr)` definitions.
    pub binding_defs: Vec<(String, String)>,
    /// Free variables discovered during Pass 1.
    pub declared_vars: BTreeMap<String, Sort>,
    /// Counter for generating fresh `?vN` binding names.
    pub next_var_id: usize,
    /// True if any array `Select` or `Store` term was encountered.
    pub has_arrays: bool,
}

impl ProbareSmtEmitter {
    /// Creates a new [`ProbareSmtEmitter`].
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn hash_term(term: &Term) -> u64 {
        let mut hasher = DefaultHasher::new();
        term.hash(&mut hasher);
        hasher.finish()
    }

    // ------------------------------------------------------------------------
    // PASS 1: DAG NODE COUNTING
    // ------------------------------------------------------------------------

    /// Pass 1: counts subterm occurrences across `formula`.
    pub fn count_formula(&mut self, formula: &Formula) {
        match formula {
            Formula::True | Formula::False => {}
            Formula::Var(name) => {
                self.declared_vars.entry(name.clone()).or_insert(Sort::Bool);
            }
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
                self.count_terms(a);
                self.count_terms(b);
            }
            Formula::Forall { body, .. } | Formula::Exists { body, .. } => {
                self.count_formula(body);
            }
        }
    }

    /// Pass 1: counts occurrences of `term` and records free variables.
    pub fn count_terms(&mut self, term: &Term) {
        let h = Self::hash_term(term);
        *self.node_counts.entry(h).or_insert(0) += 1;

        match term {
            Term::Var(name, sort) => {
                self.declared_vars
                    .entry(name.clone())
                    .or_insert_with(|| sort.clone());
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
            | Term::BVConcat(a, b) => {
                self.count_terms(a);
                self.count_terms(b);
            }
            Term::BVNeg(a)
            | Term::BVNot(a)
            | Term::ZeroExtend(_, a)
            | Term::SignExtend(_, a)
            | Term::Extract(_, _, a) => {
                self.count_terms(a);
            }
            Term::Select(arr, idx) => {
                self.has_arrays = true;
                self.count_terms(arr);
                self.count_terms(idx);
            }
            Term::Store(arr, idx, val) => {
                self.has_arrays = true;
                self.count_terms(arr);
                self.count_terms(idx);
                self.count_terms(val);
            }
            Term::Ite(cond, a, b) => {
                self.count_formula(cond);
                self.count_terms(a);
                self.count_terms(b);
            }
            Term::Fma(a, b, c) => {
                self.count_terms(a);
                self.count_terms(b);
                self.count_terms(c);
            }
        }
    }

    // ------------------------------------------------------------------------
    // PASS 2: LET-BINDING EMISSION
    // ------------------------------------------------------------------------

    /// Pass 2: emits `term` with shared-subterm let-bindings.
    pub fn emit_term(&mut self, term: &Term) -> String {
        let h = Self::hash_term(term);
        let is_leaf = matches!(
            term,
            Term::Var(_, _) | Term::BoolLit(_) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _)
        );

        if !is_leaf {
            if let Some(existing_binding) = self.let_bindings.get(&h) {
                return existing_binding.clone();
            }

            let count = self.node_counts.get(&h).copied().unwrap_or(0);
            if count > 1 {
                self.next_var_id += 1;
                let var_name = format!("?v{}", self.next_var_id);
                self.let_bindings.insert(h, var_name.clone());

                let inner = self.emit_term_raw(term);
                self.binding_defs.push((var_name.clone(), inner));
                return var_name;
            }
        }

        self.emit_term_raw(term)
    }

    /// Pass 2: emits `term` directly without consulting the let-binding table.
    pub fn emit_term_raw(&mut self, term: &Term) -> String {
        match term {
            Term::Var(name, _) => format_symbol(name),
            Term::BoolLit(true) => "true".to_string(),
            Term::BoolLit(false) => "false".to_string(),
            Term::BitVecLit(v, w) => format!("(_ bv{} {})", v, w),
            Term::BigBitVecLit(bv, w) => bv.to_smt_hex(*w),

            Term::BVAdd(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvadd {} {})", sa, sb)
            }
            Term::BVSub(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsub {} {})", sa, sb)
            }
            Term::BVMul(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvmul {} {})", sa, sb)
            }
            Term::BVUDiv(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvudiv {} {})", sa, sb)
            }
            Term::BVSDiv(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsdiv {} {})", sa, sb)
            }
            Term::BVURem(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvurem {} {})", sa, sb)
            }
            Term::BVSRem(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsrem {} {})", sa, sb)
            }
            Term::BVNeg(a) => {
                let sa = self.emit_term(a);
                format!("(bvneg {})", sa)
            }

            Term::BVAnd(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvand {} {})", sa, sb)
            }
            Term::BVOr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvor {} {})", sa, sb)
            }
            Term::BVXor(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvxor {} {})", sa, sb)
            }
            Term::BVNot(a) => {
                let sa = self.emit_term(a);
                format!("(bvnot {})", sa)
            }
            Term::BVShl(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvshl {} {})", sa, sb)
            }
            Term::BVLshr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvlshr {} {})", sa, sb)
            }
            Term::BVAshr(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvashr {} {})", sa, sb)
            }

            Term::ZeroExtend(k, a) => {
                let sa = self.emit_term(a);
                format!("((_ zero_extend {}) {})", k, sa)
            }
            Term::SignExtend(k, a) => {
                let sa = self.emit_term(a);
                format!("((_ sign_extend {}) {})", k, sa)
            }
            Term::Extract(hi, lo, a) => {
                let sa = self.emit_term(a);
                format!("((_ extract {} {}) {})", hi, lo, sa)
            }

            Term::Select(arr, idx) => {
                let s_arr = self.emit_term(arr);
                let s_idx = self.emit_term(idx);
                format!("(select {} {})", s_arr, s_idx)
            }
            Term::Store(arr, idx, val) => {
                let s_arr = self.emit_term(arr);
                let s_idx = self.emit_term(idx);
                let s_val = self.emit_term(val);
                format!("(store {} {} {})", s_arr, s_idx, s_val)
            }
            Term::BVConcat(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(concat {} {})", sa, sb)
            }
            Term::Ite(c, a, b) => {
                let sc = self.emit_formula(c);
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(ite {} {} {})", sc, sa, sb)
            }
            Term::Fma(a, b, c) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                let sc = self.emit_term(c);
                format!("(fp.fma roundNearestEven {} {} {})", sa, sb, sc)
            }
        }
    }

    /// Pass 2: emits `formula` as an SMT-LIB2 boolean expression.
    pub fn emit_formula(&mut self, formula: &Formula) -> String {
        match formula {
            Formula::True => "true".to_string(),
            Formula::False => "false".to_string(),
            Formula::Var(name) => format_symbol(name),
            Formula::Not(p) => {
                let sp = self.emit_formula(p);
                format!("(not {})", sp)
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
                format!("(=> {} {})", sa, sb)
            }
            Formula::Iff(a, b) => {
                let sa = self.emit_formula(a);
                let sb = self.emit_formula(b);
                format!("(= {} {})", sa, sb)
            }
            Formula::Eq(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(= {} {})", sa, sb)
            }

            Formula::BvULt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvult {} {})", sa, sb)
            }
            Formula::BvULe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvule {} {})", sa, sb)
            }
            Formula::BvUGt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvugt {} {})", sa, sb)
            }
            Formula::BvUGe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvuge {} {})", sa, sb)
            }

            Formula::BvSLt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvslt {} {})", sa, sb)
            }
            Formula::BvSLe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsle {} {})", sa, sb)
            }
            Formula::BvSGt(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsgt {} {})", sa, sb)
            }
            Formula::BvSGe(a, b) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                format!("(bvsge {} {})", sa, sb)
            }

            Formula::Forall { var, sort, body } => {
                let s_body = self.emit_formula(body);
                format!(
                    "(forall (({} {})) {})",
                    format_symbol(var),
                    emit_sort(sort),
                    s_body
                )
            }
            Formula::Exists { var, sort, body } => {
                let s_body = self.emit_formula(body);
                format!(
                    "(exists (({} {})) {})",
                    format_symbol(var),
                    emit_sort(sort),
                    s_body
                )
            }
        }
    }
}

/// Generates an SMT-LIB2 script for any `probare_ir::Formula` using DAG-compression let-bindings.
pub fn emit_probare_formula(formula: &Formula) -> String {
    let mut emitter = ProbareSmtEmitter::new();

    // Pass 1: Count DAG term frequencies and discover memory usage / variables.
    emitter.count_formula(formula);

    // Pass 2: Emit the root formula, registering topologically ordered let bindings.
    let root_formula_str = emitter.emit_formula(formula);

    let mut out = String::with_capacity(4096);

    // Theory Logic
    if emitter.has_arrays {
        out.push_str("(set-logic QF_AUFBV)\n");
    } else {
        out.push_str("(set-logic QF_BV)\n");
    }

    // Declare free variables.
    for (name, sort) in &emitter.declared_vars {
        out.push_str(&format!(
            "(declare-fun {} () {})\n",
            format_symbol(name),
            emit_sort(sort)
        ));
    }

    // Wrap the root formula in nested let-bindings.
    out.push_str("(assert\n");
    let num_bindings = emitter.binding_defs.len();
    for (var, def) in &emitter.binding_defs {
        out.push_str(&format!("  (let (({} {}))\n", var, def));
    }

    out.push_str(&format!("    {}\n", root_formula_str));

    for _ in 0..num_bindings {
        out.push_str("  )\n");
    }
    out.push_str(")\n");

    out.push_str("(check-sat)\n");
    out.push_str("(get-model)\n");

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_probare_ir_bridge_dag_compression() {
        let x = Term::var("x", Sort::BitVec(32));
        let y = Term::var("y", Sort::BitVec(32));
        let shared = Term::BVAdd(Box::new(x), Box::new(y));

        let formula = Formula::Eq(
            Box::new(Term::BVMul(
                Box::new(shared.clone()),
                Box::new(shared.clone()),
            )),
            Box::new(Term::BVSub(
                Box::new(shared.clone()),
                Box::new(Term::BitVecLit(1, 32)),
            )),
        );

        let smt = emit_probare_formula(&formula);

        assert!(smt.contains("(set-logic QF_BV)"));
        assert!(smt.contains("(declare-fun x () (_ BitVec 32))"));
        assert!(smt.contains("(declare-fun y () (_ BitVec 32))"));
        assert!(smt.contains("(let ((?v1 (bvadd x y)))"));
        assert!(smt.contains("(= (bvmul ?v1 ?v1) (bvsub ?v1 (_ bv1 32)))"));
    }
}
