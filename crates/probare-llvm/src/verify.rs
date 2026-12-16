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

use crate::assumptions::{resolve_function_assumptions, VerifyOptions};
use crate::error::{LlvmError, LlvmResult};
use crate::lower::{LoweredFunction, Obligation};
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

/// Runs both Z3 and cvc5 concurrently via `std::thread::scope` for one SMT-LIB 2 query.
fn run_solvers_parallel(
    z3_cfg: &SolverConfig,
    cvc5_cfg: &SolverConfig,
    smt: &str,
    run_z3: bool,
    run_cvc5: bool,
) -> (SolverAnswer, SolverAnswer) {
    std::thread::scope(|s| {
        let z3_h = s.spawn(|| {
            if run_z3 {
                run_solver(z3_cfg, smt).unwrap_or(SolverAnswer::Crash)
            } else {
                SolverAnswer::Missing
            }
        });
        let cvc5_h = s.spawn(|| {
            if run_cvc5 {
                run_solver(cvc5_cfg, smt).unwrap_or(SolverAnswer::Crash)
            } else {
                SolverAnswer::Missing
            }
        });
        (
            z3_h.join().unwrap_or(SolverAnswer::Crash),
            cvc5_h.join().unwrap_or(SolverAnswer::Crash),
        )
    })
}

type SolveResult = (Outcome, String, String, String, Option<Model>);

fn fold_ground_true_goal(ob: &Obligation) -> Option<Obligation> {
    let mut vars = std::collections::HashSet::new();
    ob.goal.free_vars(&mut vars);
    if !vars.is_empty() {
        return None;
    }
    let env = std::collections::HashMap::new();
    if probare_ir::eval::eval_formula(&ob.goal, &env).ok() == Some(true) {
        return Some(Obligation {
            label: ob.label.clone(),
            kind: ob.kind.clone(),
            hypotheses: Vec::new(),
            goal: probare_ir::Formula::True,
            dbg_id: ob.dbg_id,
            source_line: ob.source_line,
        });
    }
    None
}

/// Attempts a fast dual-solver proof on a sound bounded local slice (`<= 4` CFG hops,
/// `<= 120` Tseitin defs). Returns `Some(SolveResult)` ONLY when both Z3 and cvc5 prove UNSAT;
/// otherwise returns `None` so verification falls through cleanly to the full cone-of-influence slice.
fn try_prove_local_prefix(
    ob: &Obligation,
    slicer: &crate::block_lower::TseitinSlicer<'_>,
    timeout: Duration,
    cache: &std::sync::Mutex<std::collections::HashMap<String, SolveResult>>,
) -> Option<SolveResult> {
    if ob.kind == "Unwind"
        || slicer.def_count() < 150
        || !is_available("z3")
        || !is_available("cvc5")
    {
        return None;
    }
    let local_ob = slicer.materialize_local_prefix(ob, 4, 120);
    let smt = emit_query(&local_ob.hypotheses, &local_ob.goal);
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&smt) {
            if hit.0.is_proved() {
                return Some(hit.clone());
            }
        }
    }
    let local_timeout = timeout.min(Duration::from_secs(10));
    let z3_cfg = SolverConfig::z3(local_timeout);
    let z3_ans = run_solver(&z3_cfg, &smt).unwrap_or(SolverAnswer::Crash);
    if !matches!(z3_ans, SolverAnswer::Unsat) {
        return None;
    }
    let cvc5_cfg = SolverConfig::cvc5(local_timeout);
    let cvc5_ans = run_solver(&cvc5_cfg, &smt).unwrap_or(SolverAnswer::Crash);
    if !matches!(cvc5_ans, SolverAnswer::Unsat) {
        return None;
    }
    let outcome = combine_dual_solver(&z3_ans.to_core(), &cvc5_ans.to_core(), None, None);
    if !outcome.is_proved() {
        return None;
    }
    let res = (
        outcome,
        format!("{:?}", z3_ans).to_lowercase(),
        format!("{:?}", cvc5_ans).to_lowercase(),
        "not_reproduced".to_string(),
        None,
    );
    if let Ok(mut guard) = cache.lock() {
        guard.insert(smt, res.clone());
    }
    Some(res)
}

/// Solves a single obligation via dual-solver consensus (`Z3` + `cvc5`)
/// with concrete Logic-IR counter-model replay.
fn solve_obligation(
    ob: &Obligation,
    timeout: Duration,
    cache: Option<&std::sync::Mutex<std::collections::HashMap<String, SolveResult>>>,
) -> SolveResult {
    let phase1 = emit_query(&ob.hypotheses, &ob.goal);
    if let Some(c) = cache {
        if let Ok(guard) = c.lock() {
            if let Some(hit) = guard.get(&phase1) {
                return hit.clone();
            }
        }
    }

    let t0 = std::time::Instant::now();
    let z3_cfg = SolverConfig::z3(timeout);
    let cvc5_cfg = SolverConfig::cvc5(timeout);
    let has_z3 = is_available("z3");
    let has_cvc5 = is_available("cvc5");

    // `Unwind` obligations only gate `unwind_ok` (`Proved` requires Z3=UNSAT && cvc5=UNSAT,
    // and any non-UNSAT outcome normalizes to `Unknown(BoundInsufficient)`). Running Z3 first
    // when available avoids spawning multi-minute `cvc5` queries on obviously satisfiable
    // unroll paths, while still requiring full dual-solver UNSAT consensus when Z3 says UNSAT.
    let (mut z3_ans, mut cvc5_ans) = if ob.kind == "Unwind" && has_z3 {
        let z = run_solver(&z3_cfg, &phase1).unwrap_or(SolverAnswer::Crash);
        if matches!(z, SolverAnswer::Unsat) {
            let c = if has_cvc5 {
                run_solver(&cvc5_cfg, &phase1).unwrap_or(SolverAnswer::Crash)
            } else {
                SolverAnswer::Missing
            };
            (z, c)
        } else {
            return (
                Outcome::Unknown(probare_verdict::UnknownReason::BoundInsufficient),
                format!("{:?}", z).to_lowercase(),
                "skipped_z3_non_unsat".to_string(),
                "not_applicable".to_string(),
                None,
            );
        }
    } else {
        run_solvers_parallel(&z3_cfg, &cvc5_cfg, &phase1, has_z3, has_cvc5)
    };
    let dt1 = t0.elapsed();
    if std::env::var_os("PROBARE_TRACE").is_some() && dt1.as_secs() >= 2 {
        let logic_line = phase1.lines().next().unwrap_or("");
        eprintln!(
            "[TRACE-SLOW] ob={} kind={} {} bytes={} dt={:?} z3={:?} cvc5={:?}",
            ob.label,
            ob.kind,
            logic_line,
            phase1.len(),
            dt1,
            z3_ans.to_core(),
            cvc5_ans.to_core()
        );
        if std::env::var_os("PROBARE_DUMP_SLOW").is_some() {
            let safe = ob.label.replace([':', '/', '@'], "_");
            let _ = std::fs::write(format!("/tmp/slow_{safe}.smt2"), &phase1);
        }
    }

    // Phase 2: extract the counter-model from whichever solver answered Sat.
    // Query Z3 first when it answered Sat; if concrete replay already confirms Z3's
    // counter-model, skip re-running a second Phase 2 query on cvc5.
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
    let mut rep_z3 = CoreReplay::NotConfirmed;
    let mut rep_cvc5 = CoreReplay::NotConfirmed;
    if matches!(z3_ans, SolverAnswer::Sat(_)) || matches!(cvc5_ans, SolverAnswer::Sat(_)) {
        if let Some(gv) = emit_get_value(&ob.hypotheses, &ob.goal) {
            let phase2 = format!("{phase1}{gv}");
            let z3_sat = matches!(z3_ans, SolverAnswer::Sat(_)) && has_z3;
            let cvc5_sat = matches!(cvc5_ans, SolverAnswer::Sat(_)) && has_cvc5;
            if z3_sat {
                z3_ans = run_solver(&z3_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
                rep_z3 = replay_answer(&z3_ans);
            }
            if cvc5_sat && rep_z3 != CoreReplay::Confirmed {
                cvc5_ans = run_solver(&cvc5_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
                rep_cvc5 = replay_answer(&cvc5_ans);
            }
        } else {
            // Closed formula with zero free variables: run concrete replay directly
            // against Phase 1's empty model instead of leaving replay NotConfirmed.
            if matches!(z3_ans, SolverAnswer::Sat(_)) {
                rep_z3 = replay_answer(&z3_ans);
            }
            if matches!(cvc5_ans, SolverAnswer::Sat(_)) && rep_z3 != CoreReplay::Confirmed {
                rep_cvc5 = replay_answer(&cvc5_ans);
            }
        }
    }

    let z3_core = z3_ans.to_core();
    let cvc5_core = cvc5_ans.to_core();

    let outcome = combine_dual_solver(&z3_core, &cvc5_core, Some(rep_z3), Some(rep_cvc5));

    let model = match (&z3_ans, &cvc5_ans) {
        (SolverAnswer::Sat(m), _) | (_, SolverAnswer::Sat(m)) => Some(m.clone()),
        _ => None,
    };

    let display_replay = match (rep_z3, rep_cvc5) {
        (CoreReplay::Confirmed, _) | (_, CoreReplay::Confirmed) => "confirmed",
        _ => "not_reproduced",
    };

    let res = (
        outcome,
        format!("{:?}", z3_ans).to_lowercase(),
        format!("{:?}", cvc5_ans).to_lowercase(),
        display_replay.to_string(),
        model,
    );
    if let Some(c) = cache {
        if res.0.is_proved() || matches!(res.0, Outcome::Refuted | Outcome::RefutedConfirmed { .. })
        {
            if let Ok(mut guard) = c.lock() {
                guard.insert(phase1, res.clone());
            }
        }
    }
    res
}

/// Crate-internal entry point running dual-solver + concrete replay on a [`LoweredFunction`].
pub(crate) fn verify_lowered_pub(
    func: &LoweredFunction,
    timeout: Duration,
    unwind_bound: Option<u64>,
) -> LlvmFunctionReport {
    verify_lowered(func, None, timeout, unwind_bound)
}

fn strip_unroll_dot_digits(s: &str) -> &str {
    let mut cur = s;
    while let Some(pos) = cur.rfind('.') {
        let suffix = &cur[pos + 1..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            cur = &cur[..pos];
        } else {
            break;
        }
    }
    cur
}

fn unroll_stem_key(label: &str, kind: &str) -> Option<String> {
    let mut parts = label.split(':');
    let fn_name = parts.next()?;
    let blk = parts.next()?;
    let instr = parts.next()?;
    Some(format!(
        "{fn_name}:{}:{}:{kind}",
        strip_unroll_dot_digits(blk),
        strip_unroll_dot_digits(instr)
    ))
}

/// Verifies one lowered function, optionally materializing per-obligation cone-of-influence
/// slices via [`crate::block_lower::TseitinSlicer`] on demand.
fn verify_lowered(
    func: &LoweredFunction,
    slicer: Option<&crate::block_lower::TseitinSlicer<'_>>,
    timeout: Duration,
    unwind_bound: Option<u64>,
) -> LlvmFunctionReport {
    let n = func.obligations.len();
    // Group unrolled siblings (`Stem`) and `Unwind` checks into deterministic sequential
    // units while dispatching independent groups across worker threads, preventing
    // non-deterministic early-skip differences between runs.
    enum WorkUnit {
        Unwind(Vec<usize>),
        Stem(Vec<usize>),
        Single(usize),
    }
    let mut unwind_indices = Vec::new();
    let mut stem_groups: std::collections::BTreeMap<String, Vec<usize>> =
        std::collections::BTreeMap::new();
    let mut units: Vec<WorkUnit> = Vec::new();
    for (idx, ob) in func.obligations.iter().enumerate() {
        if ob.kind == "Unwind" {
            unwind_indices.push(idx);
        } else if ob.kind == "DynamicOffsetUnknown" || ob.kind == "IndirectCallAliasUnknown" {
            units.push(WorkUnit::Single(idx));
        } else if let Some(k) = unroll_stem_key(&ob.label, &ob.kind) {
            stem_groups.entry(k).or_default().push(idx);
        } else {
            units.push(WorkUnit::Single(idx));
        }
    }
    if !unwind_indices.is_empty() {
        units.push(WorkUnit::Unwind(unwind_indices));
    }
    for (_, idxs) in stem_groups {
        if idxs.len() == 1 {
            units.push(WorkUnit::Single(idxs[0]));
        } else {
            units.push(WorkUnit::Stem(idxs));
        }
    }

    let num_units = units.len();
    let default_workers =
        std::thread::available_parallelism().map_or(2, |p| (p.get() / 2).clamp(2, 4));
    let workers = std::env::var("PROBARE_JOBS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(default_workers)
        .clamp(1, 8)
        .min(num_units.max(1));

    let cursor = std::sync::atomic::AtomicUsize::new(0);
    let slots: std::sync::Mutex<Vec<Option<(Outcome, LlvmObligationReport)>>> =
        std::sync::Mutex::new(vec![None; n]);
    let query_cache: std::sync::Mutex<std::collections::HashMap<String, SolveResult>> =
        std::sync::Mutex::new(std::collections::HashMap::new());

    let skipped_report =
        |ob: &Obligation, outcome: Outcome, reason: &str| -> (Outcome, LlvmObligationReport) {
            let rep = LlvmObligationReport {
                label: ob.label.clone(),
                kind: ob.kind.clone(),
                outcome: outcome.clone(),
                z3_answer: reason.to_string(),
                cvc5_answer: reason.to_string(),
                replay_result: "not_applicable".to_string(),
                model: None,
                dbg_id: ob.dbg_id,
                source_line: ob.source_line,
            };
            (outcome, rep)
        };

    let eval_single = |ob: &Obligation| -> (Outcome, LlvmObligationReport) {
        if ob.kind == "DynamicOffsetUnknown" || ob.kind == "IndirectCallAliasUnknown" {
            return skipped_report(
                ob,
                Outcome::Unknown(probare_verdict::UnknownReason::SolverUnknown),
                "unknown",
            );
        }
        let (outcome, z3, cvc5, replay, model) = if let Some(folded_ob) = fold_ground_true_goal(ob)
        {
            solve_obligation(&folded_ob, timeout, Some(&query_cache))
        } else if let Some(res) =
            slicer.and_then(|sl| try_prove_local_prefix(ob, sl, timeout, &query_cache))
        {
            res
        } else {
            let sliced_ob;
            let target_ob = if let Some(sl) = slicer {
                sliced_ob = sl.materialize_obligation(ob);
                &sliced_ob
            } else {
                ob
            };
            solve_obligation(target_ob, timeout, Some(&query_cache))
        };
        let rep = LlvmObligationReport {
            label: ob.label.clone(),
            kind: ob.kind.clone(),
            outcome: outcome.clone(),
            z3_answer: z3,
            cvc5_answer: cvc5,
            replay_result: replay,
            model,
            dbg_id: ob.dbg_id,
            source_line: ob.source_line,
        };
        (outcome, rep)
    };

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let u_idx = cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if u_idx >= num_units {
                    break;
                }
                let mut results: Vec<(usize, (Outcome, LlvmObligationReport))> = Vec::new();
                match &units[u_idx] {
                    WorkUnit::Single(idx) => {
                        results.push((*idx, eval_single(&func.obligations[*idx])));
                    }
                    WorkUnit::Unwind(idxs) => {
                        let mut failed = false;
                        for &idx in idxs {
                            let ob = &func.obligations[idx];
                            if failed {
                                results.push((
                                    idx,
                                    skipped_report(
                                        ob,
                                        Outcome::Unknown(
                                            probare_verdict::UnknownReason::BoundInsufficient,
                                        ),
                                        "skipped_prior_unwind",
                                    ),
                                ));
                            } else {
                                let item = eval_single(ob);
                                if !item.0.is_proved() {
                                    failed = true;
                                }
                                results.push((idx, item));
                            }
                        }
                    }
                    WorkUnit::Stem(idxs) => {
                        let mut refuted = false;
                        for &idx in idxs {
                            let ob = &func.obligations[idx];
                            if refuted {
                                results.push((
                                    idx,
                                    skipped_report(
                                        ob,
                                        Outcome::Unknown(
                                            probare_verdict::UnknownReason::SolverUnknown,
                                        ),
                                        "skipped_prior_stem_refuted",
                                    ),
                                ));
                            } else {
                                let item = eval_single(ob);
                                if matches!(
                                    item.0,
                                    Outcome::Refuted | Outcome::RefutedConfirmed { .. }
                                ) {
                                    refuted = true;
                                }
                                results.push((idx, item));
                            }
                        }
                    }
                }
                if let Ok(mut guard) = slots.lock() {
                    for (idx, item) in results {
                        guard[idx] = Some(item);
                    }
                }
            });
        }
    });

    let mut ob_reports = Vec::with_capacity(n);
    let mut outcomes = Vec::with_capacity(n);
    if let Ok(mut guard) = slots.into_inner() {
        for slot in guard.drain(..).flatten() {
            outcomes.push(slot.0);
            ob_reports.push(slot.1);
        }
    }

    // Verdict combination with the loop unwinding rule (T7) and unmodeled construct fence:
    //  1. any non-Unwind obligation refuted -> that verdict (a real bug).
    //  2. any unmodeled lowering reason forbids `Proved` and preserves higher-rank errors
    //     (`SolverDisagreement`/`Error`) before reporting `Unsupported`.
    //  3. if obligations are empty and fully modeled -> `Unknown(NoObligations)`.
    //  4. the Unwind obligation not proved -> `Unknown(BoundInsufficient)`.
    //  5. otherwise aggregate normally (Proved only if all proved).
    let unmodeled_outcome = (!func.unmodeled_reasons.is_empty()).then(|| Outcome::Unsupported {
        construct: func.unmodeled_reasons.join(", "),
        span: probare_core::Span::new(0, 0),
    });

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

    let outcome = if let Some(r) = refuted {
        r
    } else if let Some(unmod) = unmodeled_outcome {
        let mut with_unmod: Vec<Outcome> = ob_reports
            .iter()
            .map(|ob| {
                if ob.kind == "Unwind" && !ob.outcome.is_proved() {
                    Outcome::Unknown(probare_verdict::UnknownReason::BoundInsufficient)
                } else {
                    ob.outcome.clone()
                }
            })
            .collect();
        with_unmod.push(unmod);
        aggregate(&with_unmod)
    } else if func.obligations.is_empty() {
        Outcome::Unknown(probare_verdict::UnknownReason::NoObligations)
    } else {
        // Unwind not proved -> bound insufficient (never reported as a bug).
        let unwind_ok = ob_reports
            .iter()
            .all(|ob| ob.kind != "Unwind" || ob.outcome.is_proved());
        if !unwind_ok {
            Outcome::Unknown(probare_verdict::UnknownReason::BoundInsufficient)
        } else {
            aggregate(&outcomes)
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

/// Verifies an `.ll` module via synchronous dual-solver consensus (`Z3` + `cvc5`)
/// using structured [`VerifyOptions`] (`--func`, `--max-size`, `--assume`).
pub fn verify_module_with_config(source: &str, opts: &VerifyOptions) -> LlvmVerificationReport {
    let k = opts.unwind_bound;
    if opts.unbounded {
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
    if let Some(ref s) = opts.solver {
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

    let trace = std::env::var_os("PROBARE_TRACE").is_some();
    let t_start = std::time::Instant::now();
    let timeout_secs = std::env::var("PROBARE_SOLVER_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(SOLVER_TIMEOUT_SECS);
    let timeout = Duration::from_secs(timeout_secs);
    let module = match crate::parser::parse_module_for_funcs(source, opts.funcs.as_deref()) {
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
    if trace {
        eprintln!(
            "[TRACE] parse_module done in {:?} (fns={})",
            t_start.elapsed(),
            module.functions.len()
        );
    }

    let summaries = crate::summary::compute_summaries(&module);
    if trace {
        eprintln!("[TRACE] compute_summaries done at {:?}", t_start.elapsed());
    }
    let caller_bounds = crate::summary::compute_caller_bounds(&module);
    if trace {
        eprintln!(
            "[TRACE] compute_caller_bounds done at {:?} (callees={})",
            t_start.elapsed(),
            caller_bounds.len()
        );
    }
    let mut func_reports = Vec::new();
    let mut fn_outcomes = Vec::new();
    for func in &module.functions {
        if let Some(ref allow) = opts.funcs {
            if !allow.iter().any(|n| n == &func.name) {
                continue;
            }
        }
        if trace {
            eprintln!(
                "[TRACE] start fn={} blocks={} at {:?}",
                func.name,
                func.blocks.len(),
                t_start.elapsed()
            );
        }
        let mut eff_assumps = resolve_function_assumptions(
            &func.name,
            &func.assumptions,
            &opts.assumptions,
            caller_bounds.get(&func.name),
            opts.max_size,
        );
        if opts.assume_dwarf_sizes {
            for (pidx, (pname, pty)) in func.params.iter().enumerate() {
                if *pty == crate::ir::Type::Ptr {
                    if let Some(sz) = module
                        .debug_info
                        .get_param_ptr_size(&func.name, pidx as u32 + 1)
                    {
                        eff_assumps
                            .params
                            .entry(pname.clone())
                            .and_modify(|e| {
                                e.merge_tighter(&crate::assumptions::ParamAssumption {
                                    min_bytes: Some(sz),
                                    non_null: true,
                                    ..Default::default()
                                });
                            })
                            .or_insert_with(|| crate::assumptions::ParamAssumption {
                                min_bytes: Some(sz),
                                non_null: true,
                                ..Default::default()
                            });
                    }
                }
            }
        }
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
        if trace {
            eprintln!(
                "[TRACE] unrolled fn={} blocks={} at {:?}",
                func.name,
                unrolled.blocks.len(),
                t_start.elapsed()
            );
        }

        if unrolled.blocks.len() >= crate::summary::SUMMARY_BLOCK_THRESHOLD
            || count_cfg_merge_blocks(&unrolled) >= 4
        {
            let mut fr = match crate::block_lower::lower_function_blocks_compact(
                &unrolled,
                &module,
                &eff_assumps,
            ) {
                Ok(bcfg) => {
                    if trace {
                        let ob_cnt: usize = bcfg.blocks.iter().map(|b| b.obligations.len()).sum();
                        eprintln!(
                            "[TRACE] block_lower fn={} tdefs={} obs={} at {:?}",
                            func.name,
                            bcfg.tseitin_defs.len(),
                            ob_cnt,
                            t_start.elapsed()
                        );
                    }
                    let slicer = crate::block_lower::TseitinSlicer::new(
                        &bcfg.tseitin_defs,
                        &bcfg.side_constraints,
                    );
                    let mut obs = Vec::new();
                    let mut unmodeled_reasons = Vec::new();
                    for lb in bcfg.blocks {
                        let blk_name = lb.name;
                        let blk_has_unwind = lb.has_unwind;
                        let blk_exit_pc = lb.exit_pc;
                        if let Some(reason) = lb.unmodeled_reason {
                            for part in reason.split(", ") {
                                let part = part.trim();
                                if !part.is_empty() && !unmodeled_reasons.iter().any(|r| r == part)
                                {
                                    unmodeled_reasons.push(part.to_string());
                                }
                            }
                        }
                        obs.extend(lb.obligations);
                        if blk_has_unwind {
                            let mut unwind_hyps = Vec::new();
                            if blk_exit_pc != probare_ir::Formula::True {
                                unwind_hyps.push(blk_exit_pc);
                            }
                            obs.push(Obligation {
                                label: crate::labels::obligation_label(
                                    &func.name, &blk_name, "unwind", "Unwind",
                                ),
                                kind: "Unwind".to_string(),
                                hypotheses: unwind_hyps,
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
                        unmodeled_reasons,
                    };
                    verify_lowered(
                        &lf,
                        Some(&slicer),
                        timeout,
                        if looped { Some(k) } else { None },
                    )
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

        let mut fr = match crate::lower::lower_function_with_config(
            &unrolled,
            &module,
            &summaries,
            &eff_assumps,
        ) {
            Ok(lowered) => {
                verify_lowered(&lowered, None, timeout, if looped { Some(k) } else { None })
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
    let opts = VerifyOptions {
        unwind_bound: k,
        solver: solver.map(str::to_string),
        unbounded,
        ..Default::default()
    };
    verify_module_with_config(source, &opts)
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

    #[test]
    fn indirect_call_overapproximates_soundly_and_continues_module() {
        let ir = r#"
define i32 @uses_indirect(ptr %cb, ptr %buf) {
entry:
  %r = call i32 %cb(ptr %buf)
  %v = load i32, ptr %buf, align 4
  %s = add i32 %r, %v
  ret i32 %s
}

define i32 @after_indirect(i32 %x) {
entry:
  %ok = icmp ugt i32 %x, 0
  call void @llvm.assume(i1 %ok)
  %q = udiv i32 100, %x
  ret i32 %q
}
"#;
        let report = verify_module_with_bound(ir, DEFAULT_UNWIND_BOUND);
        assert_eq!(report.functions.len(), 2);
        // Function 1: dereferencing %buf after indirect call must be UNKNOWN (never false PROVED).
        let f0 = &report.functions[0];
        assert_eq!(f0.name, "uses_indirect");
        assert!(
            !f0.outcome.is_proved(),
            "aliased pointer deref after indirect call must never be PROVED: {f0:#?}"
        );
        assert!(
            matches!(f0.outcome, Outcome::Unknown(_)),
            "aliased pointer deref after indirect call should be Unknown, got: {f0:#?}"
        );
        // Function 2: function defined after indirect-call function still verifies cleanly.
        let f1 = &report.functions[1];
        assert_eq!(f1.name, "after_indirect");
        assert!(
            f1.outcome.is_proved(),
            "subsequent safe function must still be PROVED: {f1:#?}"
        );
    }

    #[test]
    fn assumptions_and_max_size_eliminate_unconstrained_param_fp() {
        let ir = r#"
define i32 @read_u32_bounded(ptr %p, i32 %len) !assume !1 {
entry:
  %ok = icmp ule i32 %len, 65536
  br i1 %ok, label %do_read, label %bail
do_read:
  %sum = add nsw i32 %len, 1
  %v = load i32, ptr %p, align 4
  %r = add i32 %sum, %v
  ret i32 %r
bail:
  ret i32 0
}
!1 = !{!"0 <= len <= 65536", !"min_bytes:p:16"}
"#;
        let report = verify_module_with_bound(ir, DEFAULT_UNWIND_BOUND);
        assert!(
            report.functions[0].outcome.is_proved(),
            "metadata !assume must prove bounded read: {report:#?}"
        );
    }

    #[test]
    fn kmalloc_symbolic_size_tracks_bounds_and_catches_oob() {
        let unsafe_ir = r#"
declare ptr @_kmalloc_noprof(i64, i32)
define i32 @bad_kmalloc_oob(i64 %n) {
entry:
  %ok = icmp uge i64 %n, 4
  call void @llvm.assume(i1 %ok)
  %p = call ptr @_kmalloc_noprof(i64 %n, i32 0)
  %gep = getelementptr i8, ptr %p, i64 %n
  %v = load i32, ptr %gep, align 4
  ret i32 %v
}
"#;
        let bad = verify_module_with_bound(unsafe_ir, DEFAULT_UNWIND_BOUND);
        assert!(
            matches!(
                bad.outcome,
                Outcome::Refuted | Outcome::RefutedConfirmed { .. }
            ),
            "access past symbolic kmalloc(n) must refute OOB: {bad:#?}"
        );
    }

    #[test]
    fn size_overflow_catches_wrapping_arithmetic_feeding_kmalloc() {
        let wrap_ir = r#"
declare ptr @_kmalloc_noprof(i64, i32)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
define ptr @wrap_alloc(i32 %a, i32 %b, ptr %src) {
entry:
  %sum = add i32 %a, %b
  %z = zext i32 %sum to i64
  %p = call ptr @_kmalloc_noprof(i64 %z, i32 0)
  ret ptr %p
}
"#;
        let wrap_rep = verify_module_with_bound(wrap_ir, DEFAULT_UNWIND_BOUND);
        assert!(
            matches!(
                wrap_rep.outcome,
                Outcome::Refuted | Outcome::RefutedConfirmed { .. }
            ),
            "unbounded wrapping size add before kmalloc must refute SizeOverflow: {wrap_rep:#?}"
        );
        assert!(
            wrap_rep.functions[0]
                .obligations
                .iter()
                .any(|o| o.kind == "SizeOverflow" && !o.outcome.is_proved()),
            "expected refuted SizeOverflow obligation: {wrap_rep:#?}"
        );

        let opts = VerifyOptions {
            unwind_bound: DEFAULT_UNWIND_BOUND,
            max_size: Some(65536),
            ..Default::default()
        };
        let safe_rep = verify_module_with_config(wrap_ir, &opts);
        assert!(
            safe_rep.functions[0]
                .obligations
                .iter()
                .all(|o| o.kind != "SizeOverflow" || o.outcome.is_proved()),
            "--max-size 65536 must prove SizeOverflow safe on i32 add: {safe_rep:#?}"
        );
    }

    #[test]
    fn callbr_switch_inttoptr_and_per_func_mode_work_end_to_end() {
        let ir = r#"
define i32 @helper_switch_and_callbr(i32 %sel, ptr %member) !assume !1 {
entry:
  %addr = ptrtoint ptr %member to i64
  %base_int = sub i64 %addr, 8
  %container = inttoptr i64 %base_int to ptr
  %masked_int = and i64 %addr, -4
  %tagged = inttoptr i64 %masked_int to ptr
  %cmp = icmp eq ptr %tagged, inttoptr (i64 1 to ptr)
  callbr void asm sideeffect "1: nop", "!i"()
    to label %cont [label %alt]
alt:
  br label %cont
cont:
  %x = phi i32 [ 1, %entry ], [ 2, %alt ]
  switch i32 %sel, label %def [
    i32 0, label %c0
    i32 1, label %c1
  ]
c0:
  %r0 = add nsw i32 %x, 10
  %p2i = ptrtoint ptr %container to i64
  %nz = icmp ne i64 %p2i, 0
  %c_int = zext i1 %nz to i32
  %ans = add nsw i32 %r0, %c_int
  ret i32 %ans
c1:
  %b = select i1 %cmp, i32 3, i32 4
  ret i32 %b
def:
  ret i32 0
}
define i32 @untouched_bad(i32 %x) {
entry:
  %q = udiv i32 10, %x
  ret i32 %q
}
!1 = !{!"min_bytes:member:64"}
"#;
        let opts = VerifyOptions {
            unwind_bound: DEFAULT_UNWIND_BOUND,
            funcs: Some(vec!["helper_switch_and_callbr".to_string()]),
            ..Default::default()
        };
        let rep = verify_module_with_config(ir, &opts);
        assert_eq!(rep.functions.len(), 1);
        assert_eq!(rep.functions[0].name, "helper_switch_and_callbr");
        assert!(
            rep.functions[0].outcome.is_proved(),
            "callbr+switch+inttoptr must verify without Unsupported: {rep:#?}"
        );
    }

    #[test]
    fn caller_aware_bounds_prove_callee_shift() {
        let ir = r#"
define i32 @callee_shift(i32 %bits) {
entry:
  %res = shl i32 1, %bits
  ret i32 %res
}
define i32 @caller(i32 %raw) {
entry:
  %ok = icmp ule i32 %raw, 16
  br i1 %ok, label %do_call, label %out
do_call:
  %r = call i32 @callee_shift(i32 %raw)
  ret i32 %r
out:
  ret i32 0
}
"#;
        let opts = VerifyOptions {
            unwind_bound: DEFAULT_UNWIND_BOUND,
            funcs: Some(vec!["callee_shift".to_string()]),
            ..Default::default()
        };
        let rep = verify_module_with_config(ir, &opts);
        assert!(
            rep.functions[0].outcome.is_proved(),
            "caller ule 16 guard must propagate into callee_shift: {rep:#?}"
        );
    }

    #[test]
    fn block_lower_unmodeled_construct_forbids_proved() {
        let mut ir = String::from(
            "declare void @opaque_kernel_hook(i32)\n\
             define i32 @big_unmodeled(i32 %x) {\n\
             entry:\n\
               %bounded = icmp ule i32 %x, 100\n\
               br i1 %bounded, label %d0, label %bail\n\
             bail:\n\
               ret i32 0\n",
        );
        // 6 sequential diamonds (>= 4 CFG merges) routes into block_lower.
        for i in 0..6 {
            let prev = if i == 0 {
                "%x".to_string()
            } else {
                format!("%m{}", i - 1)
            };
            let next = if i + 1 < 6 {
                format!("d{}", i + 1)
            } else {
                "sink".to_string()
            };
            ir.push_str(&format!(
                "d{i}:\n  %b{i} = and i32 {prev}, 1\n  %c{i} = icmp eq i32 %b{i}, 0\n  br i1 %c{i}, label %t{i}, label %f{i}\n\
                 t{i}:\n  %tv{i} = add nsw i32 {prev}, 1\n  br label %j{i}\n\
                 f{i}:\n  %fv{i} = add nsw i32 {prev}, 2\n  br label %j{i}\n\
                 j{i}:\n  %m{i} = phi i32 [ %tv{i}, %t{i} ], [ %fv{i}, %f{i} ]\n  br label %{next}\n"
            ));
        }
        ir.push_str("sink:\n  call void @opaque_kernel_hook(i32 %m5)\n  ret i32 %m5\n}\n");

        let rep = verify_module_with_bound(&ir, DEFAULT_UNWIND_BOUND);
        assert_eq!(rep.functions.len(), 1);
        assert!(
            !rep.outcome.is_proved() && !rep.functions[0].outcome.is_proved(),
            "block_lower function with unmodeled call must NEVER return Proved: {rep:#?}"
        );
        assert!(
            matches!(rep.functions[0].outcome, Outcome::Unsupported { .. }),
            "expected Unsupported verdict for unmodeled call in block_lower: {rep:#?}"
        );
    }

    #[test]
    fn abi_attrs_intrinsics_select_poison_and_dwarf_contracts_work() {
        let ir = r#"
%struct.Box = type { i32, i32, i32, i32 }
@lut = internal constant [4 x i32] [i32 1, i32 2, i32 3, i32 4]

define i32 @verify_abi_and_intrinsics(ptr dereferenceable(16) %boxp, i32 range(i32 0, 4) %idx, ptr byval(%struct.Box) %byv, i32 %x) {
entry:
  call void @llvm.lifetime.start.p0(i64 16, ptr %boxp)
  %gep = getelementptr inbounds %struct.Box, ptr %boxp, i64 0, i32 2
  %v1 = load i32, ptr %gep, align 4
  %v2 = load i32, ptr %byv, align 4
  %idx64 = zext i32 %idx to i64
  %lut_ptr = getelementptr inbounds [4 x i32], ptr @lut, i64 0, i64 %idx64
  %v3 = load i32, ptr %lut_ptr, align 4
  %abs_x = call i32 @llvm.abs.i32(i32 %idx, i1 true)
  %pop = call i32 @llvm.ctpop.i32(i32 %abs_x)
  %cmp = icmp uge i32 %x, 10
  %sub = sub nuw i32 %x, 10
  %sel = select i1 %cmp, i32 %sub, i32 0
  call void @llvm.lifetime.end.p0(i64 16, ptr %boxp)
  %s1 = add i32 %v1, %v2
  %s2 = add i32 %s1, %v3
  %s3 = add i32 %s2, %pop
  %s4 = add i32 %s3, %sel
  ret i32 %s4
}
declare void @llvm.lifetime.start.p0(i64, ptr)
declare void @llvm.lifetime.end.p0(i64, ptr)
declare i32 @llvm.abs.i32(i32, i1)
declare i32 @llvm.ctpop.i32(i32)
"#;
        let rep = verify_module_with_bound(ir, DEFAULT_UNWIND_BOUND);
        assert!(
            rep.outcome.is_proved(),
            "dereferenceable + byval + range + const global + intrinsics + select-sub-nuw must PROVE: {rep:#?}"
        );

        let dwarf_ir = r#"
define i32 @read_second(ptr %p) !dbg !10 {
entry:
  %g = getelementptr inbounds i32, ptr %p, i64 1
  %v = load i32, ptr %g, align 4, !dbg !15
  ret i32 %v
}
!llvm.dbg.cu = !{!0}
!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1)
!1 = !DIFile(filename: "t.c", directory: ".")
!10 = distinct !DISubprogram(name: "read_second", scope: !1, file: !1, line: 1, unit: !0)
!11 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !12, size: 64)
!12 = !DICompositeType(tag: DW_TAG_structure_type, name: "pair", size: 64, elements: !{})
!13 = !DILocalVariable(name: "p", arg: 1, scope: !10, file: !1, line: 1, type: !11)
!15 = !DILocation(line: 2, column: 3, scope: !10)
"#;
        let def_rep = verify_module_with_bound(dwarf_ir, DEFAULT_UNWIND_BOUND);
        assert!(
            matches!(
                def_rep.outcome,
                Outcome::RefutedConfirmed { .. } | Outcome::Refuted
            ),
            "default zero-assumption mode must still refute unconstrained ptr param: {def_rep:#?}"
        );
        let dwarf_opts = VerifyOptions {
            unwind_bound: DEFAULT_UNWIND_BOUND,
            assume_dwarf_sizes: true,
            ..Default::default()
        };
        let opt_rep = verify_module_with_config(dwarf_ir, &dwarf_opts);
        assert!(
            opt_rep.outcome.is_proved(),
            "--assume-dwarf-sizes must prove struct-bounded ptr access: {opt_rep:#?}"
        );
    }

    #[test]
    fn memset_and_out_param_elim_false_uninit_path_sensitively() {
        let ir = r#"
%struct.Iter = type { i64, i64, i64, i64 }
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
declare void @init_iter(ptr)

define i64 @read_iter(i32 %cond) {
entry:
  %it = alloca %struct.Iter, align 8
  %c = icmp ne i32 %cond, 0
  br i1 %c, label %init_b, label %uninit_b
init_b:
  call void @llvm.memset.p0.i64(ptr %it, i8 0, i64 32, i1 false)
  call void @init_iter(ptr %it)
  %p1 = getelementptr inbounds %struct.Iter, ptr %it, i64 0, i32 2
  %v1 = load i64, ptr %p1, align 8
  br label %done
uninit_b:
  ; force extra CFG merges to route into block_lower cleanly
  br label %d1
d1:
  br label %d2
d2:
  br label %d3
d3:
  br label %d4
d4:
  %c2 = icmp sgt i32 %cond, 5
  br i1 %c2, label %j1, label %j2
j1:
  br label %join
j2:
  br label %join
join:
  br label %done
done:
  %r = phi i64 [ %v1, %init_b ], [ 0, %join ]
  ret i64 %r
}
"#;
        let rep = verify_module_with_bound(ir, DEFAULT_UNWIND_BOUND);
        assert!(
            !rep.functions[0]
                .obligations
                .iter()
                .any(|o| matches!(o.outcome, Outcome::Refuted | Outcome::RefutedConfirmed { .. })),
            "memset + external out-param call must NOT trigger false Refuted [Uninit/Oob]: {rep:#?}"
        );
        assert!(
            matches!(rep.functions[0].outcome, Outcome::Unsupported { .. }),
            "unmodeled calls must still fence Proved (Unsupported): {rep:#?}"
        );
    }
}
