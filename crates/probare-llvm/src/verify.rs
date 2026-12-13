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
use crate::lower::{LoweredFunction, Obligation};
use crate::parser::parse_module;
use crate::replay::replay_confirms;
use crate::unroll::has_loop;
use crate::REPLAY_ENGINE;

/// Default per-obligation per-solver timeout.
const SOLVER_TIMEOUT_SECS: u64 = 60;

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
    /// Optional `!dbg` metadata ID for the originating instruction.
    pub dbg_id: Option<u64>,
    /// Optional source line number resolved from `!DILocation` metadata.
    pub source_line: Option<u32>,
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
    /// The unwind bound used, if the function contains a loop (T7).
    pub unwind_bound: Option<u64>,
    /// Recommended K value from static pre-pass analysis (if looped).
    pub recommended_k: Option<u64>,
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
    /// The unwind bound `K` this run used (T7).
    pub unwind_bound: u64,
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

/// Solves a single obligation via synchronous dual-solver consensus (`Z3` + `cvc5`)
/// with concrete Logic-IR counter-model replay.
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
        (SolverAnswer::Sat(m), _) | (_, SolverAnswer::Sat(m)) => Some(m.clone()),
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

/// Crate-internal entry point running dual-solver + concrete replay on a [`LoweredFunction`].
pub(crate) fn verify_lowered_pub(
    func: &LoweredFunction,
    timeout: Duration,
    unwind_bound: Option<u64>,
) -> LlvmFunctionReport {
    verify_lowered(func, timeout, unwind_bound)
}

/// Verifies one lowered function.
fn verify_lowered(
    func: &LoweredFunction,
    timeout: Duration,
    unwind_bound: Option<u64>,
) -> LlvmFunctionReport {
    let mut ob_reports = Vec::new();
    let mut outcomes = Vec::new();

    for ob in &func.obligations {
        if ob.kind == "DynamicOffsetUnknown" {
            let unk = Outcome::Unknown(probare_verdict::UnknownReason::SolverUnknown);
            outcomes.push(unk.clone());
            ob_reports.push(LlvmObligationReport {
                label: ob.label.clone(),
                kind: ob.kind.clone(),
                outcome: unk,
                z3_answer: "unknown".to_string(),
                cvc5_answer: "unknown".to_string(),
                replay_result: "not_applicable".to_string(),
                model: None,
                dbg_id: ob.dbg_id,
                source_line: ob.source_line,
            });
            continue;
        }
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
            dbg_id: ob.dbg_id,
            source_line: ob.source_line,
        });
    }

    // Verdict combination with the loop unwinding rule (T7):
    //  1. any non-Unwind obligation refuted -> that verdict (a real bug).
    //  2. the Unwind obligation not proved -> Unknown(bound_insufficient).
    //  3. otherwise aggregate normally (Proved only if all proved).
    let outcome = if func.obligations.is_empty() {
        Outcome::Unknown(probare_verdict::UnknownReason::NoObligations)
    } else {
        // (1) any non-Unwind refuted takes precedence.
        let mut refuted: Option<Outcome> = None;
        for ob in &ob_reports {
            if ob.kind != "Unwind"
                && matches!(
                    ob.outcome,
                    Outcome::RefutedConfirmed { .. } | Outcome::Refuted
                )
            {
                refuted = Some(ob.outcome.clone());
                break;
            }
        }
        if let Some(r) = refuted {
            r
        } else {
            // (2) Unwind not proved -> bound insufficient (never reported as a bug).
            let unwind_ok = ob_reports
                .iter()
                .all(|ob| ob.kind != "Unwind" || ob.outcome.is_proved());
            if !unwind_ok {
                Outcome::Unknown(probare_verdict::UnknownReason::BoundInsufficient)
            } else {
                // (3) aggregate normally.
                aggregate(&outcomes)
            }
        }
    };

    LlvmFunctionReport {
        name: func.name.clone(),
        outcome,
        obligations: ob_reports,
        unwind_bound,
        recommended_k: None,
    }
}

/// Counts extra CFG merge fan-in edges (`sum(max(0, in_degree - 1))`), i.e. acyclic
/// diamond complexity, so functions with exponential path fanout route to linear-space
/// $\Theta(|V|+|E|)$ Tseitin lowering before hitting CWE-770 OOM.
pub(crate) fn count_cfg_merge_blocks(func: &crate::ir::Function) -> usize {
    let mut indeg: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(func.blocks.len());
    for b in &func.blocks {
        if let Some(last) = b.insts.last() {
            match last {
                crate::ir::Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    *indeg.entry(true_label.as_str()).or_insert(0) += 1;
                    *indeg.entry(false_label.as_str()).or_insert(0) += 1;
                }
                crate::ir::Inst::BrUncond { dest } => {
                    *indeg.entry(dest.as_str()).or_insert(0) += 1;
                }
                _ => {}
            }
        }
    }
    indeg.values().map(|&d| d.saturating_sub(1)).sum()
}

/// Default unwind bound (playbook T7, D8).
pub const DEFAULT_UNWIND_BOUND: u64 = 8;

/// Maximum permitted unwind bound (playbook T7: `max 64`).
pub const MAX_UNWIND_BOUND: u64 = 64;

/// Verifies a whole `.ll` module via synchronous dual-solver consensus (`Z3` + `cvc5`).
///
/// Any unsupported solver backend or unbounded mode fails closed with `Outcome::Unsupported`
/// (never `Outcome::Proved`).
pub fn verify_module_with_options(
    source: &str,
    k: u64,
    solver: Option<&str>,
    unbounded: bool,
) -> LlvmVerificationReport {
    if unbounded {
        return LlvmVerificationReport {
            functions: Vec::new(),
            outcome: Outcome::Unsupported {
                construct: "unbounded_chc".to_string(),
                span: probare_core::Span::new(0, 0),
            },
            replay_engine: REPLAY_ENGINE.to_string(),
            unwind_bound: k,
        };
    }
    if let Some(s) = solver {
        if !s.eq_ignore_ascii_case("dual") {
            return LlvmVerificationReport {
                functions: Vec::new(),
                outcome: Outcome::Unsupported {
                    construct: format!("solver:{s}"),
                    span: probare_core::Span::new(0, 0),
                },
                replay_engine: REPLAY_ENGINE.to_string(),
                unwind_bound: k,
            };
        }
    }

    let timeout = Duration::from_secs(SOLVER_TIMEOUT_SECS);
    let module = match parse_module(source) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("  [DIAGNOSTIC] LLVM parse error: {e}");
            return LlvmVerificationReport {
                functions: Vec::new(),
                outcome: error_to_outcome(&e),
                replay_engine: REPLAY_ENGINE.to_string(),
                unwind_bound: k,
            };
        }
    };

    let summaries = crate::summary::compute_summaries(&module);
    let mut func_reports = Vec::new();
    let mut fn_outcomes = Vec::new();
    for func in &module.functions {
        let looped = has_loop(func);
        let rec_k = if looped {
            crate::loop_estimator::estimate_function_loop_bounds(func)
                .map(|est| est.recommended_k(k))
        } else {
            None
        };

        // Symbolic Loop Acceleration + Bounded Unrolling Fallback (Primitive 2 + T7)
        let unrolled = match crate::accelerate::accelerate_or_unroll_function(func, k) {
            Ok(f) => f,
            Err(e) => {
                let fr = LlvmFunctionReport {
                    name: func.name.clone(),
                    outcome: error_to_outcome(&e),
                    obligations: Vec::new(),
                    unwind_bound: if looped { Some(k) } else { None },
                    recommended_k: rec_k,
                };
                fn_outcomes.push(fr.outcome.clone());
                func_reports.push(fr);
                continue;
            }
        };

        if unrolled.blocks.len() >= crate::summary::SUMMARY_BLOCK_THRESHOLD
            || count_cfg_merge_blocks(&unrolled) >= 4
        {
            let mut fr = match crate::block_lower::lower_function_blocks(&unrolled, &module) {
                Ok(bcfg) => {
                    let tdefs: Vec<probare_ir::Formula> = bcfg
                        .tseitin_defs
                        .iter()
                        .map(crate::block_lower::TseitinDef::to_formula)
                        .collect();
                    let mut obs = Vec::new();
                    for lb in bcfg.blocks {
                        let blk_name = lb.name;
                        let blk_has_unwind = lb.has_unwind;
                        let blk_exit_pc = lb.exit_pc;
                        for mut ob in lb.obligations {
                            let mut full_hyps = tdefs.clone();
                            full_hyps.extend(ob.hypotheses);
                            ob.hypotheses = full_hyps;
                            obs.push(ob);
                        }
                        if blk_has_unwind {
                            let mut full_hyps = tdefs.clone();
                            if blk_exit_pc != probare_ir::Formula::True {
                                full_hyps.push(blk_exit_pc);
                            }
                            obs.push(Obligation {
                                label: crate::labels::obligation_label(
                                    &func.name, &blk_name, "unwind", "Unwind",
                                ),
                                kind: "Unwind".to_string(),
                                hypotheses: full_hyps,
                                goal: probare_ir::Formula::False,
                                dbg_id: None,
                                source_line: None,
                            });
                        }
                    }
                    let lf = LoweredFunction {
                        name: func.name.clone(),
                        params: bcfg.params,
                        obligations: obs,
                    };
                    verify_lowered(&lf, timeout, if looped { Some(k) } else { None })
                }
                Err(e) => LlvmFunctionReport {
                    name: func.name.clone(),
                    outcome: error_to_outcome(&e),
                    obligations: Vec::new(),
                    unwind_bound: if looped { Some(k) } else { None },
                    recommended_k: rec_k,
                },
            };
            fr.recommended_k = rec_k;
            fn_outcomes.push(fr.outcome.clone());
            func_reports.push(fr);
            continue;
        }

        let mut fr =
            match crate::lower::lower_function_with_summaries(&unrolled, &module, &summaries) {
                Ok(lowered) => {
                    verify_lowered(&lowered, timeout, if looped { Some(k) } else { None })
                }
                Err(e) => {
                    eprintln!("  [DIAGNOSTIC] lower_function error: {e}");
                    LlvmFunctionReport {
                        name: func.name.clone(),
                        outcome: error_to_outcome(&e),
                        obligations: Vec::new(),
                        unwind_bound: if looped { Some(k) } else { None },
                        recommended_k: rec_k,
                    }
                }
            };
        fr.recommended_k = rec_k;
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
        unwind_bound: k,
    }
}

/// Verifies a whole `.ll` module with the given unwind bound `k` and optional solver backend.
pub fn verify_module_with_solver(
    source: &str,
    k: u64,
    solver: Option<&str>,
) -> LlvmVerificationReport {
    verify_module_with_options(source, k, solver, false)
}

/// Verifies a whole `.ll` module with the given unwind bound `k`.
pub fn verify_module_with_bound(source: &str, k: u64) -> LlvmVerificationReport {
    verify_module_with_solver(source, k, None)
}

/// Alias kept for the public API: verify an `.ll` source string.
pub fn verify_ll(source: &str) -> LlvmVerificationReport {
    verify_module_with_bound(source, DEFAULT_UNWIND_BOUND)
}

/// Result alias re-export for callers that want the `Result` form.
pub type LlvmResult2<T> = LlvmResult<T>;

#[cfg(test)]
mod tests {
    use super::*;
    use probare_verdict::UnknownReason;

    #[test]
    fn malformed_llvm_ir_fails_closed_as_error() {
        let malformed_cases = [
            // Unterminated function body
            "define i32 @broken(i32 %x) {\n  %r = add nsw i32 %x, 1\n",
            // Malformed parameter missing SSA name
            "define i32 @broken(i32 ) {\n  ret i32 0\n}\n",
            // Truncated arithmetic instruction missing operands
            "define i32 @broken() {\n  %r = add i32\n  ret i32 0\n}\n",
        ];
        for src in malformed_cases {
            let report = verify_module_with_bound(src, DEFAULT_UNWIND_BOUND);
            assert!(
                !report.outcome.is_proved(),
                "malformed IR must never prove: {report:#?}"
            );
            assert!(
                matches!(report.outcome, Outcome::Error(ErrorReason::Internal)),
                "malformed IR must fail closed with Outcome::Error(Internal), got: {report:#?}"
            );
        }
    }

    #[test]
    fn empty_module_and_unsupported_options_fail_closed() {
        for empty in ["", "; comment only\n"] {
            let report = verify_module_with_bound(empty, DEFAULT_UNWIND_BOUND);
            assert!(!report.outcome.is_proved());
            assert_eq!(
                report.outcome,
                Outcome::Unknown(UnknownReason::NoObligations)
            );
        }

        let valid = "define i32 @f(i32 %a) {\n  %r = add nsw i32 %a, 1\n  ret i32 %r\n}\n";
        for bad_solver in ["z3", "cvc5", "pantheon", "omni"] {
            let report = verify_module_with_solver(valid, DEFAULT_UNWIND_BOUND, Some(bad_solver));
            assert!(!report.outcome.is_proved());
            assert!(
                matches!(report.outcome, Outcome::Unsupported { .. }),
                "unsupported solver '{bad_solver}' must fail closed: {report:#?}"
            );
        }

        let unbounded_rep = verify_module_with_options(valid, DEFAULT_UNWIND_BOUND, None, true);
        assert!(!unbounded_rep.outcome.is_proved());
        assert!(
            matches!(unbounded_rep.outcome, Outcome::Unsupported { .. }),
            "unbounded option must fail closed: {unbounded_rep:#?}"
        );
    }
}
