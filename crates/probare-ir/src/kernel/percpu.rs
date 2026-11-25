//! Preemptible kernel context, per-CPU variable isolation, and IRQ reentrancy model.
//!
//! Models `preempt_disable`, `preempt_enable`, `preempt_count()`, `local_irq_disable`,
//! `local_irq_enable`, `irq_enter`/`irq_exit`, `this_cpu_read`/`this_cpu_write`/`get_cpu_var`,
//! and detects `PreemptCountUnderflow`, `PerCpuAccessViolation`, and `IRQReentry` bugs.

use std::collections::BTreeMap;

use crate::{Formula, Term};

/// Per-CPU kernel variable descriptor across `N` CPUs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerCpuVar {
    /// Deterministic symbol name (e.g. `"runqueues"`, `"cpu_slab"`).
    pub name: String,
    /// Object size in bytes.
    pub size_bytes: u32,
    /// Per-CPU backing virtual addresses keyed deterministically by `cpu_id`.
    pub cpu_addrs: BTreeMap<u32, Term>,
    /// Whether this variable is explicitly accessed only via IRQ-safe atomic `this_cpu_*` ops.
    pub irq_safe: bool,
}

/// Execution context for a kernel thread / CPU tracking preemption and IRQ nesting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreemptIrqContext {
    /// Current logical CPU executing this context (`BV32`).
    pub active_cpu: Term,
    /// Current `preempt_count()` counter (`BV32`, must never underflow below `0`).
    pub preempt_count: Term,
    /// 1-bit local IRQ disable flag (`1` = local IRQs masked via `cli` / `daifset`).
    pub local_irq_disabled: Term,
    /// Hard-IRQ nesting depth (`BV32`, incremented by `irq_enter`, decremented by `irq_exit`).
    pub hardirq_depth: Term,
    /// Active IRQ lines currently executing on this CPU (`irq_num -> active_flag BV1`).
    pub active_irqs: BTreeMap<u32, Term>,
}

/// Kernel per-CPU and preemption/IRQ verification model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerCpuModel {
    /// Number of modeled CPUs.
    pub num_cpus: u32,
    /// Registered per-CPU variables keyed deterministically by symbol name.
    pub vars: BTreeMap<String, PerCpuVar>,
}

impl PreemptIrqContext {
    /// Creates a baseline preemptible task context running on `cpu_id` with IRQs enabled.
    pub fn new_task(cpu_id: u32) -> Self {
        Self {
            active_cpu: Term::bv_lit(u128::from(cpu_id), 32),
            preempt_count: Term::bv_lit(0, 32),
            local_irq_disabled: Term::bv_lit(0, 1),
            hardirq_depth: Term::bv_lit(0, 32),
            active_irqs: BTreeMap::new(),
        }
    }

    /// Models `preempt_disable()` / `preempt_inc()`, checking no 32-bit overflow.
    pub fn preempt_disable(&mut self, path_cond: &Formula) -> Formula {
        let no_overflow = Formula::BvULt(
            Box::new(self.preempt_count.clone()),
            Box::new(Term::bv_lit(u128::from(u32::MAX), 32)),
        );
        let inc = Term::BVAdd(
            Box::new(self.preempt_count.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        self.preempt_count = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(inc),
            Box::new(self.preempt_count.clone()),
        );
        Formula::implies(path_cond.clone(), no_overflow)
    }

    /// Models `preempt_enable()` / `preempt_dec()`, returning `PreemptCountUnderflow` guard.
    pub fn preempt_enable(&mut self, path_cond: &Formula) -> Formula {
        let no_underflow = Formula::BvUGe(
            Box::new(self.preempt_count.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        let dec = Term::BVSub(
            Box::new(self.preempt_count.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        self.preempt_count = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(dec),
            Box::new(self.preempt_count.clone()),
        );
        Formula::implies(path_cond.clone(), no_underflow)
    }

    /// Models `local_irq_disable()` / `local_irq_save()`.
    pub fn local_irq_disable(&mut self, path_cond: &Formula) {
        self.local_irq_disabled = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(1, 1)),
            Box::new(self.local_irq_disabled.clone()),
        );
    }

    /// Models `local_irq_enable()` / `local_irq_restore()`.
    pub fn local_irq_enable(&mut self, path_cond: &Formula) {
        self.local_irq_disabled = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(0, 1)),
            Box::new(self.local_irq_disabled.clone()),
        );
    }

    /// Models `irq_enter(irq_num)` with `is_shared` (`IRQF_SHARED`), returning the `IRQReentry` guard.
    ///
    /// If `is_shared == false`, re-entering an already active `irq_num` falsifies the safety formula.
    pub fn irq_enter(&mut self, irq_num: u32, is_shared: bool, path_cond: &Formula) -> Formula {
        let current_active = self
            .active_irqs
            .get(&irq_num)
            .cloned()
            .unwrap_or_else(|| Term::bv_lit(0, 1));
        let no_reentry = if is_shared {
            Formula::True
        } else {
            Formula::eq(current_active.clone(), Term::bv_lit(0, 1))
        };

        let next_active = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(1, 1)),
            Box::new(current_active),
        );
        self.active_irqs.insert(irq_num, next_active);

        let next_depth = Term::BVAdd(
            Box::new(self.hardirq_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        self.hardirq_depth = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(next_depth),
            Box::new(self.hardirq_depth.clone()),
        );

        Formula::implies(path_cond.clone(), no_reentry)
    }

    /// Models `irq_exit(irq_num)`, checking hard-IRQ depth does not underflow.
    pub fn irq_exit(&mut self, irq_num: u32, path_cond: &Formula) -> Formula {
        let no_underflow = Formula::BvUGe(
            Box::new(self.hardirq_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        let current_active = self
            .active_irqs
            .get(&irq_num)
            .cloned()
            .unwrap_or_else(|| Term::bv_lit(0, 1));
        let next_active = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(0, 1)),
            Box::new(current_active),
        );
        self.active_irqs.insert(irq_num, next_active);

        let next_depth = Term::BVSub(
            Box::new(self.hardirq_depth.clone()),
            Box::new(Term::bv_lit(1, 32)),
        );
        self.hardirq_depth = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(next_depth),
            Box::new(self.hardirq_depth.clone()),
        );

        Formula::implies(path_cond.clone(), no_underflow)
    }

    /// Returns a formula asserting preemption is disabled OR local IRQs are disabled
    /// OR execution is inside a hard-IRQ handler (safe to access non-atomic per-CPU variables).
    pub fn is_migration_disabled(&self) -> Formula {
        Formula::or(vec![
            Formula::BvUGt(
                Box::new(self.preempt_count.clone()),
                Box::new(Term::bv_lit(0, 32)),
            ),
            Formula::eq(self.local_irq_disabled.clone(), Term::bv_lit(1, 1)),
            Formula::BvUGt(
                Box::new(self.hardirq_depth.clone()),
                Box::new(Term::bv_lit(0, 32)),
            ),
        ])
    }
}

impl PerCpuModel {
    /// Creates a new per-CPU variable registry for `num_cpus` logical CPUs.
    pub fn new(num_cpus: u32) -> Self {
        Self {
            num_cpus,
            vars: BTreeMap::new(),
        }
    }

    /// Registers a per-CPU variable with deterministic per-CPU backing addresses.
    pub fn define_per_cpu(
        &mut self,
        name: impl Into<String>,
        base_addr: u64,
        size_bytes: u32,
        irq_safe: bool,
    ) {
        let sym = name.into();
        let stride = u64::from(size_bytes.max(64)).next_power_of_two();
        let mut cpu_addrs = BTreeMap::new();
        for cpu in 0..self.num_cpus {
            let addr = base_addr.saturating_add(stride.saturating_mul(u64::from(cpu)));
            cpu_addrs.insert(cpu, Term::bv_lit(addr as u128, 64));
        }
        self.vars.insert(
            sym.clone(),
            PerCpuVar {
                name: sym,
                size_bytes,
                cpu_addrs,
                irq_safe,
            },
        );
    }

    /// Safety predicate for `get_cpu_var(name)` / `this_cpu_read(name)` / `this_cpu_write(name)`
    /// targeting slot `target_cpu` under `ctx`:
    /// 1. `target_cpu` must match `ctx.active_cpu` (no cross-CPU unsynchronized access).
    /// 2. Unless `is_atomic_this_cpu && var.irq_safe`, preemption/migration must be disabled.
    pub fn safe_per_cpu_access(
        &self,
        var_name: &str,
        ctx: &PreemptIrqContext,
        target_cpu: &Term,
        is_atomic_this_cpu: bool,
    ) -> Formula {
        let Some(var) = self.vars.get(var_name) else {
            return Formula::False;
        };
        let valid_cpu_index = Formula::BvULt(
            Box::new(target_cpu.clone()),
            Box::new(Term::bv_lit(u128::from(self.num_cpus), 32)),
        );
        let same_cpu = Formula::eq(ctx.active_cpu.clone(), target_cpu.clone());
        let migration_ok = if is_atomic_this_cpu && var.irq_safe {
            Formula::True
        } else {
            ctx.is_migration_disabled()
        };
        Formula::and(vec![valid_cpu_index, same_cpu, migration_ok])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_preempt_underflow_percpu_and_irq_reentry() {
        let mut ctx = PreemptIrqContext::new_task(1);
        let mut model = PerCpuModel::new(4);
        model.define_per_cpu("cpu_slab", 0xffff_8883_0000_0000, 64, false);
        let env: HashMap<String, ModelValue> = HashMap::new();

        // Accessing non-irq-safe per-CPU var with preemption enabled must fail.
        let unsafe_access =
            model.safe_per_cpu_access("cpu_slab", &ctx, &Term::bv_lit(1, 32), false);
        assert_eq!(eval_formula(&unsafe_access, &env), Ok(false));

        // Disabling preemption permits access on active CPU 1, but still blocks wrong CPU 2.
        assert_eq!(
            eval_formula(&ctx.preempt_disable(&Formula::True), &env),
            Ok(true)
        );
        let safe_access = model.safe_per_cpu_access("cpu_slab", &ctx, &Term::bv_lit(1, 32), false);
        assert_eq!(eval_formula(&safe_access, &env), Ok(true));
        let wrong_cpu = model.safe_per_cpu_access("cpu_slab", &ctx, &Term::bv_lit(2, 32), false);
        assert_eq!(eval_formula(&wrong_cpu, &env), Ok(false));

        // Re-enabling preemption succeeds once, second enable underflows.
        assert_eq!(
            eval_formula(&ctx.preempt_enable(&Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&ctx.preempt_enable(&Formula::True), &env),
            Ok(false)
        );

        // Non-shared IRQ 42 entry succeeds first time, re-entering before exit fails.
        assert_eq!(
            eval_formula(&ctx.irq_enter(42, false, &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&ctx.irq_enter(42, false, &Formula::True), &env),
            Ok(false)
        );
        assert_eq!(
            eval_formula(&ctx.irq_exit(42, &Formula::True), &env),
            Ok(true)
        );
    }
}
