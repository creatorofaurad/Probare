//! Taint source/sink classification and cross-version differential equivalence
//! verification (`taint_diff.rs`, Primitive 5).

use std::time::Duration;

use probare_core::mutant;
use probare_ir::{Formula, Sort, TaintSource, Term};
use probare_verdict::{ErrorReason, Outcome};

use crate::accelerate::accelerate_or_unroll_function;
use crate::ir::Type;
use crate::labels::obligation_label;
use crate::lower::{extract_function_return_term, LoweredFunction, Obligation, ParamInfo};
use crate::parser::parse_module;
use crate::summary::compute_summaries;
use crate::verify::{verify_lowered_pub, LlvmVerificationReport};
use crate::REPLAY_ENGINE;

/// Classifies external helper calls that introduce untrusted taint into their return value.
pub fn classify_taint_source_call(callee: &str) -> Option<TaintSource> {
    let base = callee.trim_start_matches('_');
    if base.starts_with("get_user") || base.starts_with("probare_taint_user") {
        Some(TaintSource::UserInput)
    } else if base.starts_with("skb_pull")
        || base.starts_with("net_rx")
        || base.starts_with("probare_taint_net")
    {
        if mutant!("M327", true, false) {
            None
        } else {
            Some(TaintSource::NetworkRx)
        }
    } else if base.starts_with("dma_ring_read") || base.starts_with("probare_taint_dma") {
        if mutant!("M327", true, false) {
            None
        } else {
            Some(TaintSource::DmaShared)
        }
    } else if base.starts_with("mmio_read")
        || base.starts_with("ioread")
        || base == "readl"
        || base == "readq"
        || base.starts_with("probare_taint_mmio")
    {
        if mutant!("M327", true, false) {
            None
        } else {
            Some(TaintSource::MmioRead)
        }
    } else {
        None
    }
}

/// Returns `true` if `callee` is an explicit taint sanitizer (`__probare_sanitize*`).
pub fn is_taint_sanitizer_call(callee: &str) -> bool {
    callee.contains("probare_sanitize")
}

/// Returns `true` if `callee` is a kernel capability check (`capable`, `ns_capable`).
pub fn is_capability_guard_call(callee: &str) -> bool {
    let base = callee.trim_start_matches('_');
    base == "capable" || base == "ns_capable"
}

/// Returns the argument index consumed by a sensitive sink call, if `callee` is a sink.
pub fn classify_taint_sink_arg(callee: &str) -> Option<usize> {
    let base = callee.trim_start_matches('_');
    if base.starts_with("commit_creds")
        || base == "privileged_msr_write"
        || base.starts_with("probare_taint_sink")
        || base.starts_with("probare_sink")
    {
        Some(0)
    } else {
        None
    }
}

/// Verifies semantic equivalence between `old_fn` in `old_ir` and `new_fn` in `new_ir`
/// up to loop bound `k`, using dual-solver consensus (`Z3` + `cvc5`) and concrete replay.
///
/// Proves that for all shared parameter valuations, `ret_old(args) == ret_new(args)`.
pub fn verify_differential_equivalence(
    old_ir: &str,
    old_fn: &str,
    new_ir: &str,
    new_fn: &str,
    k: u64,
) -> LlvmVerificationReport {
    let make_err = || LlvmVerificationReport {
        functions: Vec::new(),
        outcome: Outcome::Error(ErrorReason::Internal),
        replay_engine: REPLAY_ENGINE.to_string(),
        unwind_bound: k,
    };

    let Ok(mod_old) = parse_module(old_ir) else {
        return make_err();
    };
    let Ok(mod_new) = parse_module(new_ir) else {
        return make_err();
    };

    let Some(f_old_raw) = mod_old.functions.iter().find(|f| f.name == old_fn) else {
        return make_err();
    };
    let Some(f_new_raw) = mod_new.functions.iter().find(|f| f.name == new_fn) else {
        return make_err();
    };
    if f_old_raw.params.len() != f_new_raw.params.len() || f_old_raw.ret_ty != f_new_raw.ret_ty {
        return make_err();
    }

    let Ok(f_old) = accelerate_or_unroll_function(f_old_raw, k) else {
        return make_err();
    };
    let Ok(f_new) = accelerate_or_unroll_function(f_new_raw, k) else {
        return make_err();
    };

    let sums_old = compute_summaries(&mod_old);
    let sums_new = compute_summaries(&mod_new);

    let Some(mut ret_old) = extract_function_return_term(&f_old, &mod_old, &sums_old) else {
        return make_err();
    };
    let Some(mut ret_new) = extract_function_return_term(&f_new, &mod_new, &sums_new) else {
        return make_err();
    };

    let mut shared_params = Vec::new();
    for (idx, ((p_old, ty_old), (p_new, _))) in
        f_old.params.iter().zip(f_new.params.iter()).enumerate()
    {
        let w = match ty_old {
            Type::Ptr => 64,
            other => other.bit_width().unwrap_or(64),
        };
        let unified_name = format!("diff_arg_{idx}");
        let unified_term = Term::var(unified_name.clone(), Sort::BitVec(w));
        ret_old = ret_old.substitute(&format!("{old_fn}.{p_old}"), &unified_term);
        ret_new = ret_new.substitute(&format!("{new_fn}.{p_new}"), &unified_term);
        shared_params.push(ParamInfo {
            name: unified_name,
            sort: Sort::BitVec(w),
        });
    }

    let eq_goal = if mutant!("M328", true, false) {
        Formula::True
    } else {
        Formula::eq(ret_old, ret_new)
    };

    let pair_name = format!("{old_fn}_vs_{new_fn}");
    let ob = Obligation {
        label: obligation_label(&pair_name, "entry", "return", "DifferentialEquivalence"),
        kind: "DifferentialEquivalence".to_string(),
        hypotheses: Vec::new(),
        goal: eq_goal,
        dbg_id: None,
        source_line: None,
    };
    let lowered = LoweredFunction {
        name: pair_name,
        params: shared_params,
        obligations: vec![ob],
        unmodeled_reasons: Vec::new(),
    };

    let fr = verify_lowered_pub(&lowered, Duration::from_secs(60), None);
    let outcome = fr.outcome.clone();
    LlvmVerificationReport {
        functions: vec![fr],
        outcome,
        replay_engine: REPLAY_ENGINE.to_string(),
        unwind_bound: k,
    }
}
