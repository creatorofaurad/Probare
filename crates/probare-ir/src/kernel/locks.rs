//! Kernel lock hierarchy (deadlock / lock-order inversion) and DMA ownership consistency IR models.
//!
//! Completes the 8 Linux kernel obligation primitives in `probare-ir::kernel` by encoding:
//! - Lock primitives: `spin_lock`, `spin_lock_irq`, `spin_lock_irqsave`, `mutex_lock`,
//!   `rwlock` (`down_read`/`down_write`), `seqlock`, and `percpu_rw_mutex`.
//! - Lock dependency graph (`LockDepGraph`) with deterministic Tarjan/DFS cycle detection
//!   and sleeping-in-atomic (`mutex_lock` under spinlock or IRQ context) checks.
//! - DMA coherent/streaming buffer ownership (`DmaBufferState`) modeling
//!   `dma_map_single`, `dma_sync_single_for_cpu`, `dma_sync_single_for_device`, and
//!   `dma_unmap_single` to detect `DmaConsistencyViolation`.

use std::collections::{BTreeMap, BTreeSet};

use crate::kernel::percpu::PreemptIrqContext;
use crate::{Formula, Term};

/// Kernel synchronization primitive class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KernelLockKind {
    /// Non-sleeping `spinlock_t` (disables preemption while held).
    Spinlock,
    /// `spin_lock_irq` / `spin_lock_irqsave` (disables preemption and local IRQs).
    SpinlockIrq,
    /// Sleeping `struct mutex` (forbidden inside atomic/spinlock/IRQ contexts).
    Mutex,
    /// Reader-writer semaphore (`down_read` / `down_write`, sleeping).
    RwSemaphore,
    /// Reader-writer spinlock (`read_lock` / `write_lock`, non-sleeping).
    RwSpinlock,
    /// Sequence lock (`write_seqlock` / `read_seqbegin` / `read_seqretry`).
    SeqLock,
    /// Per-CPU read-write semaphore (`percpu_rw_semaphore`).
    PerCpuRwMutex,
}

impl KernelLockKind {
    /// Returns `true` if acquiring this lock may sleep (illegal in atomic / IRQ context).
    pub const fn may_sleep(self) -> bool {
        matches!(self, Self::Mutex | Self::RwSemaphore | Self::PerCpuRwMutex)
    }

    /// Returns `true` if acquiring this lock disables preemption / enters atomic context.
    pub const fn enters_atomic(self) -> bool {
        matches!(
            self,
            Self::Spinlock | Self::SpinlockIrq | Self::RwSpinlock | Self::SeqLock
        )
    }
}

/// Symbolic state of a single kernel lock instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelLockState {
    /// Deterministic unique lock class identifier (e.g. `"rq_lock"`, `"mm_mmap_lock"`).
    pub lock_id: String,
    /// Primitive kind.
    pub kind: KernelLockKind,
    /// 1-bit exclusive write/mutex/spinlock held flag (`BV1`).
    pub writer_held: Term,
    /// Active reader count (`BV32`) for reader-writer locks.
    pub reader_count: Term,
    /// Sequence counter (`BV64`, odd = writer active, even = stable) for `seqlock_t`.
    pub seq_count: Term,
}

impl KernelLockState {
    /// Creates an initially unlocked kernel lock instance.
    pub fn new(lock_id: impl Into<String>, kind: KernelLockKind) -> Self {
        Self {
            lock_id: lock_id.into(),
            kind,
            writer_held: Term::bv_lit(0, 1),
            reader_count: Term::bv_lit(0, 32),
            seq_count: Term::bv_lit(0, 64),
        }
    }
}

/// Deterministic kernel lock dependency graph (modeling Linux `lockdep`).
///
/// Tracks observed lock nesting edges `A -> B` ("acquired B while holding A").
/// Any cycle in the directed dependency graph indicates a potential AB-BA deadlock
/// (`LockOrderViolation`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockDepGraph {
    /// Registered lock instances keyed deterministically by `lock_id`.
    pub locks: BTreeMap<String, KernelLockState>,
    /// Currently held lock stack on the active execution path (in acquisition order).
    pub held_stack: Vec<String>,
    /// Directed lock-order edges `outer_lock -> {inner_locks}` (deterministic `BTreeMap`/`BTreeSet`).
    pub order_edges: BTreeMap<String, BTreeSet<String>>,
}

impl LockDepGraph {
    /// Creates an empty lock dependency tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a kernel lock class.
    pub fn register_lock(&mut self, lock_id: impl Into<String>, kind: KernelLockKind) {
        let id = lock_id.into();
        self.locks
            .insert(id.clone(), KernelLockState::new(id, kind));
    }

    /// Models acquiring `lock_id` exclusively under `ctx` and `path_cond`:
    /// - Rejects self-deadlock (double acquisition of non-recursive lock).
    /// - Rejects sleeping lock acquisition (`Mutex`/`RwSemaphore`/`PerCpuRwMutex`) when
    ///   preemption/IRQs are disabled or a spinlock is already held (`might_sleep` check).
    /// - Records `held -> lock_id` order edges and checks for lock-order inversion cycles.
    pub fn acquire_exclusive(
        &mut self,
        lock_id: &str,
        ctx: &PreemptIrqContext,
        path_cond: &Formula,
    ) -> Formula {
        let Some(kind) = self.locks.get(lock_id).map(|l| l.kind) else {
            return Formula::False;
        };

        let self_deadlock = self.held_stack.iter().any(|h| h == lock_id);
        for outer in &self.held_stack {
            if outer != lock_id {
                self.order_edges
                    .entry(outer.clone())
                    .or_default()
                    .insert(lock_id.to_string());
            }
        }
        let has_cycle = self.has_lock_order_cycle();

        let sleep_ok = if kind.may_sleep() {
            let holding_atomic_lock = self
                .held_stack
                .iter()
                .any(|h| self.locks.get(h).is_some_and(|l| l.kind.enters_atomic()));
            if holding_atomic_lock {
                Formula::False
            } else {
                Formula::negate(ctx.is_migration_disabled())
            }
        } else {
            Formula::True
        };

        if let Some(lock) = self.locks.get_mut(lock_id) {
            lock.writer_held = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(Term::bv_lit(1, 1)),
                Box::new(lock.writer_held.clone()),
            );
            if kind == KernelLockKind::SeqLock {
                let inc = Term::BVAdd(
                    Box::new(lock.seq_count.clone()),
                    Box::new(Term::bv_lit(1, 64)),
                );
                lock.seq_count = Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(inc),
                    Box::new(lock.seq_count.clone()),
                );
            }
        }
        self.held_stack.push(lock_id.to_string());

        let order_ok = if self_deadlock || has_cycle {
            Formula::False
        } else {
            Formula::True
        };
        Formula::implies(path_cond.clone(), Formula::and(vec![order_ok, sleep_ok]))
    }

    /// Models releasing `lock_id` exclusively, checking the lock was actually held.
    pub fn release_exclusive(&mut self, lock_id: &str, path_cond: &Formula) -> Formula {
        let pos = self.held_stack.iter().rposition(|h| h == lock_id);
        let Some(idx) = pos else {
            return Formula::implies(path_cond.clone(), Formula::False);
        };
        self.held_stack.remove(idx);

        if let Some(lock) = self.locks.get_mut(lock_id) {
            let was_held = Formula::eq(lock.writer_held.clone(), Term::bv_lit(1, 1));
            lock.writer_held = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(Term::bv_lit(0, 1)),
                Box::new(lock.writer_held.clone()),
            );
            if lock.kind == KernelLockKind::SeqLock {
                let inc = Term::BVAdd(
                    Box::new(lock.seq_count.clone()),
                    Box::new(Term::bv_lit(1, 64)),
                );
                lock.seq_count = Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(inc),
                    Box::new(lock.seq_count.clone()),
                );
            }
            Formula::implies(path_cond.clone(), was_held)
        } else {
            Formula::False
        }
    }

    /// Deterministic DFS cycle check across the directed lock dependency graph (`BTreeMap`/`BTreeSet`).
    pub fn has_lock_order_cycle(&self) -> bool {
        let mut permanent = BTreeSet::new();
        let mut temporary = BTreeSet::new();

        for node in self.order_edges.keys() {
            if !permanent.contains(node) && self.dfs_cycle(node, &mut temporary, &mut permanent) {
                return true;
            }
        }
        false
    }

    fn dfs_cycle(
        &self,
        node: &str,
        temporary: &mut BTreeSet<String>,
        permanent: &mut BTreeSet<String>,
    ) -> bool {
        temporary.insert(node.to_string());
        if let Some(neighbors) = self.order_edges.get(node) {
            for next in neighbors {
                if temporary.contains(next) {
                    return true;
                }
                if !permanent.contains(next) && self.dfs_cycle(next, temporary, permanent) {
                    return true;
                }
            }
        }
        temporary.remove(node);
        permanent.insert(node.to_string());
        false
    }
}

/// Ownership domain of a Linux streaming DMA buffer (`DMA_TO_DEVICE` / `DMA_FROM_DEVICE` / `BIDIRECTIONAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum DmaOwner {
    /// Buffer is unmapped or owned by the CPU (safe for CPU loads/stores, unsafe for device DMA).
    Cpu = 0,
    /// Buffer is owned by the peripheral DMA engine (CPU access without `dma_sync_single_for_cpu` violates coherence).
    Device = 1,
}

/// Symbolic streaming DMA buffer state tracking ownership across CPU and peripheral devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DmaBufferState {
    /// Logical DMA mapping identifier.
    pub buffer_id: u64,
    /// 64-bit DMA bus address (`BV64`).
    pub dma_addr: Term,
    /// Mapping length in bytes (`BV64`).
    pub length: Term,
    /// 1-bit mapped status (`1` = mapped via `dma_map_single`, `0` = unmapped).
    pub is_mapped: Term,
    /// 1-bit ownership flag (`0` = CPU owns buffer, `1` = Device owns buffer).
    pub owner: Term,
}

impl DmaBufferState {
    /// Models `dma_map_single(addr, len)` which transfers initial ownership to the device (`owner = 1`).
    pub fn dma_map_single(buffer_id: u64, dma_addr: Term, length: Term) -> Self {
        Self {
            buffer_id,
            dma_addr,
            length,
            is_mapped: Term::bv_lit(1, 1),
            owner: Term::bv_lit(u128::from(DmaOwner::Device as u8), 1),
        }
    }

    /// Models `dma_sync_single_for_cpu()`: transfers buffer ownership back to the CPU (`owner = 0`).
    pub fn dma_sync_for_cpu(&mut self, path_cond: &Formula) -> Formula {
        let mapped = Formula::eq(self.is_mapped.clone(), Term::bv_lit(1, 1));
        self.owner = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(u128::from(DmaOwner::Cpu as u8), 1)),
            Box::new(self.owner.clone()),
        );
        Formula::implies(path_cond.clone(), mapped)
    }

    /// Models `dma_sync_single_for_device()`: hands buffer ownership back to the DMA engine (`owner = 1`).
    pub fn dma_sync_for_device(&mut self, path_cond: &Formula) -> Formula {
        let mapped = Formula::eq(self.is_mapped.clone(), Term::bv_lit(1, 1));
        self.owner = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(u128::from(DmaOwner::Device as u8), 1)),
            Box::new(self.owner.clone()),
        );
        Formula::implies(path_cond.clone(), mapped)
    }

    /// Models `dma_unmap_single()`: unmaps DMA buffer and returns ownership to CPU.
    pub fn dma_unmap_single(&mut self, path_cond: &Formula) -> Formula {
        let mapped = Formula::eq(self.is_mapped.clone(), Term::bv_lit(1, 1));
        self.is_mapped = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(0, 1)),
            Box::new(self.is_mapped.clone()),
        );
        self.owner = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(Term::bv_lit(u128::from(DmaOwner::Cpu as u8), 1)),
            Box::new(self.owner.clone()),
        );
        Formula::implies(path_cond.clone(), mapped)
    }

    /// Asserts that a CPU load/store to this DMA buffer is coherent: either the buffer is unmapped
    /// OR ownership was synced to the CPU (`owner == 0`).
    pub fn safe_cpu_access(&self) -> Formula {
        let unmapped = Formula::eq(self.is_mapped.clone(), Term::bv_lit(0, 1));
        let cpu_owned = Formula::eq(
            self.owner.clone(),
            Term::bv_lit(u128::from(DmaOwner::Cpu as u8), 1),
        );
        Formula::or(vec![unmapped, cpu_owned])
    }

    /// Asserts that triggering a peripheral DMA transfer is coherent: buffer is mapped AND
    /// ownership has been handed to the device (`owner == 1`).
    pub fn safe_device_dma(&self) -> Formula {
        Formula::and(vec![
            Formula::eq(self.is_mapped.clone(), Term::bv_lit(1, 1)),
            Formula::eq(
                self.owner.clone(),
                Term::bv_lit(u128::from(DmaOwner::Device as u8), 1),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_lockdep_abba_cycle_and_sleeping_in_atomic() {
        let mut g = LockDepGraph::new();
        g.register_lock("lock_a", KernelLockKind::Spinlock);
        g.register_lock("lock_b", KernelLockKind::Spinlock);
        g.register_lock("sleep_mtx", KernelLockKind::Mutex);

        let ctx = PreemptIrqContext::new_task(0);
        let env: HashMap<String, ModelValue> = HashMap::new();

        // Path 1: A -> B (valid)
        assert_eq!(
            eval_formula(&g.acquire_exclusive("lock_a", &ctx, &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&g.acquire_exclusive("lock_b", &ctx, &Formula::True), &env),
            Ok(true)
        );
        // Acquiring a sleeping mutex while holding a spinlock must fail!
        assert_eq!(
            eval_formula(
                &g.acquire_exclusive("sleep_mtx", &ctx, &Formula::True),
                &env
            ),
            Ok(false)
        );
        assert_eq!(
            eval_formula(&g.release_exclusive("sleep_mtx", &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&g.release_exclusive("lock_b", &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&g.release_exclusive("lock_a", &Formula::True), &env),
            Ok(true)
        );

        // Path 2: B -> A creates AB-BA cycle -> LockOrderViolation!
        assert_eq!(
            eval_formula(&g.acquire_exclusive("lock_b", &ctx, &Formula::True), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&g.acquire_exclusive("lock_a", &ctx, &Formula::True), &env),
            Ok(false)
        );
        assert!(g.has_lock_order_cycle());
    }

    #[test]
    fn test_dma_ownership_consistency() {
        let env: HashMap<String, ModelValue> = HashMap::new();
        let mut buf = DmaBufferState::dma_map_single(
            1,
            Term::bv_lit(0x8000_0000, 64),
            Term::bv_lit(4096, 64),
        );

        // Right after dma_map_single, device owns buffer -> CPU access violates DMA consistency!
        assert_eq!(eval_formula(&buf.safe_device_dma(), &env), Ok(true));
        assert_eq!(eval_formula(&buf.safe_cpu_access(), &env), Ok(false));

        // After dma_sync_single_for_cpu, CPU may access, device may NOT.
        assert_eq!(
            eval_formula(&buf.dma_sync_for_cpu(&Formula::True), &env),
            Ok(true)
        );
        assert_eq!(eval_formula(&buf.safe_cpu_access(), &env), Ok(true));
        assert_eq!(eval_formula(&buf.safe_device_dma(), &env), Ok(false));

        // Hand back to device before triggering hardware transfer.
        assert_eq!(
            eval_formula(&buf.dma_sync_for_device(&Formula::True), &env),
            Ok(true)
        );
        assert_eq!(eval_formula(&buf.safe_device_dma(), &env), Ok(true));
    }
}
