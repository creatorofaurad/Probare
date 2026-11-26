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
// PART 3: ZERO-EXTERNAL-CRATE S-EXPRESSION MODEL PARSER (Z3 & CVC5 NORMALIZED)
// ============================================================================

/// Normalized SMT-LIB2 model value parsed from Z3 or cvc5 `(get-model)` / `(get-value)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NormalizedValue {
    /// Unsigned bit-vector value masked to `width` bits.
    BitVec {
        /// Bit-width of the bit-vector.
        width: u32,
        /// Unsigned bit pattern (`value < 2^width` when `width < 128`).
        value: u128,
    },
    /// Boolean value.
    Bool(bool),
    /// Total array represented by a default value plus deterministic explicit stores.
    Array {
        /// Base/default element value of the array.
        default: Box<NormalizedValue>,
        /// Explicit index-to-element assignments in deterministic `BTreeMap` order.
        stores: BTreeMap<u128, NormalizedValue>,
    },
}

impl NormalizedValue {
    /// Returns the bit-vector `(value, width)` if this value is a bit-vector.
    pub fn as_bv(&self) -> Option<(u128, u32)> {
        match self {
            Self::BitVec { width, value } => Some((*value, *width)),
            _ => None,
        }
    }

    /// Returns the boolean value if this value is a `Bool`.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Formats a scalar normalized value as a canonical SMT-LIB2 literal string.
    pub fn to_smt_literal(&self) -> Option<String> {
        match self {
            Self::Bool(true) => Some("true".to_string()),
            Self::Bool(false) => Some("false".to_string()),
            Self::BitVec { width, value } => {
                if *width > 0 && *width % 4 == 0 {
                    let hex_len = (*width / 4) as usize;
                    Some(format!("#x{:0hex_len$x}", value))
                } else {
                    let bin_len = (*width).max(1) as usize;
                    Some(format!("#b{:0bin_len$b}", value))
                }
            }
            Self::Array { .. } => None,
        }
    }
}

/// Deterministic normalized counterexample model parsed from Z3 or cvc5 stdout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NormalizedModel {
    /// Variable assignments in deterministic lexicographical order.
    pub bindings: BTreeMap<String, NormalizedValue>,
}

/// Error returned when an SMT-LIB2 solver model is malformed, empty, or unsupported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverModelParseError {
    /// Solver output was empty or contained an explicit `(error ...)` / non-SAT line.
    NotSatOrEmpty(String),
    /// Unbalanced parentheses or truncated S-expression.
    MalformedSExpr(String),
    /// Unrecognized or invalid literal / expression form.
    InvalidValue(String),
}

impl std::fmt::Display for SolverModelParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSatOrEmpty(msg) => write!(f, "non-SAT or empty solver output: {msg}"),
            Self::MalformedSExpr(msg) => write!(f, "malformed S-expression in model: {msg}"),
            Self::InvalidValue(msg) => write!(f, "invalid value in model: {msg}"),
        }
    }
}

impl std::error::Error for SolverModelParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelToken {
    Open,
    Close,
    Atom(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelSExpr {
    Atom(String),
    List(Vec<ModelSExpr>),
}

fn tokenize_model_sexpr(input: &str) -> Result<Vec<ModelToken>, SolverModelParseError> {
    let mut tokens = Vec::with_capacity(512);
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == ';' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if ch == '(' {
            tokens.push(ModelToken::Open);
            i += 1;
        } else if ch == ')' {
            tokens.push(ModelToken::Close);
            i += 1;
        } else if ch == '|' {
            i += 1;
            let mut sym = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '|' {
                    closed = true;
                    i += 1;
                    break;
                }
                sym.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(SolverModelParseError::MalformedSExpr(
                    "unclosed |quoted| symbol".to_string(),
                ));
            }
            tokens.push(ModelToken::Atom(sym));
        } else if ch == '"' {
            i += 1;
            let mut lit = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        lit.push('"');
                        i += 2;
                        continue;
                    }
                    closed = true;
                    i += 1;
                    break;
                }
                lit.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(SolverModelParseError::MalformedSExpr(
                    "unclosed string literal".to_string(),
                ));
            }
            tokens.push(ModelToken::Atom(lit));
        } else {
            let mut atom = String::new();
            while i < chars.len()
                && !chars[i].is_whitespace()
                && chars[i] != '('
                && chars[i] != ')'
                && chars[i] != ';'
                && chars[i] != '|'
            {
                atom.push(chars[i]);
                i += 1;
            }
            tokens.push(ModelToken::Atom(atom));
        }
    }

    Ok(tokens)
}

fn parse_model_sexpr(
    tokens: &[ModelToken],
    pos: &mut usize,
) -> Result<ModelSExpr, SolverModelParseError> {
    if *pos >= tokens.len() {
        return Err(SolverModelParseError::MalformedSExpr(
            "unexpected end of tokens".to_string(),
        ));
    }
    match &tokens[*pos] {
        ModelToken::Open => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < tokens.len() && tokens[*pos] != ModelToken::Close {
                items.push(parse_model_sexpr(tokens, pos)?);
            }
            if *pos >= tokens.len() || tokens[*pos] != ModelToken::Close {
                return Err(SolverModelParseError::MalformedSExpr(
                    "unbalanced '('".to_string(),
                ));
            }
            *pos += 1;
            Ok(ModelSExpr::List(items))
        }
        ModelToken::Atom(a) => {
            *pos += 1;
            Ok(ModelSExpr::Atom(a.clone()))
        }
        ModelToken::Close => Err(SolverModelParseError::MalformedSExpr(
            "unexpected ')'".to_string(),
        )),
    }
}

fn mask_bv(value: u128, width: u32) -> u128 {
    if width >= 128 {
        value
    } else if width == 0 {
        0
    } else {
        value & ((1u128 << width) - 1)
    }
}

/// Evaluates a Z3 `as-array` helper function body `(ite (= param idx) val rest)` into a
/// `NormalizedValue::Array`.
fn eval_as_array_helper(
    param_name: &str,
    body: &ModelSExpr,
    env: &BTreeMap<String, NormalizedValue>,
    helpers: &BTreeMap<String, (String, ModelSExpr)>,
) -> Result<NormalizedValue, SolverModelParseError> {
    if let ModelSExpr::List(items) = body {
        if items.len() == 4 {
            if let ModelSExpr::Atom(op) = &items[0] {
                if op == "ite" {
                    if let Some(indices) = extract_eq_indices(param_name, &items[1], env, helpers)?
                    {
                        let then_val = eval_model_expr(&items[2], env, helpers)?;
                        let else_arr = eval_as_array_helper(param_name, &items[3], env, helpers)?;
                        if let NormalizedValue::Array {
                            default,
                            mut stores,
                        } = else_arr
                        {
                            for idx in indices {
                                stores.insert(idx, then_val.clone());
                            }
                            return Ok(NormalizedValue::Array { default, stores });
                        }
                    }
                }
            }
        }
    }
    let default_val = eval_model_expr(body, env, helpers)?;
    Ok(NormalizedValue::Array {
        default: Box::new(default_val),
        stores: BTreeMap::new(),
    })
}

fn extract_eq_indices(
    param_name: &str,
    cond: &ModelSExpr,
    env: &BTreeMap<String, NormalizedValue>,
    helpers: &BTreeMap<String, (String, ModelSExpr)>,
) -> Result<Option<Vec<u128>>, SolverModelParseError> {
    let ModelSExpr::List(items) = cond else {
        return Ok(None);
    };
    if items.is_empty() {
        return Ok(None);
    }
    let ModelSExpr::Atom(op) = &items[0] else {
        return Ok(None);
    };
    if op == "=" && items.len() == 3 {
        if matches!(&items[1], ModelSExpr::Atom(a) if a == param_name) {
            if let Some((v, _)) = eval_model_expr(&items[2], env, helpers)?.as_bv() {
                return Ok(Some(vec![v]));
            }
        }
        if matches!(&items[2], ModelSExpr::Atom(a) if a == param_name) {
            if let Some((v, _)) = eval_model_expr(&items[1], env, helpers)?.as_bv() {
                return Ok(Some(vec![v]));
            }
        }
    } else if op == "or" {
        let mut all = Vec::new();
        for sub in &items[1..] {
            if let Some(sub_idxs) = extract_eq_indices(param_name, sub, env, helpers)? {
                all.extend(sub_idxs);
            } else {
                return Ok(None);
            }
        }
        return Ok(Some(all));
    }
    Ok(None)
}

fn eval_model_expr(
    sexpr: &ModelSExpr,
    env: &BTreeMap<String, NormalizedValue>,
    helpers: &BTreeMap<String, (String, ModelSExpr)>,
) -> Result<NormalizedValue, SolverModelParseError> {
    match sexpr {
        ModelSExpr::Atom(s) => {
            if let Some(bound) = env.get(s) {
                return Ok(bound.clone());
            }
            if let Some(rest) = s.strip_prefix("#b") {
                if rest.is_empty() || !rest.chars().all(|c| c == '0' || c == '1') {
                    return Err(SolverModelParseError::InvalidValue(s.clone()));
                }
                let width = rest.len() as u32;
                let value = u128::from_str_radix(rest, 2)
                    .map_err(|_| SolverModelParseError::InvalidValue(s.clone()))?;
                Ok(NormalizedValue::BitVec { width, value })
            } else if let Some(rest) = s.strip_prefix("#x") {
                if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(SolverModelParseError::InvalidValue(s.clone()));
                }
                let width = (rest.len() * 4) as u32;
                let value = u128::from_str_radix(rest, 16)
                    .map_err(|_| SolverModelParseError::InvalidValue(s.clone()))?;
                Ok(NormalizedValue::BitVec { width, value })
            } else if s == "true" {
                Ok(NormalizedValue::Bool(true))
            } else if s == "false" {
                Ok(NormalizedValue::Bool(false))
            } else if let Ok(v) = s.parse::<u128>() {
                Ok(NormalizedValue::BitVec {
                    width: 64,
                    value: v,
                })
            } else if let Ok(v) = s.parse::<i128>() {
                Ok(NormalizedValue::BitVec {
                    width: 64,
                    value: mask_bv(v as u128, 64),
                })
            } else {
                Err(SolverModelParseError::InvalidValue(s.clone()))
            }
        }
        ModelSExpr::List(items) => {
            // (let ((v1 e1) ...) body)
            if items.len() == 3 {
                if let (ModelSExpr::Atom(op), ModelSExpr::List(bindings), body) =
                    (&items[0], &items[1], &items[2])
                {
                    if op == "let" {
                        let mut evaluated = Vec::with_capacity(bindings.len());
                        for b in bindings {
                            match b {
                                ModelSExpr::List(pair) if pair.len() == 2 => {
                                    let var_name = match &pair[0] {
                                        ModelSExpr::Atom(name) => name.clone(),
                                        _ => {
                                            return Err(SolverModelParseError::MalformedSExpr(
                                                "expected atom in let binding".to_string(),
                                            ))
                                        }
                                    };
                                    let val = eval_model_expr(&pair[1], env, helpers)?;
                                    evaluated.push((var_name, val));
                                }
                                _ => {
                                    return Err(SolverModelParseError::MalformedSExpr(
                                        "expected (var expr) in let".to_string(),
                                    ))
                                }
                            }
                        }
                        let mut inner_env = env.clone();
                        for (k, v) in evaluated {
                            inner_env.insert(k, v);
                        }
                        return eval_model_expr(body, &inner_env, helpers);
                    }
                }
            }

            // (_ bvN W) or (_ as-array k!0)
            if items.len() == 3 {
                if let (ModelSExpr::Atom(u), ModelSExpr::Atom(second), ModelSExpr::Atom(third)) =
                    (&items[0], &items[1], &items[2])
                {
                    if u == "_" {
                        if let Some(val_s) = second.strip_prefix("bv") {
                            let val = val_s
                                .parse::<u128>()
                                .map_err(|_| SolverModelParseError::InvalidValue(second.clone()))?;
                            let width = third
                                .parse::<u32>()
                                .map_err(|_| SolverModelParseError::InvalidValue(third.clone()))?;
                            return Ok(NormalizedValue::BitVec {
                                width,
                                value: mask_bv(val, width),
                            });
                        }
                        if second == "as-array" {
                            if let Some((param, helper_body)) = helpers.get(third) {
                                return eval_as_array_helper(param, helper_body, env, helpers);
                            }
                            return Err(SolverModelParseError::InvalidValue(format!(
                                "unresolved as-array helper {third}"
                            )));
                        }
                    }
                }
            }

            // Unary operators: (bvneg x), (not b), (- n)
            if items.len() == 2 {
                if let (ModelSExpr::Atom(op), sub) = (&items[0], &items[1]) {
                    if op == "bvneg" {
                        let sub_val = eval_model_expr(sub, env, helpers)?;
                        if let NormalizedValue::BitVec { width, value } = sub_val {
                            let neg = mask_bv(value.wrapping_neg(), width);
                            return Ok(NormalizedValue::BitVec { width, value: neg });
                        }
                    } else if op == "not" {
                        let sub_val = eval_model_expr(sub, env, helpers)?;
                        if let NormalizedValue::Bool(b) = sub_val {
                            return Ok(NormalizedValue::Bool(!b));
                        }
                    } else if op == "-" {
                        let sub_val = eval_model_expr(sub, env, helpers)?;
                        if let NormalizedValue::BitVec { width, value } = sub_val {
                            let neg = mask_bv(value.wrapping_neg(), width);
                            return Ok(NormalizedValue::BitVec { width, value: neg });
                        }
                    }
                }
            }

            // (store base idx val)
            if items.len() == 4 {
                if let ModelSExpr::Atom(op) = &items[0] {
                    if op == "store" {
                        let base_val = eval_model_expr(&items[1], env, helpers)?;
                        let idx_val = eval_model_expr(&items[2], env, helpers)?;
                        let elem_val = eval_model_expr(&items[3], env, helpers)?;
                        let Some((idx, _)) = idx_val.as_bv() else {
                            return Err(SolverModelParseError::InvalidValue(
                                "non-bitvec array index in store".to_string(),
                            ));
                        };
                        if let NormalizedValue::Array {
                            default,
                            mut stores,
                        } = base_val
                        {
                            stores.insert(idx, elem_val);
                            return Ok(NormalizedValue::Array { default, stores });
                        }
                        return Err(SolverModelParseError::InvalidValue(
                            "store base is not an array".to_string(),
                        ));
                    }
                }
            }

            // ((as const (Array ...)) default_val)
            if items.len() == 2 {
                if let ModelSExpr::List(as_const) = &items[0] {
                    if as_const.len() >= 2 {
                        if let (ModelSExpr::Atom(a), ModelSExpr::Atom(c)) =
                            (&as_const[0], &as_const[1])
                        {
                            if a == "as" && c == "const" {
                                let default_val = eval_model_expr(&items[1], env, helpers)?;
                                return Ok(NormalizedValue::Array {
                                    default: Box::new(default_val),
                                    stores: BTreeMap::new(),
                                });
                            }
                        }
                    }
                }
            }

            // (lambda ((x Sort)) body) — convert finite ite-chains into MapArray
            if items.len() == 3 {
                if let (ModelSExpr::Atom(op), ModelSExpr::List(params), body) =
                    (&items[0], &items[1], &items[2])
                {
                    if op == "lambda" && params.len() == 1 {
                        if let ModelSExpr::List(param_pair) = &params[0] {
                            if let Some(ModelSExpr::Atom(pname)) = param_pair.first() {
                                return eval_as_array_helper(pname, body, env, helpers);
                            }
                        }
                    }
                }
            }

            Err(SolverModelParseError::InvalidValue(format!("{sexpr:?}")))
        }
    }
}

/// Parses a Z3 or cvc5 SMT-LIB2 stdout payload (`(get-value ...)` or `(get-model)`,
/// with or without a leading `sat` line) into a deterministic [`NormalizedModel`].
pub fn parse_normalized_model(stdout: &str) -> Result<NormalizedModel, SolverModelParseError> {
    let cleaned_lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(';'))
        .collect();

    if cleaned_lines.is_empty() {
        return Err(SolverModelParseError::NotSatOrEmpty(
            "empty solver output".to_string(),
        ));
    }

    if cleaned_lines.iter().any(|l| l.starts_with("(error")) {
        return Err(SolverModelParseError::NotSatOrEmpty(
            cleaned_lines.join(" "),
        ));
    }

    let first_word = cleaned_lines[0].split_whitespace().next().unwrap_or("");
    let body_text = match first_word {
        "unsat" | "unknown" | "timeout" => {
            return Err(SolverModelParseError::NotSatOrEmpty(first_word.to_string()));
        }
        "sat" => {
            let joined = cleaned_lines.join("\n");
            let rest = joined.strip_prefix("sat").unwrap_or(&joined).trim();
            if rest.is_empty() {
                return Ok(NormalizedModel::default());
            }
            rest.to_string()
        }
        _ => cleaned_lines.join("\n"),
    };

    let tokens = tokenize_model_sexpr(&body_text)?;
    if tokens.is_empty() {
        return Ok(NormalizedModel::default());
    }

    let mut pos = 0;
    let root = parse_model_sexpr(&tokens, &mut pos)?;
    if pos != tokens.len() {
        return Err(SolverModelParseError::MalformedSExpr(
            "trailing tokens after model S-expression".to_string(),
        ));
    }

    let ModelSExpr::List(entries) = root else {
        return Err(SolverModelParseError::MalformedSExpr(
            "expected outer S-expression list".to_string(),
        ));
    };

    let slice = match entries.first() {
        Some(ModelSExpr::Atom(tag)) if tag == "model" => &entries[1..],
        _ => &entries[..],
    };

    let is_define_fun_model = slice.iter().any(|e| {
        matches!(
            e,
            ModelSExpr::List(items)
                if matches!(items.first(), Some(ModelSExpr::Atom(a)) if a == "define-fun")
        )
    });

    let mut model = NormalizedModel::default();

    if is_define_fun_model {
        // First pass: index parameterized helper functions (e.g. Z3's `k!0` for `as-array`).
        let mut helpers: BTreeMap<String, (String, ModelSExpr)> = BTreeMap::new();
        for entry in slice {
            if let ModelSExpr::List(items) = entry {
                if items.len() == 5
                    && matches!(&items[0], ModelSExpr::Atom(a) if a == "define-fun")
                {
                    if let (ModelSExpr::Atom(fname), ModelSExpr::List(params)) =
                        (&items[1], &items[2])
                    {
                        if params.len() == 1 {
                            if let ModelSExpr::List(ppair) = &params[0] {
                                if let Some(ModelSExpr::Atom(pname)) = ppair.first() {
                                    helpers.insert(
                                        fname.clone(),
                                        (pname.clone(), items[4].clone()),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Second pass: evaluate nullary `(define-fun <name> () <sort> <body>)` entries.
        let empty_env = BTreeMap::new();
        for entry in slice {
            let ModelSExpr::List(items) = entry else {
                return Err(SolverModelParseError::MalformedSExpr(
                    "expected define-fun entry in model".to_string(),
                ));
            };
            if items.len() == 5 && matches!(&items[0], ModelSExpr::Atom(a) if a == "define-fun") {
                let ModelSExpr::Atom(var_name) = &items[1] else {
                    return Err(SolverModelParseError::MalformedSExpr(
                        "expected variable name atom in define-fun".to_string(),
                    ));
                };
                if let ModelSExpr::List(params) = &items[2] {
                    if !params.is_empty() {
                        // Parameterized helper function (already indexed in `helpers`).
                        continue;
                    }
                }
                let val = eval_model_expr(&items[4], &empty_env, &helpers)?;
                model.bindings.insert(var_name.clone(), val);
            }
        }
    } else {
        // `(get-value ...)` list of `(var value)` pairs.
        let empty_env = BTreeMap::new();
        let empty_helpers = BTreeMap::new();
        for entry in slice {
            match entry {
                ModelSExpr::List(pair) if pair.len() == 2 => {
                    let ModelSExpr::Atom(var_name) = &pair[0] else {
                        return Err(SolverModelParseError::MalformedSExpr(
                            "expected variable name atom in get-value pair".to_string(),
                        ));
                    };
                    let val = eval_model_expr(&pair[1], &empty_env, &empty_helpers)?;
                    model.bindings.insert(var_name.clone(), val);
                }
                _ => {
                    return Err(SolverModelParseError::MalformedSExpr(
                        "expected (var value) pair in get-value output".to_string(),
                    ));
                }
            }
        }
    }

    Ok(model)
}

/// Parses an SMT-LIB2 model output into variable-value string pairs.
///
/// Supports both `(define-fun <VAR> () <SORT> <VAL>)` and `(get-value ((<VAR> <VAL>)))`,
/// preserving hex (`#x...`), binary (`#b...`), boolean (`true`/`false`), and `(_ bvN W)` values.
pub fn parse_model(stdout: &str) -> HashMap<String, String> {
    if let Ok(norm) = parse_normalized_model(stdout) {
        let mut out = HashMap::new();
        for (k, v) in norm.bindings {
            if let Some(lit) = v.to_smt_literal() {
                out.insert(k, lit);
            }
        }
        // Preserve raw `#b` spelling when the input explicitly used `#b` for a width divisible by 4.
        if let Ok(tokens) = tokenize_model_sexpr(stdout) {
            let mut i = 0;
            while i < tokens.len() {
                if matches!(&tokens[i], ModelToken::Atom(a) if a == "define-fun")
                    && i + 1 < tokens.len()
                {
                    if let ModelToken::Atom(var_name) = &tokens[i + 1] {
                        let mut scan = i + 2;
                        while scan < tokens.len() {
                            if let ModelToken::Atom(tok) = &tokens[scan] {
                                if tok == "define-fun" {
                                    break;
                                }
                                if tok.starts_with("#b") && out.contains_key(var_name) {
                                    out.insert(var_name.clone(), tok.clone());
                                    break;
                                }
                                if tok.starts_with("#x") || tok == "true" || tok == "false" {
                                    break;
                                }
                            }
                            scan += 1;
                        }
                    }
                }
                i += 1;
            }
        }
        return out;
    }

    HashMap::new()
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

    #[test]
    fn test_normalized_parser_handles_z3_let_arrays_and_cvc5_bv() {
        let z3_out = r#"sat
((x #x00000008)
 (flag true)
 (mem (let ((a!1 (store ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00) #x0000000000000008 #x5a)))
        (store a!1 #x0000000000000009 #x3c))))
"#;
        let m1 = parse_normalized_model(z3_out).unwrap();
        assert_eq!(
            m1.bindings.get("x"),
            Some(&NormalizedValue::BitVec {
                width: 32,
                value: 8
            })
        );
        assert_eq!(m1.bindings.get("flag"), Some(&NormalizedValue::Bool(true)));
        match m1.bindings.get("mem") {
            Some(NormalizedValue::Array { stores, .. }) => {
                assert_eq!(
                    stores.get(&8),
                    Some(&NormalizedValue::BitVec {
                        width: 8,
                        value: 0x5a
                    })
                );
                assert_eq!(
                    stores.get(&9),
                    Some(&NormalizedValue::BitVec {
                        width: 8,
                        value: 0x3c
                    })
                );
            }
            other => panic!("expected Array, got {other:?}"),
        }

        let cvc5_out = r#"sat
(
  (define-fun |fn.0| () (_ BitVec 64) (_ bv42 64))
  (define-fun |fn.1| () (_ BitVec 32) (bvneg (_ bv1 32)))
)
"#;
        let m2 = parse_normalized_model(cvc5_out).unwrap();
        assert_eq!(
            m2.bindings.get("fn.0"),
            Some(&NormalizedValue::BitVec {
                width: 64,
                value: 42
            })
        );
        assert_eq!(
            m2.bindings.get("fn.1"),
            Some(&NormalizedValue::BitVec {
                width: 32,
                value: 0xffff_ffff
            })
        );

        assert!(parse_normalized_model("unsat\n").is_err());
        assert!(parse_normalized_model("(error \"boom\")\n").is_err());
        assert!(parse_normalized_model("sat\n((x #x12").is_err());
    }
}
