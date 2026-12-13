//! Deterministic counterexample minimization via bounded SMT re-querying and offline tightening.
//!
//! Shrinks oversized symbolic buffer lengths (capping unconstrained lengths to `<= 4096` bytes)
//! and huge unconstrained bit-vector constants into concise, human-readable counterexamples
//! while preserving exact satisfiability of the violated obligation.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use probare_ir::{eval_formula, Formula, ModelValue as IrModelValue, Sort, Term};
use probare_smt::{emit_get_value, emit_query};

use crate::model_extract::{
    extract_concrete_model, parse_normalized_model, ConcreteModel, NormalizedModel,
    NormalizedValue, ParamSpec, ParamType, ReproError,
};

/// Default maximum byte size for unconstrained symbolic buffers (`4096` bytes).
pub const DEFAULT_MAX_BUFFER_SIZE: u64 = 4096;

/// Configuration governing counterexample minimization bounds and solver budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinimizeConfig {
    /// Hard upper bound for unconstrained buffer/object lengths (default `4096`).
    pub max_buffer_size: u64,
    /// Maximum number of bounded SMT tightening queries per counterexample.
    pub max_smt_queries: usize,
    /// Per-query timeout when invoking `z3` for tightening.
    pub solver_timeout: Duration,
    /// Whether live SMT re-query tightening is enabled when formulas are supplied.
    pub enable_smt_requery: bool,
}

impl Default for MinimizeConfig {
    fn default() -> Self {
        Self {
            max_buffer_size: DEFAULT_MAX_BUFFER_SIZE,
            max_smt_queries: 8,
            solver_timeout: Duration::from_millis(750),
            enable_smt_requery: true,
        }
    }
}

/// Deterministically tightens a [`ConcreteModel`] without invoking an external solver.
///
/// - Caps every unconstrained symbolic object's size to `<= config.max_buffer_size`
///   while preserving the highest explicitly constrained byte offset (`max_off + 1`).
/// - Removes redundant zero bytes and offsets outside the finalized object span.
pub fn minimize_model_offline(model: &ConcreteModel, config: &MinimizeConfig) -> ConcreteModel {
    let mut out = model.clone();
    let cap = config.max_buffer_size.max(1);

    for obj in out.objects.values_mut() {
        let max_constrained_end = obj
            .bytes
            .keys()
            .next_back()
            .copied()
            .map_or(1, |off| off.saturating_add(1));

        if obj.size > cap {
            obj.size = max_constrained_end.min(cap).max(16).min(cap);
            if max_constrained_end > obj.size {
                obj.size = max_constrained_end;
            }
        }
        if obj.size == 0 {
            obj.size = 1;
        }

        let sz = obj.size;
        obj.bytes.retain(|&off, _| off < sz);
    }

    out
}

/// Evaluates whether a [`NormalizedModel`] satisfies `hypotheses && !goal` using `probare-ir`.
pub fn verify_normalized_model_against_ir(
    hypotheses: &[Formula],
    goal: &Formula,
    model: &NormalizedModel,
) -> bool {
    let mut env: HashMap<String, IrModelValue> = HashMap::new();
    for (name, val) in &model.bindings {
        match val {
            NormalizedValue::Bool(b) => {
                env.insert(name.clone(), IrModelValue::Bool(*b));
            }
            NormalizedValue::BitVec { width, value } => {
                let mask = if *width >= 128 {
                    u128::MAX
                } else {
                    (1u128 << width) - 1
                };
                env.insert(name.clone(), IrModelValue::BitVec(*value & mask, *width));
            }
            NormalizedValue::Array { default, stores } => {
                let def = match default.as_ref() {
                    NormalizedValue::BitVec { value, .. } => *value,
                    NormalizedValue::Bool(b) => u128::from(*b),
                    NormalizedValue::Array { .. } => continue,
                };
                let mut m = HashMap::new();
                for (&idx, ev) in stores {
                    let v = match ev {
                        NormalizedValue::BitVec { value, .. } => *value,
                        NormalizedValue::Bool(b) => u128::from(*b),
                        NormalizedValue::Array { .. } => continue,
                    };
                    if v != def {
                        m.insert(idx, v);
                    }
                }
                env.insert(name.clone(), IrModelValue::Array(m, def));
            }
        }
    }
    let hyps_ok = hypotheses
        .iter()
        .all(|h| matches!(eval_formula(h, &env), Ok(true)));
    let goal_violated = matches!(eval_formula(goal, &env), Ok(false));
    hyps_ok && goal_violated
}

/// Runs a bounded Z3 re-query with `extra_constraints` appended to `hypotheses`.
/// Returns `Some(NormalizedModel)` iff Z3 returns `sat` and the model parses cleanly.
fn try_z3_tightened_query(
    hypotheses: &[Formula],
    extra_constraints: &[Formula],
    goal: &Formula,
    timeout: Duration,
) -> Option<NormalizedModel> {
    let mut full_hyps = Vec::with_capacity(hypotheses.len() + extra_constraints.len());
    full_hyps.extend_from_slice(hypotheses);
    full_hyps.extend_from_slice(extra_constraints);

    let mut script = emit_query(&full_hyps, goal);
    if let Some(gv) = emit_get_value(&full_hyps, goal) {
        script.push_str(&gv);
    }

    let mut child = Command::new("z3")
        .args(["-in", "-smt2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;

    if let Some(mut stdin) = child.stdin.take() {
        let bytes = script.into_bytes();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }

    let stdout_pipe = child.stdout.take()?;
    let reader_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut reader = stdout_pipe;
        let _ = reader.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = reader_handle.join().ok()?;
                if !status.success() {
                    return None;
                }
                let first_line = stdout
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with(';'))?;
                if first_line != "sat" {
                    return None;
                }
                return parse_normalized_model(&stdout).ok();
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Builds a tightening constraint preferring a small non-zero integer value for `var`.
fn small_nonzero_constraint(var: &str, width: u32, signed: bool, upper: u64) -> Formula {
    let w = width.clamp(1, 64);
    let max_u = if w >= 64 {
        u128::from(upper)
    } else {
        u128::from(upper).min((1u128 << (w - 1)).saturating_sub(1).max(1))
    };
    let v = Term::var(var, Sort::BitVec(w));
    if signed && w >= 2 {
        let hi = Term::bv_lit(max_u, w);
        let lo_raw = (1u128 << w).wrapping_sub(max_u) & ((1u128 << w) - 1);
        let lo = Term::bv_lit(lo_raw, w);
        Formula::and(vec![
            Formula::BvSLe(Box::new(v.clone()), Box::new(hi)),
            Formula::BvSGe(Box::new(v.clone()), Box::new(lo)),
            Formula::Not(Box::new(Formula::Eq(
                Box::new(v),
                Box::new(Term::bv_lit(0, w)),
            ))),
        ])
    } else {
        let one = Term::bv_lit(1, w);
        let hi = Term::bv_lit(max_u.max(1), w);
        Formula::and(vec![
            Formula::BvUGe(Box::new(v.clone()), Box::new(one)),
            Formula::BvULe(Box::new(v), Box::new(hi)),
        ])
    }
}

/// Minimizes an SMT counterexample via bounded Z3 re-query tightening followed by
/// deterministic offline buffer-size clamping.
pub fn minimize_with_smt(
    hypotheses: &[Formula],
    goal: &Formula,
    initial_model: &NormalizedModel,
    func_name: &str,
    params: &[ParamSpec],
    config: &MinimizeConfig,
) -> Result<ConcreteModel, ReproError> {
    let mut best_norm = initial_model.clone();

    if config.enable_smt_requery && config.max_smt_queries > 0 && !params.is_empty() {
        // Identify ugly/oversized parameter and buffer-size bindings in deterministic order.
        let mut candidates: BTreeMap<String, (u32, bool, bool)> = BTreeMap::new();
        for param in params {
            let Some(val) = best_norm.bindings.get(&param.smt_var) else {
                continue;
            };
            if let NormalizedValue::BitVec { width, value } = val {
                match &param.ty {
                    ParamType::Int { .. } => {
                        let signed_huge = *width >= 16
                            && (*value > 1024
                                && (*width < 128 && *value < ((1u128 << *width) - 1024)));
                        if signed_huge || *value == 0 {
                            candidates.insert(param.smt_var.clone(), (*width, true, false));
                        }
                    }
                    ParamType::UInt { .. } => {
                        if *value > 1024 || *value == 0 {
                            candidates.insert(param.smt_var.clone(), (*width, false, false));
                        }
                    }
                    _ => {}
                }
            }
            let sz_key = format!("{}.size", param.smt_var);
            if let Some(NormalizedValue::BitVec { width, value }) = best_norm.bindings.get(&sz_key)
            {
                if *value > u128::from(config.max_buffer_size) || *value == 0 {
                    candidates.insert(sz_key, (*width, false, true));
                }
            }
        }

        let mut queries_used = 0usize;
        let mut accepted_constraints: Vec<Formula> = Vec::new();

        // Fast batch attempt: tighten all candidates simultaneously in 1 query.
        if !candidates.is_empty() && queries_used < config.max_smt_queries {
            let batch: Vec<Formula> = candidates
                .iter()
                .map(|(var, &(w, signed, is_sz))| {
                    let cap = if is_sz {
                        config.max_buffer_size.min(256)
                    } else {
                        256
                    };
                    small_nonzero_constraint(var, w, signed, cap)
                })
                .collect();
            queries_used += 1;
            if let Some(tight) =
                try_z3_tightened_query(hypotheses, &batch, goal, config.solver_timeout)
            {
                best_norm = tight;
                accepted_constraints = batch;
            }
        }

        // If batch was UNSAT, tighten individual candidates one-by-one within budget.
        if accepted_constraints.is_empty() {
            for (var, &(w, signed, is_sz)) in &candidates {
                if queries_used >= config.max_smt_queries {
                    break;
                }
                let cap = if is_sz { config.max_buffer_size } else { 256 };
                let c = small_nonzero_constraint(var, w, signed, cap);
                let mut trial = accepted_constraints.clone();
                trial.push(c.clone());
                queries_used += 1;
                if let Some(tight) =
                    try_z3_tightened_query(hypotheses, &trial, goal, config.solver_timeout)
                {
                    best_norm = tight;
                    accepted_constraints.push(c);
                }
            }
        }
    }

    let concrete = extract_concrete_model(&best_norm, func_name, params)?;
    Ok(minimize_model_offline(&concrete, config))
}
