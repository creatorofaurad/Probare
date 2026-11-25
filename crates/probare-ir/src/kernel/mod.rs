//! Linux kernel formal verification IR models for Vector B.
//!
//! Provides composable QF_BV / QF_ABV state machines and safety predicates for:
//! - 4-level and 5-level hardware page tables, KPTI, and TLB shootdowns ([`page_table`])
//! - SLUB / SLAB allocators and the 15 `kmalloc` caches ([`slab`])
//! - `vmalloc` / `vmap` / `vmap_stack` virtual memory mappings ([`vmalloc`])
//! - x86-64, ARM64, RISC-V, and LKMM memory ordering barriers ([`ordering`])
//! - RCU grace periods, dynticks, stalls, and deferred callbacks ([`rcu`])
//! - Preemptible kernel contexts, per-CPU variables, and IRQ reentrancy ([`percpu`])

/// Kernel lock hierarchy (lockdep cycle detection) and DMA ownership consistency models.
pub mod locks;
/// Memory ordering and hardware barrier models (x86-64, ARM64, RISC-V, LKMM).
pub mod ordering;
/// Hardware 4-level and 5-level page table model with KPTI and TLB coherence.
pub mod page_table;
/// Preemptible kernel context, per-CPU variable isolation, and IRQ reentrancy model.
pub mod percpu;
/// Linux RCU read-side critical section, grace-period, and stall model.
pub mod rcu;
/// Linux SLUB / SLAB allocator and `kmalloc` bucket model.
pub mod slab;
/// Linux `vmalloc` / `vmap` / `vmap_stack` model.
pub mod vmalloc;

pub use locks::{DmaBufferState, DmaOwner, KernelLockKind, KernelLockState, LockDepGraph};
pub use ordering::{
    arch_preserves_ppo, ArchMemoryModel, MemoryBarrierKind, MemoryEvent, MemoryOrderingGraph,
};
pub use page_table::{
    p4d_index, p5d_index, page_offset_4k, pmd_index, pte_flag_clear, pte_flag_set, pte_index,
    pte_phys_frame, pud_index, safe_page_table_entry, PageAccess, PageMapping, PageTableState,
    PageWalkResult, PagingMode, PAGE_SIZE_1G, PAGE_SIZE_2M, PAGE_SIZE_4K, PTE_ACCESSED, PTE_DIRTY,
    PTE_GLOBAL, PTE_HUGE_OR_PAT, PTE_HUGE_PAT, PTE_NX, PTE_PCD, PTE_PHYS_ADDR_MASK, PTE_PRESENT,
    PTE_PWT, PTE_RESERVED_MASK, PTE_STICKY, PTE_USER, PTE_WRITABLE,
};
pub use percpu::{PerCpuModel, PerCpuVar, PreemptIrqContext};
pub use rcu::{RcuCallback, RcuCpuState, RcuState, DEFAULT_RCU_STALL_THRESHOLD};
pub use slab::{
    kmalloc_bucket_for_size, KernelSlabState, SlabCache, SlabFlavor, SlabObject,
    KMALLOC_CACHE_SIZES, KMALLOC_MAX_STANDARD_SIZE, SLAB_MIN_OBJECT_SIZE,
};
pub use vmalloc::{VmallocRegion, VmallocState, DEFAULT_VMALLOC_END, DEFAULT_VMALLOC_START};

/// Canonical classification of the 8 Linux kernel-specific verification obligations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KernelObligationKind {
    /// PTE/PMD/PUD/P4D/P5D structural or permission corruption.
    PageTableCorruption,
    /// SLUB/SLAB freelist cycle, dangling pointer, double-free, or invalid object size.
    SlabCorruption,
    /// CPU stalled inside RCU read-side critical section exceeding `2 * RCU_TL_QQS`.
    RcuStall,
    /// Non-shared IRQ handler re-entered while already active.
    IrqReentry,
    /// `preempt_count()` decremented below zero.
    PreemptCountUnderflow,
    /// Per-CPU variable accessed from wrong CPU or while migration-enabled.
    PerCpuAccessViolation,
    /// Lock dependency graph cycle (lock-order inversion / deadlock).
    LockOrderViolation,
    /// DMA buffer accessed without required `dma_sync_single_for_*` / DMA barrier.
    DmaConsistencyViolation,
}

impl KernelObligationKind {
    /// All 8 kernel-specific obligation kinds in deterministic canonical order.
    pub const ALL: [KernelObligationKind; 8] = [
        Self::PageTableCorruption,
        Self::SlabCorruption,
        Self::RcuStall,
        Self::IrqReentry,
        Self::PreemptCountUnderflow,
        Self::PerCpuAccessViolation,
        Self::LockOrderViolation,
        Self::DmaConsistencyViolation,
    ];

    /// Maps this obligation kind to the canonical `.pch` v3 [`probare_core::PchBugType`].
    pub const fn to_pch_bug_type(self) -> probare_core::PchBugType {
        match self {
            Self::PageTableCorruption => probare_core::PchBugType::PageTableCorruption,
            Self::SlabCorruption => probare_core::PchBugType::SlabCorruption,
            Self::RcuStall => probare_core::PchBugType::RcuStall,
            Self::IrqReentry => probare_core::PchBugType::IrqReentry,
            Self::PreemptCountUnderflow => probare_core::PchBugType::PreemptCountUnderflow,
            Self::PerCpuAccessViolation => probare_core::PchBugType::PerCpuAccessViolation,
            Self::LockOrderViolation => probare_core::PchBugType::LockOrderViolation,
            Self::DmaConsistencyViolation => probare_core::PchBugType::DmaConsistencyViolation,
        }
    }
}
