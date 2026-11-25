//! Linux Read-Copy-Update (RCU) grace-period and stall model for `probare-ir`.
//!
//! Models `rcu_read_lock`, `rcu_read_unlock`, `synchronize_rcu`, `call_rcu`,
//! `rcu_note_context_switch`, per-CPU `RCU_DYNTICK` parity counters, grace-period
//! progression, RCU stall thresholds (`2 * RCU_TL_QQS`), and deferred callback safety.

use std::collections::BTreeMap;

use crate::{Formula, Term};

/// Default Linux RCU stall threshold ticks (`2 * RCU_TL_QQS`, in jiffies/ticks).
pub const DEFAULT_RCU_STALL_THRESHOLD: u64 = 42_000;

/// Per-CPU RCU read-side and dyntick state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RcuCpuState {
    /// Logical CPU identifier.
    pub cpu_id: u32,
    /// Current `rcu_read_lock()` nesting depth (`BV32`, `0` outside read-side CS).
    pub read_lock_depth: Term,
    /// Per-CPU `RCU_DYNTICK` counter (`BV64`, even = idle/userspace quiescent, odd = active kernel).
    pub dyntick_counter: Term,
    /// 1-bit flag: `1` = CPU passed a quiescent state for the active grace period.
    pub quiescent_passed: Term,
    /// Elapsed ticks spent inside the current outermost RCU read-side critical section (`BV64`).
    pub read_cs_ticks: Term,
}

/// Deferred reclamation callback queued via `call_rcu(head, func)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RcuCallback {
    /// Deterministic callback identifier.
    pub callback_id: u64,
    /// 64-bit target object address scheduled for reclamation (`BV64`).
    pub target_obj_addr: Term,
    /// Grace period sequence number active when `call_rcu` was invoked (`BV64`).
    pub registered_gp_seq: Term,
    /// 1-bit flag: `1` = callback has already run and reclaimed `target_obj_addr`.
    pub invoked: Term,
}

/// Whole-kernel symbolic RCU state machine across `N` CPUs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RcuState {
    /// Monotonic global RCU grace-period sequence number (`BV64`).
    pub grace_period_seq: Term,
    /// Stall threshold (`2 * RCU_TL_QQS`) beyond which an unexited read-side CS is an RCU stall.
    pub stall_threshold_ticks: u64,
    /// Per-CPU RCU state keyed deterministically by `cpu_id`.
    pub cpus: BTreeMap<u32, RcuCpuState>,
    /// Deferred `call_rcu` callbacks in deterministic FIFO registration order.
    pub callbacks: Vec<RcuCallback>,
}

impl RcuState {
    /// Creates an initial quiescent RCU state across `num_cpus` CPUs.
    pub fn new(num_cpus: u32, stall_threshold_ticks: u64) -> Self {
        let mut cpus = BTreeMap::new();
        for cpu in 0..num_cpus {
            cpus.insert(
                cpu,
                RcuCpuState {
                    cpu_id: cpu,
                    read_lock_depth: Term::bv_lit(0, 32),
                    dyntick_counter: Term::bv_lit(1, 64),
                    quiescent_passed: Term::bv_lit(0, 1),
                    read_cs_ticks: Term::bv_lit(0, 64),
                },
            );
        }
        Self {
            grace_period_seq: Term::bv_lit(1, 64),
            stall_threshold_ticks,
            cpus,
            callbacks: Vec::new(),
        }
    }

    /// Models `rcu_read_lock()` on `cpu_id`, incrementing `read_lock_depth` without overflow.
    pub fn rcu_read_lock(&mut self, cpu_id: u32, path_cond: &Formula) -> Formula {
        let Some(cpu) = self.cpus.get_mut(&cpu_id) else {
            return Formula::False;
        };
        let no_overflow = Formula::BvULt(
            Box::new(cpu.read_lock_depth.clone()),
            Box::new(Term::bv_lit(u128::from(u32::MAX), 32)),
        );
        let next_depth = Term::BVAdd(
            Box::new(cpu.read_lock_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        cpu.read_lock_depth = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(next_depth),
            Box::new(cpu.read_lock_depth.clone()),
        );
        Formula::implies(path_cond.clone(), no_overflow)
    }

    /// Models `rcu_read_unlock()` on `cpu_id`, returning the nesting underflow safety formula.
    pub fn rcu_read_unlock(&mut self, cpu_id: u32, path_cond: &Formula) -> Formula {
        let Some(cpu) = self.cpus.get_mut(&cpu_id) else {
            return Formula::False;
        };
        let depth_ge_1 = Formula::BvUGe(
            Box::new(cpu.read_lock_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        let next_depth = Term::BVSub(
            Box::new(cpu.read_lock_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        let exited_outermost = Formula::eq(next_depth.clone(), Term::bv_lit(0, 32));
        cpu.read_lock_depth = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(next_depth),
            Box::new(cpu.read_lock_depth.clone()),
        );
        cpu.read_cs_ticks = Term::Ite(
            Box::new(Formula::and(vec![path_cond.clone(), exited_outermost])),
            Box::new(Term::bv_lit(0, 64)),
            Box::new(cpu.read_cs_ticks.clone()),
        );
        Formula::implies(path_cond.clone(), depth_ge_1)
    }

    /// Models `rcu_note_context_switch()` on `cpu_id`, marking a quiescent state when `depth == 0`.
    pub fn rcu_note_context_switch(&mut self, cpu_id: u32, path_cond: &Formula) -> Formula {
        let Some(cpu) = self.cpus.get_mut(&cpu_id) else {
            return Formula::False;
        };
        let not_in_reader = Formula::eq(cpu.read_lock_depth.clone(), Term::bv_lit(0, 32));
        let mark_qs = Formula::and(vec![path_cond.clone(), not_in_reader.clone()]);
        cpu.quiescent_passed = Term::Ite(
            Box::new(mark_qs),
            Box::new(Term::bv_lit(1, 1)),
            Box::new(cpu.quiescent_passed.clone()),
        );
        // Context-switching inside a non-preemptible RCU read-side CS is illegal.
        Formula::implies(path_cond.clone(), not_in_reader)
    }

    /// Advances elapsed ticks spent inside `cpu_id`'s active RCU read-side critical section.
    pub fn advance_read_cs_ticks(&mut self, cpu_id: u32, delta_ticks: Term) {
        if let Some(cpu) = self.cpus.get_mut(&cpu_id) {
            let in_cs = Formula::BvUGt(
                Box::new(cpu.read_lock_depth.clone()),
                Box::new(Term::bv_lit(0, 32)),
            );
            let added = Term::BVAdd(Box::new(cpu.read_cs_ticks.clone()), Box::new(delta_ticks));
            cpu.read_cs_ticks = Term::Ite(
                Box::new(in_cs),
                Box::new(added),
                Box::new(cpu.read_cs_ticks.clone()),
            );
        }
    }

    /// Asserts that `cpu_id` is NOT stalled inside an RCU read-side critical section
    /// (`read_lock_depth > 0 => read_cs_ticks <= stall_threshold_ticks`).
    pub fn safe_no_rcu_stall(&self, cpu_id: u32) -> Formula {
        let Some(cpu) = self.cpus.get(&cpu_id) else {
            return Formula::False;
        };
        let in_cs = Formula::BvUGt(
            Box::new(cpu.read_lock_depth.clone()),
            Box::new(Term::bv_lit(0, 32)),
        );
        let within_bound = Formula::BvULe(
            Box::new(cpu.read_cs_ticks.clone()),
            Box::new(Term::bv_lit(u128::from(self.stall_threshold_ticks), 64)),
        );
        Formula::implies(in_cs, within_bound)
    }

    /// Asserts that a full RCU grace period can make progress across ALL CPUs:
    /// every CPU either is outside a read-side CS (`depth == 0`), is in dyntick-idle
    /// (`(dyntick_counter & 1) == 0`), or has already recorded a quiescent state (`qs == 1`).
    pub fn safe_grace_period_progress(&self) -> Formula {
        let mut per_cpu = Vec::with_capacity(self.cpus.len());
        for cpu in self.cpus.values() {
            let outside_cs = Formula::eq(cpu.read_lock_depth.clone(), Term::bv_lit(0, 32));
            let dyntick_idle = Formula::eq(
                Term::BVAnd(
                    Box::new(cpu.dyntick_counter.clone()),
                    Box::new(Term::bv_lit(1, 64)),
                ),
                Term::bv_lit(0, 64),
            );
            let passed_qs = Formula::eq(cpu.quiescent_passed.clone(), Term::bv_lit(1, 1));
            per_cpu.push(Formula::or(vec![outside_cs, dyntick_idle, passed_qs]));
        }
        Formula::and(per_cpu)
    }

    /// Models `synchronize_rcu()`, returning the grace-period progress safety obligation and
    /// advancing `grace_period_seq` by `1` while resetting per-CPU `quiescent_passed`.
    pub fn synchronize_rcu(&mut self, path_cond: &Formula) -> Formula {
        let progress = Formula::implies(path_cond.clone(), self.safe_grace_period_progress());
        let next_gp = Term::BVAdd(
            Box::new(self.grace_period_seq.clone()),
            Box::new(Term::bv_lit(1, 64)),
        );
        self.grace_period_seq = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(next_gp),
            Box::new(self.grace_period_seq.clone()),
        );
        for cpu in self.cpus.values_mut() {
            cpu.quiescent_passed = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(Term::bv_lit(0, 1)),
                Box::new(cpu.quiescent_passed.clone()),
            );
        }
        progress
    }

    /// Models `call_rcu(target_obj_addr)`, registering a deferred callback at the current grace period.
    pub fn call_rcu(&mut self, callback_id: u64, target_obj_addr: Term) {
        self.callbacks.push(RcuCallback {
            callback_id,
            target_obj_addr,
            registered_gp_seq: self.grace_period_seq.clone(),
            invoked: Term::bv_lit(0, 1),
        });
    }

    /// Asserts that `callback` is only eligible to reclaim memory after a full grace period elapsed
    /// (`self.grace_period_seq > callback.registered_gp_seq`).
    pub fn safe_callback_reclaim(&self, callback: &RcuCallback) -> Formula {
        Formula::BvUGt(
            Box::new(self.grace_period_seq.clone()),
            Box::new(callback.registered_gp_seq.clone()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_rcu_lifecycle_stall_and_callback_gp() {
        let mut rcu = RcuState::new(2, 100);
        let env: HashMap<String, ModelValue> = HashMap::new();

        // Balanced lock/unlock and stall detection.
        assert_eq!(
            eval_formula(&rcu.rcu_read_lock(0, &Formula::True), &env),
            Ok(true)
        );
        rcu.call_rcu(1, Term::bv_lit(0xffff_8880_1000, 64));
        // Callback cannot reclaim before synchronize_rcu advances gp_seq.
        assert_eq!(
            eval_formula(&rcu.safe_callback_reclaim(&rcu.callbacks[0]), &env),
            Ok(false)
        );

        // While CPU 0 holds rcu_read_lock, synchronize_rcu cannot complete grace period!
        assert_eq!(
            eval_formula(&rcu.safe_grace_period_progress(), &env),
            Ok(false)
        );

        // Advancing ticks beyond threshold triggers stall.
        rcu.advance_read_cs_ticks(0, Term::bv_lit(150, 64));
        assert_eq!(eval_formula(&rcu.safe_no_rcu_stall(0), &env), Ok(false));

        // Unlocking CPU 0 clears CS and allows synchronize_rcu to succeed.
        assert_eq!(
            eval_formula(&rcu.rcu_read_unlock(0, &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(eval_formula(&rcu.safe_no_rcu_stall(0), &env), Ok(true));
        let sync_ok = rcu.synchronize_rcu(&Formula::True);
        assert_eq!(eval_formula(&sync_ok, &env), Ok(true));
        assert_eq!(
            eval_formula(&rcu.safe_callback_reclaim(&rcu.callbacks[0]), &env),
            Ok(true)
        );

        // Extra unlock must underflow.
        assert_eq!(
            eval_formula(&rcu.rcu_read_unlock(0, &Formula::True), &env),
            Ok(false)
        );
    }
}
