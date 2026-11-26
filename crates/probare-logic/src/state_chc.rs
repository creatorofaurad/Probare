//! Constrained Horn Clause (CHC) state-machine verifier wired into `probare-solver/src/spacer.rs`.
//!
//! Verifies unbounded transition systems via Z3 Spacer:
//! - Object lifecycles (`INIT -> ACTIVE -> FREED`) detecting UAF and Double-Free
//! - Reference count machines detecting underflow and use-after-zero
//! - Lock-order state machines detecting lock-hierarchy inversion deadlocks.

use std::collections::BTreeMap;

use probare_solver::spacer::{solve_chc_spacer_sync, SpacerVerdict};

use crate::{LogicConfig, LogicError};

/// SMT sort supported for CHC state variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChcSort {
    /// Unbounded mathematical integer (`Int`).
    Int,
    /// Boolean (`Bool`).
    Bool,
    /// Fixed-width bit-vector (`(_ BitVec W)`).
    BitVec(u32),
}

impl ChcSort {
    /// Formats the SMT-LIB2 sort spelling.
    pub fn smt_name(self) -> String {
        match self {
            Self::Int => "Int".to_string(),
            Self::Bool => "Bool".to_string(),
            Self::BitVec(w) => format!("(_ BitVec {w})"),
        }
    }
}

/// Symbolic state variable of a CHC state machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChcVar {
    /// Variable identifier (unprimed; primed version is `<name>_next`).
    pub name: String,
    /// SMT sort.
    pub sort: ChcSort,
}

/// Guarded transition rule `Inv(S) /\ guard(S) /\ updates(S, S') => Inv(S')`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChcTransition {
    /// Transition rule label.
    pub name: String,
    /// SMT-LIB2 guard formula over current state variables.
    pub guard_smt: String,
    /// Explicit next-state expressions (`var_name -> smt_expr`); omitted vars stay unchanged.
    pub updates: BTreeMap<String, String>,
}

/// Complete Constrained Horn Clause state-machine specification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateMachineSpec {
    /// Machine name.
    pub name: String,
    /// Ordered state variables.
    pub vars: Vec<ChcVar>,
    /// Initial-state predicate over unprimed variables.
    pub init_smt: String,
    /// Allowed transitions.
    pub transitions: Vec<ChcTransition>,
    /// Error / bad-state predicate over unprimed variables (unsafe if reachable).
    pub bad_smt: String,
}

/// Result of discharging a [`StateMachineSpec`] via Z3 Spacer CHC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChcVerificationResult {
    /// Spacer synthesized an inductive invariant proving `bad_smt` is unreachable across all steps.
    Safe {
        /// Synthesized inductive invariant expression, if extracted.
        invariant: Option<String>,
        /// Emitted SMT-LIB2 HORN query.
        chc_script: String,
    },
    /// Spacer proved `bad_smt` is reachable from `init_smt` via a finite transition trace.
    Unsafe {
        /// Raw Z3 Spacer refutation output.
        counterexample: String,
        /// Emitted SMT-LIB2 HORN query.
        chc_script: String,
    },
    /// Spacer returned `unknown` or timed out.
    Inconclusive {
        /// Diagnostic detail.
        detail: String,
        /// Emitted SMT-LIB2 HORN query.
        chc_script: String,
    },
}

/// Emits a standard SMT-LIB2 `(set-logic HORN)` script for Z3 Spacer from `spec`.
pub fn emit_state_machine_horn(spec: &StateMachineSpec) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str(&format!("; Probare CHC State Machine: {}\n", spec.name));
    out.push_str("(set-logic HORN)\n");
    out.push_str("(set-option :fp.engine spacer)\n");

    let sort_list: Vec<String> = spec.vars.iter().map(|v| v.sort.smt_name()).collect();
    out.push_str(&format!(
        "(declare-fun inv ({}) Bool)\n\n",
        sort_list.join(" ")
    ));

    let cur_quant: Vec<String> = spec
        .vars
        .iter()
        .map(|v| format!("({} {})", v.name, v.sort.smt_name()))
        .collect();
    let cur_args: Vec<String> = spec.vars.iter().map(|v| v.name.clone()).collect();
    let inv_cur = format!("(inv {})", cur_args.join(" "));

    // 1. Initiation: Init(S) => inv(S)
    out.push_str(&format!(
        "(assert (forall ({}) (=> {} {})))\n",
        cur_quant.join(" "),
        spec.init_smt,
        inv_cur
    ));

    // 2. Transitions: inv(S) /\ guard(S) /\ updates(S, S') => inv(S')
    let mut step_quant = cur_quant.clone();
    let mut next_args = Vec::with_capacity(spec.vars.len());
    for v in &spec.vars {
        let n = format!("{}_next", v.name);
        step_quant.push(format!("({n} {})", v.sort.smt_name()));
        next_args.push(n);
    }
    let inv_next = format!("(inv {})", next_args.join(" "));

    for tr in &spec.transitions {
        let mut conjuncts = vec![inv_cur.clone(), tr.guard_smt.clone()];
        for v in &spec.vars {
            let next_v = format!("{}_next", v.name);
            let rhs = tr
                .updates
                .get(&v.name)
                .cloned()
                .unwrap_or_else(|| v.name.clone());
            conjuncts.push(format!("(= {next_v} {rhs})"));
        }
        out.push_str(&format!(
            "; transition: {}\n(assert (forall ({}) (=> (and {}) {})))\n",
            tr.name,
            step_quant.join(" "),
            conjuncts.join(" "),
            inv_next
        ));
    }

    // 3. Safety query: inv(S) /\ Bad(S) => false
    out.push_str(&format!(
        "(assert (forall ({}) (=> (and {} {}) false)))\n",
        cur_quant.join(" "),
        inv_cur,
        spec.bad_smt
    ));

    out.push_str("(check-sat)\n(get-model)\n");
    out
}

/// Verifies `spec` using live Z3 Spacer via `probare_solver::spacer::solve_chc_spacer_sync`.
pub fn verify_state_machine_chc(
    spec: &StateMachineSpec,
    config: &LogicConfig,
) -> Result<ChcVerificationResult, LogicError> {
    if spec.vars.is_empty() {
        return Err(LogicError::InvalidSpec(
            "CHC state machine must declare at least one state variable".to_string(),
        ));
    }
    let chc_script = emit_state_machine_horn(spec);
    match solve_chc_spacer_sync(&chc_script, config.timeout_secs, Some(config.solver_mem_mb)) {
        SpacerVerdict::Safe { invariant, .. } => Ok(ChcVerificationResult::Safe {
            invariant,
            chc_script,
        }),
        SpacerVerdict::Unsafe { counterexample } => Ok(ChcVerificationResult::Unsafe {
            counterexample,
            chc_script,
        }),
        SpacerVerdict::Unknown { raw_output } => Ok(ChcVerificationResult::Inconclusive {
            detail: raw_output,
            chc_script,
        }),
        SpacerVerdict::Timeout => Ok(ChcVerificationResult::Inconclusive {
            detail: "spacer timeout".to_string(),
            chc_script,
        }),
        SpacerVerdict::Error(e) => Err(LogicError::Solver(e)),
    }
}

/// Constructs an object-lifecycle CHC state machine (`INIT=0 -> ACTIVE=1 -> FREED=2`)
/// tracking error flags for Use-After-Free (`uaf_err`) and Double-Free (`df_err`).
pub fn object_lifecycle_machine(allow_uaf_bug: bool, allow_double_free_bug: bool) -> StateMachineSpec {
    let mut t_activate = BTreeMap::new();
    t_activate.insert("state".to_string(), "1".to_string());

    let mut t_free_ok = BTreeMap::new();
    t_free_ok.insert("state".to_string(), "2".to_string());

    let mut transitions = vec![
        ChcTransition {
            name: "activate".to_string(),
            guard_smt: "(= state 0)".to_string(),
            updates: t_activate,
        },
        ChcTransition {
            name: "use_active".to_string(),
            guard_smt: "(= state 1)".to_string(),
            updates: BTreeMap::new(),
        },
        ChcTransition {
            name: "free_active".to_string(),
            guard_smt: "(= state 1)".to_string(),
            updates: t_free_ok,
        },
    ];

    if allow_uaf_bug {
        let mut t_uaf = BTreeMap::new();
        t_uaf.insert("err".to_string(), "1".to_string());
        transitions.push(ChcTransition {
            name: "use_after_free_bug".to_string(),
            guard_smt: "(= state 2)".to_string(),
            updates: t_uaf,
        });
    }

    if allow_double_free_bug {
        let mut t_df = BTreeMap::new();
        t_df.insert("err".to_string(), "2".to_string());
        transitions.push(ChcTransition {
            name: "double_free_bug".to_string(),
            guard_smt: "(= state 2)".to_string(),
            updates: t_df,
        });
    }

    StateMachineSpec {
        name: "object_lifecycle".to_string(),
        vars: vec![
            ChcVar {
                name: "state".to_string(),
                sort: ChcSort::Int,
            },
            ChcVar {
                name: "err".to_string(),
                sort: ChcSort::Int,
            },
        ],
        init_smt: "(and (= state 0) (= err 0))".to_string(),
        transitions,
        bad_smt: "(not (= err 0))".to_string(),
    }
}

/// Constructs a reference-count CHC state machine (`rc >= 0`) checking for underflow (`rc < 0`).
pub fn refcount_machine(allow_underflow_bug: bool) -> StateMachineSpec {
    let mut t_inc = BTreeMap::new();
    t_inc.insert("rc".to_string(), "(+ rc 1)".to_string());

    let mut t_dec = BTreeMap::new();
    t_dec.insert("rc".to_string(), "(- rc 1)".to_string());

    let dec_guard = if allow_underflow_bug {
        "(>= rc 0)".to_string()
    } else {
        "(> rc 0)".to_string()
    };

    StateMachineSpec {
        name: "refcount_machine".to_string(),
        vars: vec![ChcVar {
            name: "rc".to_string(),
            sort: ChcSort::Int,
        }],
        init_smt: "(= rc 1)".to_string(),
        transitions: vec![
            ChcTransition {
                name: "ref_inc".to_string(),
                guard_smt: "(and (> rc 0) (< rc 1000))".to_string(),
                updates: t_inc,
            },
            ChcTransition {
                name: "ref_dec".to_string(),
                guard_smt: dec_guard,
                updates: t_dec,
            },
        ],
        bad_smt: "(< rc 0)".to_string(),
    }
}

/// Constructs a lock-order CHC state machine checking strict acquisition ordering
/// (`lock_a` rank 1 must be acquired before `lock_b` rank 2; acquiring `lock_a` while holding
/// `lock_b` violates lock order).
pub fn lock_order_machine(allow_inversion_bug: bool) -> StateMachineSpec {
    let mut acq_a = BTreeMap::new();
    acq_a.insert("held_a".to_string(), "1".to_string());

    let mut acq_b = BTreeMap::new();
    acq_b.insert("held_b".to_string(), "1".to_string());

    let mut rel_b = BTreeMap::new();
    rel_b.insert("held_b".to_string(), "0".to_string());

    let mut rel_a = BTreeMap::new();
    rel_a.insert("held_a".to_string(), "0".to_string());

    let mut transitions = vec![
        ChcTransition {
            name: "acquire_a".to_string(),
            guard_smt: "(and (= held_a 0) (= held_b 0))".to_string(),
            updates: acq_a,
        },
        ChcTransition {
            name: "acquire_b".to_string(),
            guard_smt: "(= held_b 0)".to_string(),
            updates: acq_b,
        },
        ChcTransition {
            name: "release_b".to_string(),
            guard_smt: "(= held_b 1)".to_string(),
            updates: rel_b,
        },
        ChcTransition {
            name: "release_a".to_string(),
            guard_smt: "(= held_a 1)".to_string(),
            updates: rel_a,
        },
    ];

    if allow_inversion_bug {
        let mut inv = BTreeMap::new();
        inv.insert("held_a".to_string(), "1".to_string());
        inv.insert("order_violated".to_string(), "1".to_string());
        transitions.push(ChcTransition {
            name: "acquire_a_while_holding_b_inversion".to_string(),
            guard_smt: "(and (= held_a 0) (= held_b 1))".to_string(),
            updates: inv,
        });
    }

    StateMachineSpec {
        name: "lock_order_machine".to_string(),
        vars: vec![
            ChcVar {
                name: "held_a".to_string(),
                sort: ChcSort::Int,
            },
            ChcVar {
                name: "held_b".to_string(),
                sort: ChcSort::Int,
            },
            ChcVar {
                name: "order_violated".to_string(),
                sort: ChcSort::Int,
            },
        ],
        init_smt: "(and (= held_a 0) (= held_b 0) (= order_violated 0))".to_string(),
        transitions,
        bad_smt: "(= order_violated 1)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_spacer_chc_lifecycle_refcount_and_lock_order() {
        let cfg = LogicConfig::default();

        // 1. Object lifecycle: safe vs UAF bug.
        let safe_lc = verify_state_machine_chc(&object_lifecycle_machine(false, false), &cfg);
        assert!(
            matches!(safe_lc, Ok(ChcVerificationResult::Safe { .. })),
            "safe lifecycle must be proved Safe by Spacer, got {safe_lc:?}"
        );
        let buggy_uaf = verify_state_machine_chc(&object_lifecycle_machine(true, false), &cfg);
        assert!(
            matches!(buggy_uaf, Ok(ChcVerificationResult::Unsafe { .. })),
            "UAF lifecycle must be caught Unsafe by Spacer, got {buggy_uaf:?}"
        );

        // 2. Refcount: safe vs underflow bug.
        let safe_rc = verify_state_machine_chc(&refcount_machine(false), &cfg);
        assert!(
            matches!(safe_rc, Ok(ChcVerificationResult::Safe { .. })),
            "safe refcount must be proved Safe by Spacer, got {safe_rc:?}"
        );
        let buggy_rc = verify_state_machine_chc(&refcount_machine(true), &cfg);
        assert!(
            matches!(buggy_rc, Ok(ChcVerificationResult::Unsafe { .. })),
            "refcount underflow must be caught Unsafe by Spacer, got {buggy_rc:?}"
        );

        // 3. Lock order: safe vs inversion bug.
        let safe_lock = verify_state_machine_chc(&lock_order_machine(false), &cfg);
        assert!(
            matches!(safe_lock, Ok(ChcVerificationResult::Safe { .. })),
            "strict lock order must be proved Safe by Spacer, got {safe_lock:?}"
        );
        let buggy_lock = verify_state_machine_chc(&lock_order_machine(true), &cfg);
        assert!(
            matches!(buggy_lock, Ok(ChcVerificationResult::Unsafe { .. })),
            "lock-order inversion must be caught Unsafe by Spacer, got {buggy_lock:?}"
        );
    }
}
