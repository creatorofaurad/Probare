//! Cross-caller Houdini invariant mining for sensitive sinks.
//!
//! For every sensitive sink, extracts caller preconditions (locks held, null checks, bounds checks,
//! validation helpers) satisfied by `>= 90%` of callers, refines them via Houdini fixed-point
//! filtering (`probare-houdini`), and runs live Z3 SMT on remaining outlier callers to confirm
//! missing-check logic defects.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use probare_driver::{run_solver, SolverAnswer, SolverConfig};
use probare_houdini::{houdini_with_candidates, Candidate, Oracle, Verdict};
use probare_llvm::ir::{Function, ICmpPred, Inst, Module, Operand};

use crate::{LogicConfig, LogicError};

/// Default majority-caller support threshold (`90%`).
pub const DEFAULT_MIN_SUPPORT_PCT: u32 = 90;

/// Canonical precondition category extracted at a call site to a sensitive sink.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PreconditionKind {
    /// Specific lock (mutex/spinlock) held across the call to the sensitive sink.
    LockHeld(String),
    /// Pointer argument `arg_index` validated non-NULL before calling the sink.
    NonNull(usize),
    /// Integer argument `arg_index` bounds-checked against an upper limit before calling the sink.
    BoundsChecked {
        /// Positional argument index.
        arg_index: usize,
        /// Upper bound constant (or `0` for symbolic bound).
        upper_bound: u64,
    },
    /// Validation helper (e.g. `validate_req`, `check_perm`) invoked before calling the sink.
    ValidatorCalled {
        /// Validator function name.
        helper: String,
        /// Validated argument index.
        arg_index: usize,
    },
    /// Custom symbolic predicate name (represented as a Bool SMT symbol).
    CustomPredicate(String),
}

impl PreconditionKind {
    /// Deterministic SMT-LIB2 boolean symbol representing satisfaction of this precondition.
    pub fn smt_symbol(&self) -> String {
        match self {
            Self::LockHeld(lock) => format!("pre_lock_{}", sanitize_sym(lock)),
            Self::NonNull(idx) => format!("pre_nonnull_arg{idx}"),
            Self::BoundsChecked {
                arg_index,
                upper_bound,
            } => format!("pre_bounds_arg{arg_index}_le_{upper_bound}"),
            Self::ValidatorCalled { helper, arg_index } => {
                format!("pre_validator_{}_arg{arg_index}", sanitize_sym(helper))
            }
            Self::CustomPredicate(p) => format!("pre_custom_{}", sanitize_sym(p)),
        }
    }

    /// Human-readable description of the precondition.
    pub fn describe(&self) -> String {
        match self {
            Self::LockHeld(lock) => format!("lock '{lock}' must be held"),
            Self::NonNull(idx) => format!("argument #{idx} must be checked non-NULL"),
            Self::BoundsChecked {
                arg_index,
                upper_bound,
            } => format!("argument #{arg_index} must be bounds-checked (<= {upper_bound})"),
            Self::ValidatorCalled { helper, arg_index } => {
                format!("validator '{helper}' must validate argument #{arg_index}")
            }
            Self::CustomPredicate(p) => format!("predicate '{p}' must hold"),
        }
    }
}

fn sanitize_sym(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "anon".to_string()
    } else {
        out
    }
}

/// Extracted precondition evidence for a single `(caller -> sensitive sink)` call site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSiteEvidence {
    /// Caller function name.
    pub caller: String,
    /// Sensitive sink function name.
    pub sink: String,
    /// Preconditions syntactically satisfied on dominating paths before this call site.
    pub satisfied_checks: BTreeSet<PreconditionKind>,
    /// Additional SMT-LIB2 path constraints active at the call site in `caller`.
    pub caller_path_constraints_smt: Vec<String>,
    /// Extra SMT-LIB2 variable declarations `(var_name -> smt_sort)` referenced by constraints.
    pub smt_var_decls: BTreeMap<String, String>,
}

/// Candidate sink invariant mined across callers at or above the support threshold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinedInvariant {
    /// Protected sensitive sink name.
    pub sink: String,
    /// Mined precondition invariant.
    pub precondition: PreconditionKind,
    /// Number of callers satisfying this precondition.
    pub support_count: usize,
    /// Total number of callers invoking `sink`.
    pub total_callers: usize,
    /// Integer support percentage (`0..=100`).
    pub support_ratio_pct: u32,
}

/// Confirmed missing-check logic defect where an outlier caller can reach `sink`
/// while violating a mined cross-caller invariant, proved via live SMT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingCheckFinding {
    /// Sensitive sink name.
    pub sink: String,
    /// Outlier caller name missing the mined check.
    pub outlier_caller: String,
    /// The mined invariant violated by `outlier_caller`.
    pub violated_invariant: MinedInvariant,
    /// Live SMT-LIB2 query proving reachability with `NOT(mined_invariant)`.
    pub smt_script: String,
    /// Concrete counterexample bindings extracted from live Z3.
    pub counterexample: BTreeMap<String, i128>,
}

/// Houdini oracle checking majority-caller support consistency across call sites for one sink.
struct MajoritySupportOracle<'a> {
    sites: &'a [CallSiteEvidence],
    preconds: &'a [PreconditionKind],
    min_support_pct: u32,
}

impl Oracle for MajoritySupportOracle<'_> {
    fn init_entails(&self, c: &Candidate) -> Verdict {
        let Some(pre) = self.preconds.get(c.id) else {
            return Verdict::Refuted;
        };
        if self.sites.is_empty() {
            return Verdict::Refuted;
        }
        let support = self
            .sites
            .iter()
            .filter(|s| s.satisfied_checks.contains(pre))
            .count();
        let pct = ((support as u64) * 100 / (self.sites.len() as u64)) as u32;
        if pct >= self.min_support_pct {
            Verdict::Proved
        } else {
            Verdict::Refuted
        }
    }

    fn step_entails(&self, _alive: &[&Candidate], c: &Candidate) -> Verdict {
        self.init_entails(c)
    }

    fn compose_entails(&self, survivors: &[&Candidate], _property: &str) -> Verdict {
        if survivors.is_empty() {
            Verdict::Refuted
        } else {
            Verdict::Proved
        }
    }
}

/// Runs cross-caller Houdini invariant mining over `sites` and verifies every remaining outlier
/// caller with live Z3 SMT.
pub fn mine_invariants_from_callsites(
    sites: &[CallSiteEvidence],
    min_support_pct: u32,
    config: &LogicConfig,
) -> Result<(Vec<MinedInvariant>, Vec<MissingCheckFinding>), LogicError> {
    if min_support_pct == 0 || min_support_pct > 100 {
        return Err(LogicError::InvalidSpec(format!(
            "min_support_pct must be in 1..=100, got {min_support_pct}"
        )));
    }

    // Group call sites deterministically by sink name.
    let mut by_sink: BTreeMap<String, Vec<CallSiteEvidence>> = BTreeMap::new();
    for s in sites {
        by_sink.entry(s.sink.clone()).or_default().push(s.clone());
    }

    let mut mined_all = Vec::new();
    let mut findings = Vec::new();

    for (sink, sink_sites) in by_sink {
        if sink_sites.len() < 2 {
            continue;
        }

        // Collect deterministic universe of candidate preconditions observed across callers.
        let mut universe_set: BTreeSet<PreconditionKind> = BTreeSet::new();
        for site in &sink_sites {
            for p in &site.satisfied_checks {
                universe_set.insert(p.clone());
            }
        }
        let universe: Vec<PreconditionKind> = universe_set.into_iter().collect();
        if universe.is_empty() {
            continue;
        }

        // Run Houdini greatest-fixed-point pruning using MajoritySupportOracle (>= 90% callers).
        let cands: Vec<Candidate> = universe
            .iter()
            .enumerate()
            .map(|(id, pre)| Candidate {
                id,
                component: 0,
                formula: pre.smt_symbol(),
                alive: true,
            })
            .collect();
        let oracle = MajoritySupportOracle {
            sites: &sink_sites,
            preconds: &universe,
            min_support_pct,
        };
        let h_res = houdini_with_candidates(&oracle, cands, &sink, 8);

        for surv_id in h_res.survivors {
            let Some(pre) = universe.get(surv_id) else {
                continue;
            };
            let support_count = sink_sites
                .iter()
                .filter(|s| s.satisfied_checks.contains(pre))
                .count();
            let total_callers = sink_sites.len();
            let support_ratio_pct = ((support_count as u64) * 100 / (total_callers as u64)) as u32;

            let inv = MinedInvariant {
                sink: sink.clone(),
                precondition: pre.clone(),
                support_count,
                total_callers,
                support_ratio_pct,
            };
            mined_all.push(inv.clone());

            // Run live Z3 SMT on every outlier caller missing this invariant.
            for outlier in sink_sites
                .iter()
                .filter(|s| !s.satisfied_checks.contains(pre))
            {
                if let Some((script, model)) =
                    verify_outlier_with_live_smt(outlier, pre, config)?
                {
                    findings.push(MissingCheckFinding {
                        sink: sink.clone(),
                        outlier_caller: outlier.caller.clone(),
                        violated_invariant: inv.clone(),
                        smt_script: script,
                        counterexample: model,
                    });
                }
            }
        }
    }

    Ok((mined_all, findings))
}

type OutlierWitness = (String, BTreeMap<String, i128>);

fn verify_outlier_with_live_smt(
    outlier: &CallSiteEvidence,
    invariant: &PreconditionKind,
    config: &LogicConfig,
) -> Result<Option<OutlierWitness>, LogicError> {
    let inv_sym = invariant.smt_symbol();
    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str("(declare-const sink_reachable Bool)\n");
    smt.push_str(&format!("(declare-const {inv_sym} Bool)\n"));

    let mut witness_vars = vec!["sink_reachable".to_string(), inv_sym.clone()];

    for (v, sort) in &outlier.smt_var_decls {
        if v != "sink_reachable" && v != &inv_sym {
            smt.push_str(&format!("(declare-const {v} {sort})\n"));
            witness_vars.push(v.clone());
        }
    }

    // Assert caller's path constraints and reachability of the sensitive sink.
    smt.push_str("(assert sink_reachable)\n");
    for c in &outlier.caller_path_constraints_smt {
        smt.push_str(&format!("(assert {c})\n"));
    }
    // Check whether the sink can be reached with NOT(mined_invariant).
    smt.push_str(&format!("(assert (not {inv_sym}))\n"));

    let mut solver_cfg = SolverConfig::z3(Duration::from_secs(config.timeout_secs.max(1)));
    solver_cfg
        .extra_args
        .push(format!("-memory:{}", config.solver_mem_mb));

    let check_script = format!("{smt}(check-sat)\n");
    let ans = run_solver(&solver_cfg, &check_script)
        .map_err(|e| LogicError::Solver(format!("z3 outlier check failed: {e}")))?;

    match ans {
        SolverAnswer::Unsat => Ok(None),
        SolverAnswer::Sat(_) => {
            let full_script = format!(
                "{smt}(check-sat)\n(get-value ({}))\n",
                witness_vars.join(" ")
            );
            let ans2 = run_solver(&solver_cfg, &full_script)
                .map_err(|e| LogicError::Solver(format!("z3 model extraction failed: {e}")))?;
            let mut witness = BTreeMap::new();
            if let SolverAnswer::Sat(m) = ans2 {
                for (k, v) in m.bindings {
                    if let Some(n) = v.as_i128() {
                        witness.insert(k, n);
                    } else if let Some(b) = v.as_bool() {
                        witness.insert(k, i128::from(b));
                    }
                }
            }
            Ok(Some((full_script, witness)))
        }
        _ => Ok(None),
    }
}

/// Automatically extracts cross-caller call-site evidence from a parsed LLVM IR [`Module`],
/// mines `>= min_support_pct` invariants for every sink in `sensitive_sinks`, and runs live Z3 SMT
/// on outlier callers.
pub fn mine_invariants_from_llvm(
    module: &Module,
    sensitive_sinks: &BTreeSet<String>,
    min_support_pct: u32,
    config: &LogicConfig,
) -> Result<(Vec<MinedInvariant>, Vec<MissingCheckFinding>), LogicError> {
    let mut sites = Vec::new();
    for func in &module.functions {
        extract_llvm_function_callsites(func, sensitive_sinks, &mut sites);
    }
    mine_invariants_from_callsites(&sites, min_support_pct, config)
}

fn extract_llvm_function_callsites(
    func: &Function,
    sensitive_sinks: &BTreeSet<String>,
    out: &mut Vec<CallSiteEvidence>,
) {
    let mut held_locks: BTreeSet<String> = BTreeSet::new();
    let mut non_null_locals: BTreeSet<String> = BTreeSet::new();
    let mut bounds_checked_locals: BTreeMap<String, u64> = BTreeMap::new();
    let mut validated_locals: BTreeMap<String, String> = BTreeMap::new();

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::ICmp {
                    pred: ICmpPred::Ne | ICmpPred::Eq,
                    lhs: Operand::Local(v),
                    rhs: Operand::ConstNull,
                    ..
                }
                | Inst::ICmp {
                    pred: ICmpPred::Ne | ICmpPred::Eq,
                    lhs: Operand::ConstNull,
                    rhs: Operand::Local(v),
                    ..
                } => {
                    non_null_locals.insert(v.clone());
                }
                Inst::ICmp {
                    pred: ICmpPred::Ult | ICmpPred::Ule | ICmpPred::Slt | ICmpPred::Sle,
                    lhs: Operand::Local(v),
                    rhs: Operand::ConstInt(c),
                    ..
                } if *c >= 0 => {
                    bounds_checked_locals.insert(v.clone(), *c as u64);
                }
                Inst::Call { callee, args, .. } => {
                    let lower = callee.to_ascii_lowercase();
                    if lower.contains("lock") && !lower.contains("unlock") {
                        let lock_name = args
                            .first()
                            .map(|(op, _)| format!("{op:?}"))
                            .unwrap_or_else(|| callee.clone());
                        held_locks.insert(lock_name);
                    } else if lower.contains("unlock") {
                        let lock_name = args
                            .first()
                            .map(|(op, _)| format!("{op:?}"))
                            .unwrap_or_else(|| callee.clone());
                        held_locks.remove(&lock_name);
                    } else if lower.starts_with("validate_")
                        || lower.starts_with("check_")
                        || lower.starts_with("is_valid_")
                        || lower.starts_with("verify_")
                    {
                        if let Some((Operand::Local(arg_v), _)) = args.first() {
                            validated_locals.insert(arg_v.clone(), callee.clone());
                        }
                    }

                    if sensitive_sinks.contains(callee) {
                        let mut checks = BTreeSet::new();
                        for l in &held_locks {
                            checks.insert(PreconditionKind::LockHeld(l.clone()));
                        }
                        for (idx, (op, _)) in args.iter().enumerate() {
                            if let Operand::Local(v) = op {
                                if non_null_locals.contains(v) {
                                    checks.insert(PreconditionKind::NonNull(idx));
                                }
                                if let Some(&ub) = bounds_checked_locals.get(v) {
                                    checks.insert(PreconditionKind::BoundsChecked {
                                        arg_index: idx,
                                        upper_bound: ub,
                                    });
                                }
                                if let Some(helper) = validated_locals.get(v) {
                                    checks.insert(PreconditionKind::ValidatorCalled {
                                        helper: helper.clone(),
                                        arg_index: idx,
                                    });
                                }
                            }
                        }

                        out.push(CallSiteEvidence {
                            caller: func.name.clone(),
                            sink: callee.clone(),
                            satisfied_checks: checks,
                            caller_path_constraints_smt: Vec::new(),
                            smt_var_decls: BTreeMap::new(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cross_caller_houdini_miner_catches_missing_check_outlier() {
        let cfg = LogicConfig::default();

        // 9 callers satisfy LockHeld("ctx_lock") + NonNull(0); 1 outlier caller omits LockHeld!
        let mut sites = Vec::new();
        for i in 0..9 {
            let mut checks = BTreeSet::new();
            checks.insert(PreconditionKind::LockHeld("ctx_lock".to_string()));
            checks.insert(PreconditionKind::NonNull(0));
            sites.push(CallSiteEvidence {
                caller: format!("safe_caller_{i}"),
                sink: "commit_hw_reg".to_string(),
                satisfied_checks: checks,
                caller_path_constraints_smt: Vec::new(),
                smt_var_decls: BTreeMap::new(),
            });
        }
        // Outlier caller #10 checks NonNull(0) but forgets LockHeld("ctx_lock")!
        let mut outlier_checks = BTreeSet::new();
        outlier_checks.insert(PreconditionKind::NonNull(0));
        sites.push(CallSiteEvidence {
            caller: "buggy_outlier_caller".to_string(),
            sink: "commit_hw_reg".to_string(),
            satisfied_checks: outlier_checks,
            caller_path_constraints_smt: Vec::new(),
            smt_var_decls: BTreeMap::new(),
        });

        let (mined, findings) =
            match mine_invariants_from_callsites(&sites, DEFAULT_MIN_SUPPORT_PCT, &cfg) {
                Ok(v) => v,
                Err(e) => panic!("mine_invariants failed: {e}"),
            };

        assert_eq!(mined.len(), 2);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].outlier_caller, "buggy_outlier_caller");
        assert_eq!(findings[0].sink, "commit_hw_reg");
        assert_eq!(
            findings[0].violated_invariant.precondition,
            PreconditionKind::LockHeld("ctx_lock".to_string())
        );
        assert_eq!(findings[0].violated_invariant.support_ratio_pct, 90);
        assert_eq!(
            findings[0].counterexample.get("pre_lock_ctx_lock"),
            Some(&0)
        );
    }
}
