//! End-to-end C-path verification orchestration (playbook T5).
//!
//! Parse -> lower to obligations -> two solvers -> concrete replay -> verdict.
//! Any parse/lowering failure is surfaced as `Unsupported`/`Error`, never
//! `Proved`.

use std::time::Duration;

use probare_core::ReplayResult as CoreReplay;
use probare_driver::{is_available, run_solver, Model, SolverAnswer, SolverConfig};
use probare_smt::{emit_get_value, emit_query};
use probare_verdict::{aggregate, combine_dual_solver, ErrorReason, Outcome};

use crate::error::{LlvmError, LlvmResult};
use crate::lower::{lower_function, LoweredFunction, Obligation};
use crate::parser::parse_module;
use crate::replay::replay_confirms;
use crate::REPLAY_ENGINE;

/// Default per-obligation per-solver timeout.
const SOLVER_TIMEOUT_SECS: u64 = 5;

/// Per-obligation verification result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmObligationReport {
    /// Canonical label.
    pub label: String,
    /// Obligation kind.
    pub kind: String,
    /// Combined outcome.
    pub outcome: Outcome,
    /// Z3 answer (debug string).
    pub z3_answer: String,
    /// cvc5 answer (debug string).
    pub cvc5_answer: String,
    /// Replay result (debug string).
    pub replay_result: String,
    /// Counter-model, if any solver reported Sat.
    pub model: Option<Model>,
}

/// Per-function verification result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmFunctionReport {
    /// Function name.
    pub name: String,
    /// Aggregate outcome.
    pub outcome: Outcome,
    /// Obligation results.
    pub obligations: Vec<LlvmObligationReport>,
}

/// Whole-module verification report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmVerificationReport {
    /// Function results.
    pub functions: Vec<LlvmFunctionReport>,
    /// Aggregate outcome.
    pub outcome: Outcome,
    /// Replay engine used (`concrete_ir_eval`).
    pub replay_engine: String,
}

/// Maps a frontend error to a top-level outcome.
fn error_to_outcome(e: &LlvmError) -> Outcome {
    match e {
        LlvmError::Unsupported { construct, .. } => Outcome::Unsupported {
            construct: construct.clone(),
            span: probare_core::Span::new(0, 0),
        },
        LlvmError::Parse { .. } | LlvmError::Lowering { .. } => {
            Outcome::Error(ErrorReason::Internal)
        }
        LlvmError::Internal { .. } => Outcome::Error(ErrorReason::Internal),
    }
}

/// Solves a single obligation against both solvers and combines the result.
fn solve_obligation(
    ob: &Obligation,
    timeout: Duration,
) -> (Outcome, String, String, String, Option<Model>) {
    let phase1 = emit_query(&ob.hypotheses, &ob.goal);

    let z3_cfg = SolverConfig::z3(timeout);
    let cvc5_cfg = SolverConfig::cvc5(timeout);

    let mut z3_ans = if is_available("z3") {
        run_solver(&z3_cfg, &phase1).unwrap_or(SolverAnswer::Crash)
    } else {
        SolverAnswer::Missing
    };
    let mut cvc5_ans = if is_available("cvc5") {
        run_solver(&cvc5_cfg, &phase1).unwrap_or(SolverAnswer::Crash)
    } else {
        SolverAnswer::Missing
    };

    // Phase 2: extract the counter-model from whichever solver answered Sat.
    if matches!(z3_ans, SolverAnswer::Sat(_)) || matches!(cvc5_ans, SolverAnswer::Sat(_)) {
        if let Some(gv) = emit_get_value(&ob.hypotheses, &ob.goal) {
            let phase2 = format!("{phase1}{gv}");
            if matches!(z3_ans, SolverAnswer::Sat(_)) && is_available("z3") {
                z3_ans = run_solver(&z3_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
            }
            if matches!(cvc5_ans, SolverAnswer::Sat(_)) && is_available("cvc5") {
                cvc5_ans = run_solver(&cvc5_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
            }
        }
    }

    let z3_core = z3_ans.to_core();
    let cvc5_core = cvc5_ans.to_core();

    // Replay the model (if any) with the concrete evaluator.
    let replay_answer = |ans: &SolverAnswer| -> CoreReplay {
        if let SolverAnswer::Sat(m) = ans {
            if replay_confirms(&ob.hypotheses, &ob.goal, m) {
                CoreReplay::Confirmed
            } else {
                CoreReplay::NotConfirmed
            }
        } else {
            CoreReplay::NotConfirmed
        }
    };
    let rep_z3 = replay_answer(&z3_ans);
    let rep_cvc5 = replay_answer(&cvc5_ans);

    let outcome = combine_dual_solver(&z3_core, &cvc5_core, Some(rep_z3), Some(rep_cvc5));

    let model = match (&z3_ans, &cvc5_ans) {
        (SolverAnswer::Sat(m), _) => Some(m.clone()),
        (_, SolverAnswer::Sat(m)) => Some(m.clone()),
        _ => None,
    };

    let display_replay = match (rep_z3, rep_cvc5) {
        (CoreReplay::Confirmed, _) | (_, CoreReplay::Confirmed) => "confirmed",
        _ => "not_reproduced",
    };

    (
        outcome,
        format!("{:?}", z3_ans).to_lowercase(),
        format!("{:?}", cvc5_ans).to_lowercase(),
        display_replay.to_string(),
        model,
    )
}

/// Verifies one lowered function.
fn verify_lowered(func: &LoweredFunction, timeout: Duration) -> LlvmFunctionReport {
    let mut ob_reports = Vec::new();
    let mut outcomes = Vec::new();

    for ob in &func.obligations {
        let (outcome, z3, cvc5, replay, model) = solve_obligation(ob, timeout);
        outcomes.push(outcome.clone());
        ob_reports.push(LlvmObligationReport {
            label: ob.label.clone(),
            kind: ob.kind.clone(),
            outcome,
            z3_answer: z3,
            cvc5_answer: cvc5,
            replay_result: replay,
            model,
        });
    }

    let outcome = if func.obligations.is_empty() {
        Outcome::Unknown(probare_verdict::UnknownReason::NoObligations)
    } else {
        aggregate(&outcomes)
    };

    LlvmFunctionReport {
        name: func.name.clone(),
        outcome,
        obligations: ob_reports,
    }
}

/// Verifies a whole `.ll` module from source text.
///
/// Never returns `Err` for a parse/lowering failure; those are surfaced as the
/// report's aggregate outcome (`Unsupported`/`Error`), which maps to a
/// non-`Proved` exit code. Each function is lowered and verified independently;
/// a function that is unsupported does not stop the others.
pub fn verify_module(source: &str) -> LlvmVerificationReport {
    let timeout = Duration::from_secs(SOLVER_TIMEOUT_SECS);
    let module = match parse_module(source) {
        Ok(m) => m,
        Err(e) => {
            return LlvmVerificationReport {
                functions: Vec::new(),
                outcome: error_to_outcome(&e),
                replay_engine: REPLAY_ENGINE.to_string(),
            }
        }
    };

    let mut func_reports = Vec::new();
    let mut fn_outcomes = Vec::new();
    for func in &module.functions {
        let fr = match lower_function(func, &module) {
            Ok(lowered) => verify_lowered(&lowered, timeout),
            Err(e) => LlvmFunctionReport {
                name: func.name.clone(),
                outcome: error_to_outcome(&e),
                obligations: Vec::new(),
            },
        };
        fn_outcomes.push(fr.outcome.clone());
        func_reports.push(fr);
    }

    let outcome = if func_reports.is_empty() {
        Outcome::Unknown(probare_verdict::UnknownReason::NoObligations)
    } else {
        aggregate(&fn_outcomes)
    };

    LlvmVerificationReport {
        functions: func_reports,
        outcome,
        replay_engine: REPLAY_ENGINE.to_string(),
    }
}

/// Alias kept for the public API: verify an `.ll` source string.
pub fn verify_ll(source: &str) -> LlvmVerificationReport {
    verify_module(source)
}

/// Result alias re-export for callers that want the `Result` form.
pub type LlvmResult2<T> = LlvmResult<T>;
