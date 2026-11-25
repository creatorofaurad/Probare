//! Linux Kernel Memory Model (LKMM) and hardware barrier ordering semantics in `probare-ir`.
//!
//! Encodes `READ_ONCE`, `WRITE_ONCE`, `smp_rmb`/`smp_wmb`/`smp_mb`, `dma_rmb`/`dma_wmb`/`dma_mb`,
//! `cpu_relax`, x86-64 barriers (`mfence`/`sfence`/`lfence`/`cmpxchg`/`xchg`), ARM64 barriers
//! (`dmb ish`/`dmb ishld`/`dmb ishst`/`dsb`/`isb`), and RISC-V fences (`fence`/`fence.i`/`fence.tso`)
//! into QF_BV happens-before / coherence timestamp constraints.

use std::collections::BTreeMap;

use crate::{Formula, Sort, Term};

/// Hardware / kernel memory consistency architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArchMemoryModel {
    /// x86-64 Total Store Order (only Store -> Load may reorder without full fence).
    X86Tso,
    /// ARM64 weak memory model (arbitrary reordering unless constrained by `dmb`/`dsb`/deps).
    Arm64Weak,
    /// RISC-V Weak Memory Ordering (RVWMO).
    RiscVRvwmo,
    /// Portable Linux Kernel Memory Model (conservative weakest-common-denominator).
    LinuxLkmm,
}

/// Memory ordering primitive or hardware fence instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryBarrierKind {
    /// Linux `READ_ONCE()` volatile untorn load.
    ReadOnce,
    /// Linux `WRITE_ONCE()` volatile untorn store.
    WriteOnce,
    /// Linux `smp_rmb()` (Load -> Load barrier).
    SmpRmb,
    /// Linux `smp_wmb()` (Store -> Store barrier).
    SmpWmb,
    /// Linux `smp_mb()` (full memory barrier).
    SmpMb,
    /// Linux `dma_rmb()` (device-to-CPU Load -> Load DMA barrier).
    DmaRmb,
    /// Linux `dma_wmb()` (CPU-to-device Store -> Store DMA barrier).
    DmaWmb,
    /// Linux `dma_mb()` (full CPU/DMA barrier).
    DmaMb,
    /// Linux `cpu_relax()` spin-loop hint (compiler barrier, no HW ordering).
    CpuRelax,
    /// x86 `mfence` (full barrier).
    X86Mfence,
    /// x86 `sfence` (Store -> Store barrier).
    X86Sfence,
    /// x86 `lfence` (Load -> Load + speculation serialization barrier).
    X86Lfence,
    /// x86 `LOCK CMPXCHG` (implicit full barrier).
    X86Cmpxchg,
    /// x86 `XCHG` (implicit full barrier).
    X86Xchg,
    /// ARM64 `dmb ish` (inner-shareable full barrier).
    Arm64DmbIsh,
    /// ARM64 `dmb ishld` (inner-shareable Load -> Load/Store barrier).
    Arm64DmbIshld,
    /// ARM64 `dmb ishst` (inner-shareable Store -> Store barrier).
    Arm64DmbIshst,
    /// ARM64 `dsb` (data synchronization barrier, orders DMA/MMIO completion).
    Arm64Dsb,
    /// ARM64 `isb` (instruction synchronization barrier).
    Arm64Isb,
    /// RISC-V `fence rw, rw` (full barrier).
    RiscVFence,
    /// RISC-V `fence.i` (instruction-fetch fence).
    RiscVFenceI,
    /// RISC-V `fence.tso` (Load -> Load/Store + Store -> Store barrier).
    RiscVFenceTso,
}

impl MemoryBarrierKind {
    /// Returns `true` iff this barrier enforces ordering between a preceding access
    /// (`prev_is_write`) and a subsequent access (`next_is_write`).
    pub const fn orders_pair(self, prev_is_write: bool, next_is_write: bool) -> bool {
        match self {
            Self::SmpMb
            | Self::DmaMb
            | Self::X86Mfence
            | Self::X86Cmpxchg
            | Self::X86Xchg
            | Self::Arm64DmbIsh
            | Self::Arm64Dsb
            | Self::RiscVFence => true,
            Self::SmpRmb | Self::DmaRmb | Self::X86Lfence => !prev_is_write && !next_is_write,
            Self::SmpWmb | Self::DmaWmb | Self::X86Sfence | Self::Arm64DmbIshst => {
                prev_is_write && next_is_write
            }
            Self::Arm64DmbIshld => !prev_is_write,
            Self::RiscVFenceTso => !prev_is_write || next_is_write,
            Self::ReadOnce
            | Self::WriteOnce
            | Self::CpuRelax
            | Self::Arm64Isb
            | Self::RiscVFenceI => false,
        }
    }

    /// Returns `true` if this barrier provides DMA visibility ordering between CPU and peripheral.
    pub const fn is_dma_capable(self) -> bool {
        matches!(
            self,
            Self::DmaRmb
                | Self::DmaWmb
                | Self::DmaMb
                | Self::SmpMb
                | Self::X86Mfence
                | Self::X86Sfence
                | Self::X86Lfence
                | Self::Arm64Dsb
                | Self::RiscVFence
        )
    }
}

/// Returns `true` if `arch` preserves program order natively for `(prev_is_write, next_is_write)`
/// on distinct addresses without an explicit barrier.
pub const fn arch_preserves_ppo(
    arch: ArchMemoryModel,
    prev_is_write: bool,
    next_is_write: bool,
) -> bool {
    match arch {
        // x86-TSO only allows Store -> Load to reorder on distinct addresses.
        ArchMemoryModel::X86Tso => !prev_is_write || next_is_write,
        // Weak architectures require explicit barriers or dependencies.
        ArchMemoryModel::Arm64Weak | ArchMemoryModel::RiscVRvwmo | ArchMemoryModel::LinuxLkmm => {
            false
        }
    }
}

/// A single symbolic memory event in an execution graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryEvent {
    /// Deterministic global event identifier.
    pub event_id: u32,
    /// Executing CPU / hardware thread ID.
    pub cpu_id: u32,
    /// Symbolic 64-bit target address (`BV64`).
    pub addr: Term,
    /// Symbolic byte width of the access (`1, 2, 4, 8`).
    pub size_bytes: u32,
    /// `true` for store/write, `false` for load/read.
    pub is_write: bool,
    /// Whether emitted via `READ_ONCE`/`WRITE_ONCE` (volatile untorn access).
    pub is_once: bool,
    /// Symbolic 32-bit global happens-before timestamp (`BV32`).
    pub timestamp: Term,
}

/// Symbolic happens-before / coherence ordering graph over bounded [`MemoryEvent`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryOrderingGraph {
    /// Target hardware memory model.
    pub arch: ArchMemoryModel,
    /// Registered memory events keyed deterministically by `event_id`.
    pub events: BTreeMap<u32, MemoryEvent>,
    /// Directed ordering edges `(src_event_id, dst_event_id)` enforced by PPO, barriers, `rf`, or `co`.
    pub edges: Vec<(u32, u32)>,
}

impl MemoryOrderingGraph {
    /// Creates an empty memory ordering graph under `arch`.
    pub fn new(arch: ArchMemoryModel) -> Self {
        Self {
            arch,
            events: BTreeMap::new(),
            edges: Vec::new(),
        }
    }

    /// Registers a memory access event with a deterministic timestamp variable `hb_ts_<id>`.
    pub fn add_event(
        &mut self,
        event_id: u32,
        cpu_id: u32,
        addr: Term,
        size_bytes: u32,
        is_write: bool,
        is_once: bool,
    ) {
        let ev = MemoryEvent {
            event_id,
            cpu_id,
            addr,
            size_bytes,
            is_write,
            is_once,
            timestamp: Term::var(format!("hb_ts_{event_id}"), Sort::bitvec(32)),
        };
        self.events.insert(event_id, ev);
    }

    /// Adds a program-order edge between `prev_id` and `next_id` if enforced by `arch` or `barrier`.
    pub fn record_program_pair(
        &mut self,
        prev_id: u32,
        next_id: u32,
        barrier: Option<MemoryBarrierKind>,
    ) -> bool {
        let Some(prev) = self.events.get(&prev_id) else {
            return false;
        };
        let Some(next) = self.events.get(&next_id) else {
            return false;
        };
        let ordered = arch_preserves_ppo(self.arch, prev.is_write, next.is_write)
            || barrier.is_some_and(|b| b.orders_pair(prev.is_write, next.is_write));
        if ordered {
            self.edges.push((prev_id, next_id));
        }
        ordered
    }

    /// Records a cross-thread reads-from (`rf`) or coherence (`co`) edge `(writer -> reader/next_writer)`.
    pub fn add_cross_thread_edge(&mut self, src_id: u32, dst_id: u32) {
        self.edges.push((src_id, dst_id));
    }

    /// Emits the QF_BV acyclicity formula asserting a strict topological timestamp order over all edges.
    ///
    /// Every edge `(u -> v)` requires `ts(u) < ts(v)` (unsigned 32-bit); any cycle is UNSAT.
    pub fn ordering_constraints(&self) -> Formula {
        let mut constraints = Vec::with_capacity(self.edges.len());
        for &(u, v) in &self.edges {
            if let (Some(eu), Some(ev)) = (self.events.get(&u), self.events.get(&v)) {
                constraints.push(Formula::BvULt(
                    Box::new(eu.timestamp.clone()),
                    Box::new(ev.timestamp.clone()),
                ));
            }
        }
        Formula::and(constraints)
    }

    /// Asserts that `READ_ONCE`/`WRITE_ONCE` accesses are naturally aligned (`1, 2, 4, 8` bytes)
    /// so hardware executes them atomically without load/store tearing.
    pub fn safe_no_tearing(ev: &MemoryEvent) -> Formula {
        if !ev.is_once {
            return Formula::True;
        }
        if !matches!(ev.size_bytes, 1 | 2 | 4 | 8) {
            return Formula::False;
        }
        let align_mask = u128::from(ev.size_bytes - 1);
        Formula::eq(
            Term::BVAnd(
                Box::new(ev.addr.clone()),
                Box::new(Term::bv_lit(align_mask, 64)),
            ),
            Term::bv_lit(0, 64),
        )
    }

    /// Asserts that a DMA buffer write (`cpu_write_id`) is separated from a device descriptor
    /// publication (`doorbell_write_id`) by a DMA-capable write barrier (`dma_wmb`/`dma_mb`/`dsb`).
    pub fn safe_dma_sync_order(
        &self,
        cpu_write_id: u32,
        doorbell_write_id: u32,
        barrier: Option<MemoryBarrierKind>,
    ) -> Formula {
        let Some(b) = barrier else {
            return Formula::False;
        };
        if !(b.is_dma_capable() && b.orders_pair(true, true)) {
            return Formula::False;
        }
        match (
            self.events.get(&cpu_write_id),
            self.events.get(&doorbell_write_id),
        ) {
            (Some(w1), Some(w2)) => Formula::BvULt(
                Box::new(w1.timestamp.clone()),
                Box::new(w2.timestamp.clone()),
            ),
            _ => Formula::False,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_barrier_ordering_matrix() {
        assert!(MemoryBarrierKind::SmpMb.orders_pair(true, false));
        assert!(!MemoryBarrierKind::SmpWmb.orders_pair(true, false));
        assert!(MemoryBarrierKind::SmpWmb.orders_pair(true, true));
        assert!(MemoryBarrierKind::SmpRmb.orders_pair(false, false));
        assert!(MemoryBarrierKind::Arm64DmbIshld.orders_pair(false, true));
        assert!(!MemoryBarrierKind::Arm64DmbIshld.orders_pair(true, true));
        assert!(MemoryBarrierKind::RiscVFenceTso.orders_pair(true, true));
        assert!(!MemoryBarrierKind::RiscVFenceTso.orders_pair(true, false));
        assert!(arch_preserves_ppo(ArchMemoryModel::X86Tso, true, true));
        assert!(!arch_preserves_ppo(ArchMemoryModel::X86Tso, true, false));
        assert!(!arch_preserves_ppo(ArchMemoryModel::Arm64Weak, true, true));
    }

    #[test]
    fn test_no_tearing_and_dma_barrier_checks() {
        let mut g = MemoryOrderingGraph::new(ArchMemoryModel::Arm64Weak);
        g.add_event(1, 0, Term::bv_lit(0x1008, 64), 8, true, true);
        g.add_event(2, 0, Term::bv_lit(0x2000, 64), 4, true, true);

        let env: HashMap<String, ModelValue> = HashMap::new();
        let ev1 = match g.events.get(&1) {
            Some(e) => e,
            None => panic!("missing event 1"),
        };
        assert_eq!(
            eval_formula(&MemoryOrderingGraph::safe_no_tearing(ev1), &env),
            Ok(true)
        );

        let unaligned = MemoryEvent {
            event_id: 3,
            cpu_id: 0,
            addr: Term::bv_lit(0x1003, 64),
            size_bytes: 8,
            is_write: true,
            is_once: true,
            timestamp: Term::bv_lit(3, 32),
        };
        assert_eq!(
            eval_formula(&MemoryOrderingGraph::safe_no_tearing(&unaligned), &env),
            Ok(false)
        );

        // Without DMA barrier, safe_dma_sync_order is strictly False.
        assert_eq!(g.safe_dma_sync_order(1, 2, None), Formula::False);
        // With dma_wmb, produces strict timestamp ordering formula.
        assert_ne!(
            g.safe_dma_sync_order(1, 2, Some(MemoryBarrierKind::DmaWmb)),
            Formula::False
        );
    }
}
