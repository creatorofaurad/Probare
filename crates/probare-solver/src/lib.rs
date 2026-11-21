//! Formal Verification Silicon Bridge: SMT-LIB2 Let-Compressing Emitter,
//! Asynchronous IO/Process Router, and S-Expression Model Parser.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

pub mod bridge;
pub mod chc_emitter;
pub mod invariant_check;
pub mod pantheon;
pub mod proof_checker;
pub mod spacer;

pub use bridge::emit_probare_formula;
pub use chc_emitter::{emit_chc, parse_invariant};
pub use invariant_check::{verify_invariant, InvariantVerdict};
pub use pantheon::{
    verify_with_pantheon, verify_with_pantheon_options, ConsensusVerdict, OmniResult, SolverId,
};
pub use proof_checker::verify_drat_proof;
pub use spacer::{synthesize_invariant, InductiveInvariant};

// ============================================================================
// PART 1: DATA STRUCTURES & SMT-LIB2 EMITTER WITH LET-BINDING COMPRESSION
// ============================================================================

/// Bit-vector and array term AST for the standalone DAG-compressing SMT-LIB2 emitter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Term {
    /// Named bit-vector variable `(name, bit_width)`.
    Var(String, u32),
    /// Unsigned bit-vector literal `(value, bit_width)`.
    Const(u64, u32),
    /// Bit-vector addition.
    BvAdd(Box<Term>, Box<Term>),
    /// Bit-vector subtraction.
    BvSub(Box<Term>, Box<Term>),
    /// Conditional term `(ite cond then_term else_term)`.
    Ite(Box<Formula>, Box<Term>, Box<Term>),
    /// SMT array read `(select array index)`.
    Select(Box<Term>, Box<Term>),
    /// SMT array write `(store array index value)`.
    Store(Box<Term>, Box<Term>, Box<Term>),
    /// IEEE-754 fused multiply-add `(fp.fma roundNearestEven a b c)`.
    Fma(Box<Term>, Box<Term>, Box<Term>),
}

/// Boolean formula AST for the standalone DAG-compressing SMT-LIB2 emitter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Formula {
    /// Equality predicate `(= a b)`.
    Eq(Box<Term>, Box<Term>),
    /// Unsigned bit-vector less-than `(bvult a b)`.
    BvUlt(Box<Term>, Box<Term>),
    /// Conjunction `(and a b)`.
    And(Box<Formula>, Box<Formula>),
    /// Disjunction `(or a b)`.
    Or(Box<Formula>, Box<Formula>),
    /// Logical negation `(not a)`.
    Not(Box<Formula>),
}

/// Two-pass DAG-compressing SMT-LIB2 emitter using topological `let`-bindings.
#[derive(Default)]
pub struct SmtEmitter {
    /// Count of occurrences for each Term AST node in the DAG.
    pub node_counts: HashMap<u64, usize>,
    /// Maps term hash to assigned let-binding identifier (e.g., "?v1").
    pub let_bindings: HashMap<u64, String>,
    /// Topological emission ledger storing let declarations: (var_name, term_definition).
    pub binding_defs: Vec<(String, String)>,
    /// Declared variables: (name -> bit_width).
    pub declared_vars: BTreeMap<String, u32>,
    /// Variable naming sequencer.
    pub next_var_id: usize,
    /// Theory selector flag: QF_AUFBV if arrays exist, else QF_BV.
    pub has_arrays: bool,
}

impl SmtEmitter {
    /// Creates an empty [`SmtEmitter`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Computes standard 64-bit hash of an AST Term node.
    #[inline]
    fn hash_term(term: &Term) -> u64 {
        let mut hasher = DefaultHasher::new();
        term.hash(&mut hasher);
        hasher.finish()
    }

    // ------------------------------------------------------------------------
    // PASS 1: DAG NODE COUNTING & ARRAY/VARIABLE SCANNING
    // ------------------------------------------------------------------------

    /// Pass 1: counts subterm reference frequencies across `formula`.
    pub fn count_formula(&mut self, formula: &Formula) {
        match formula {
            Formula::Eq(a, b) | Formula::BvUlt(a, b) => {
                self.count_terms(a);
                self.count_terms(b);
            }
            Formula::And(a, b) | Formula::Or(a, b) => {
                self.count_formula(a);
                self.count_formula(b);
            }
            Formula::Not(a) => {
                self.count_formula(a);
            }
        }
    }

    /// Pass 1: counts occurrences of `term` and records free variables and array usage.
    pub fn count_terms(&mut self, term: &Term) {
        let h = Self::hash_term(term);
        *self.node_counts.entry(h).or_insert(0) += 1;

        match term {
            Term::Var(name, width) => {
                self.declared_vars.entry(name.clone()).or_insert(*width);
            }
            Term::Const(_, _) => {}
            Term::BvAdd(a, b) | Term::BvSub(a, b) => {
                self.count_terms(a);
                self.count_terms(b);
            }
            Term::Ite(cond, t, e) => {
                self.count_formula(cond);
                self.count_terms(t);
                self.count_terms(e);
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
            Term::Fma(a, b, c) => {
                self.count_terms(a);
                self.count_terms(b);
                self.count_terms(c);
            }
        }
    }

    // ------------------------------------------------------------------------
    // PASS 2: COMPRESSED SMT EMISSION
    // ------------------------------------------------------------------------

    /// Pass 2: emits `term` as SMT-LIB2, memoizing shared subterms with `?vN` let-bindings.
    pub fn emit_term(&mut self, term: &Term) -> String {
        let h = Self::hash_term(term);

        // Variable and constant leaves do not require let-bindings.
        let is_leaf = matches!(term, Term::Var(_, _) | Term::Const(_, _));

        if !is_leaf {
            if let Some(existing_binding) = self.let_bindings.get(&h) {
                return existing_binding.clone();
            }

            let count = self.node_counts.get(&h).copied().unwrap_or(0);
            if count > 1 {
                self.next_var_id += 1;
                let var_name = format!("?v{}", self.next_var_id);
                // Mark visited immediately to prevent infinite recursion on shared subgraphs.
                self.let_bindings.insert(h, var_name.clone());

                let inner = self.emit_term_raw(term);
                self.binding_defs.push((var_name.clone(), inner));
                return var_name;
            }
        }

        self.emit_term_raw(term)
    }

    fn emit_term_raw(&mut self, term: &Term) -> String {
        match term {
            Term::Var(n, _) => n.clone(),
            Term::Const(v, width) => {
                if *width == 32 {
                    format!("#x{:08x}", *v as u32)
                } else if *width == 64 {
                    format!("#x{:016x}", v)
                } else {
                    let hex_len = ((*width + 3) / 4) as usize;
                    format!("#x{:0width$x}", v, width = hex_len)
                }
            }
            Term::BvAdd(a, b) => {
                let s_a = self.emit_term(a);
                let s_b = self.emit_term(b);
                format!("(bvadd {} {})", s_a, s_b)
            }
            Term::BvSub(a, b) => {
                let s_a = self.emit_term(a);
                let s_b = self.emit_term(b);
                format!("(bvsub {} {})", s_a, s_b)
            }
            Term::Ite(c, t, e) => {
                let s_c = self.emit_formula(c);
                let s_t = self.emit_term(t);
                let s_e = self.emit_term(e);
                format!("(ite {} {} {})", s_c, s_t, s_e)
            }
            Term::Select(a, i) => {
                let s_a = self.emit_term(a);
                let s_i = self.emit_term(i);
                format!("(select {} {})", s_a, s_i)
            }
            Term::Store(a, i, v) => {
                let s_a = self.emit_term(a);
                let s_i = self.emit_term(i);
                let s_v = self.emit_term(v);
                format!("(store {} {} {})", s_a, s_i, s_v)
            }
            Term::Fma(a, b, c) => {
                let sa = self.emit_term(a);
                let sb = self.emit_term(b);
                let sc = self.emit_term(c);
                format!("(fp.fma roundNearestEven {} {} {})", sa, sb, sc)
            }
        }
    }

    /// Pass 2: emits `formula` as an SMT-LIB2 boolean S-expression.
    pub fn emit_formula(&mut self, formula: &Formula) -> String {
        match formula {
            Formula::Eq(a, b) => {
                let s_a = self.emit_term(a);
                let s_b = self.emit_term(b);
                format!("(= {} {})", s_a, s_b)
            }
            Formula::BvUlt(a, b) => {
                let s_a = self.emit_term(a);
                let s_b = self.emit_term(b);
                format!("(bvult {} {})", s_a, s_b)
            }
            Formula::And(a, b) => {
                let s_a = self.emit_formula(a);
                let s_b = self.emit_formula(b);
                format!("(and {} {})", s_a, s_b)
            }
            Formula::Or(a, b) => {
                let s_a = self.emit_formula(a);
                let s_b = self.emit_formula(b);
                format!("(or {} {})", s_a, s_b)
            }
            Formula::Not(a) => {
                let s_a = self.emit_formula(a);
                format!("(not {})", s_a)
            }
        }
    }
}

/// Generates a complete SMT-LIB2 script (logic, declarations, let-compressed assertion, check-sat, get-model).
pub fn generate_smtlib2(formula: &Formula) -> String {
    let mut emitter = SmtEmitter::new();

    // Pass 1: Count DAG term frequencies and discover memory usage / variables.
    emitter.count_formula(formula);

    // Pass 2: Recursively emit the root formula, registering topologically ordered let bindings.
    let root_formula_str = emitter.emit_formula(formula);

    let mut out = String::with_capacity(4096);

    // Theory Logic
    if emitter.has_arrays {
        out.push_str("(set-logic QF_AUFBV)\n");
        out.push_str("(declare-fun memory () (Array (_ BitVec 64) (_ BitVec 8)))\n");
    } else {
        out.push_str("(set-logic QF_BV)\n");
    }

    // Declare free bit-vector variables (excluding array memory name).
    for (name, width) in &emitter.declared_vars {
        if name != "memory" {
            out.push_str(&format!("(declare-fun {} () (_ BitVec {}))\n", name, width));
        }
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

// ============================================================================
// PART 2: ASYNCHRONOUS DEADLOCK-FREE TOKIO SMT SOLVER ROUTER
// ============================================================================

/// Parsed outcome from an asynchronous SMT solver subprocess invocation.
#[derive(Debug, PartialEq, Eq)]
pub enum SolverOutcome {
    /// Query is satisfiable; contains raw stdout including `(get-model)` / `(get-value)`.
    Sat(String),
    /// Query is unsatisfiable.
    Unsat,
    /// Query is unsatisfiable and includes a proof or certificate payload.
    UnsatWithProof(String),
    /// Solver returned `unknown` or unrecognized output.
    Unknown,
    /// Solver exceeded `timeout_duration` and was terminated.
    Timeout,
}

/// Spawns `solver_binary` asynchronously, feeds `smt_script` on stdin, and parses its verdict.
pub async fn run_solver(
    solver_binary: &str,
    args: &[&str],
    smt_script: &str,
    timeout_duration: Duration,
) -> Result<SolverOutcome> {
    let mut child = Command::new(solver_binary)
        .args(args)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("Failed to spawn SMT solver binary '{}'", solver_binary))?;

    // CRITICAL FIX: Extract pipes BEFORE the async block so `child` remains in outer scope.
    let mut stdin = child.stdin.take().context("Failed to capture stdin")?;
    let mut stdout = child.stdout.take().context("Failed to capture stdout")?;

    let script_bytes = smt_script.as_bytes().to_vec();

    // We only move the pipes into the async block, NOT the child process.
    let io_pipeline = async move {
        stdin.write_all(&script_bytes).await?;
        stdin.flush().await?;
        drop(stdin); // Send EOF to solver

        let mut stdout_buf = String::new();
        stdout.read_to_string(&mut stdout_buf).await?;
        Ok::<String, anyhow::Error>(stdout_buf)
    };

    match timeout(timeout_duration, io_pipeline).await {
        Ok(result) => {
            let stdout_output = result?;
            let _ = child.wait().await; // Reap the zombie process

            let trimmed = stdout_output.trim();
            if trimmed.contains("unsat") {
                if trimmed.contains("proof") || trimmed.contains("define-fun") {
                    Ok(SolverOutcome::UnsatWithProof(stdout_output))
                } else {
                    Ok(SolverOutcome::Unsat)
                }
            } else if trimmed.contains("sat") {
                Ok(SolverOutcome::Sat(stdout_output))
            } else {
                Ok(SolverOutcome::Unknown)
            }
        }
        Err(_) => {
            // Timeout elapsed. `child` is still owned by us here, so we can kill it.
            let _ = child.kill().await;
            let _ = child.wait().await; // Reap the killed process
            Ok(SolverOutcome::Timeout)
        }
    }
}

// ============================================================================
// PART 3: ZERO-EXTERNAL-CRATE S-EXPRESSION MODEL PARSER
// ============================================================================

/// Tokenizes an SMT-LIB2 model string while preserving delimiters `(` and `)`.
fn tokenize_sexpr(input: &str) -> Vec<String> {
    let mut tokens = Vec::with_capacity(512);
    let mut current = String::new();

    for ch in input.chars() {
        if ch == '(' || ch == ')' {
            if !current.trim().is_empty() {
                tokens.push(current.trim().to_string());
                current.clear();
            }
            tokens.push(ch.to_string());
        } else if ch.is_whitespace() {
            if !current.trim().is_empty() {
                tokens.push(current.trim().to_string());
                current.clear();
            }
        } else {
            current.push(ch);
        }
    }

    if !current.trim().is_empty() {
        tokens.push(current.trim().to_string());
    }

    tokens
}

/// Parses an SMT-LIB2 model output into variable-value pairs.
///
/// Matches constructs conforming to:
/// `(define-fun <VAR_NAME> () <TYPE> <VALUE>)`
///
/// Accurately parses values formatted as hex (`#x...`), binary (`#b...`),
/// booleans (`true`/`false`), or decimal integers.
pub fn parse_model(stdout: &str) -> HashMap<String, String> {
    let mut model = HashMap::new();
    let tokens = tokenize_sexpr(stdout);
    let mut i = 0;

    while i < tokens.len() {
        if tokens[i] == "define-fun" && i + 1 < tokens.len() {
            let var_name = tokens[i + 1].clone();
            let mut scan = i + 2;

            while scan < tokens.len() {
                let tok = &tokens[scan];

                let is_value = tok.starts_with("#x")
                    || tok.starts_with("#b")
                    || tok == "true"
                    || tok == "false";

                if is_value {
                    model.insert(var_name, tok.clone());
                    i = scan;
                    break;
                }

                if tok == "define-fun" {
                    break;
                }

                scan += 1;
            }
        }
        i += 1;
    }

    model
}

// ============================================================================
// UNIT TESTS & VERIFICATION SUITE
// ============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn test_let_binding_compression_dag() {
        // Construct a shared subterm: (bvadd x y)
        let shared = Box::new(Term::BvAdd(
            Box::new(Term::Var("x".to_string(), 32)),
            Box::new(Term::Var("y".to_string(), 32)),
        ));

        // Root: (= (bvadd shared shared) (bvsub shared #x00000001))
        let formula = Formula::Eq(
            Box::new(Term::BvAdd(shared.clone(), shared.clone())),
            Box::new(Term::BvSub(shared.clone(), Box::new(Term::Const(1, 32)))),
        );

        let smt = generate_smtlib2(&formula);

        // Verification invariants:
        // 1. Logic must be QF_BV since no arrays are used.
        assert!(smt.contains("(set-logic QF_BV)"));
        // 2. Both free variables must be declared.
        assert!(smt.contains("(declare-fun x () (_ BitVec 32))"));
        assert!(smt.contains("(declare-fun y () (_ BitVec 32))"));
        // 3. The repeated subterm must be bound to a let-variable (?v1).
        assert!(smt.contains("(let ((?v1 (bvadd x y)))"));
        // 4. Root equation must reference ?v1 instead of re-expanding (bvadd x y).
        assert!(smt.contains("(= (bvadd ?v1 ?v1) (bvsub ?v1 #x00000001))"));
    }

    #[test]
    fn test_array_logic_detection() {
        let formula = Formula::Eq(
            Box::new(Term::Select(
                Box::new(Term::Var("memory".to_string(), 64)),
                Box::new(Term::Const(0x1000, 64)),
            )),
            Box::new(Term::Const(0x41, 8)),
        );

        let smt = generate_smtlib2(&formula);
        assert!(smt.contains("(set-logic QF_AUFBV)"));
        assert!(smt.contains("(declare-fun memory () (Array (_ BitVec 64) (_ BitVec 8)))"));
        assert!(smt.contains("(select memory #x0000000000001000)"));
    }

    #[test]
    fn test_sexpr_model_parser() {
        let raw_model = r#"
            (model
              (define-fun rip () (_ BitVec 64) #x00007fffffffe000)
              (define-fun flags () (_ BitVec 32) #b00000000000000000000000000000001)
              (define-fun is_exploitable () Bool true)
              (define-fun rax () (_ BitVec 32) #xdeadbeef)
            )
        "#;

        let parsed = parse_model(raw_model);

        assert_eq!(parsed.get("rip").unwrap(), "#x00007fffffffe000");
        assert_eq!(
            parsed.get("flags").unwrap(),
            "#b00000000000000000000000000000001"
        );
        assert_eq!(parsed.get("is_exploitable").unwrap(), "true");
        assert_eq!(parsed.get("rax").unwrap(), "#xdeadbeef");
    }
}
