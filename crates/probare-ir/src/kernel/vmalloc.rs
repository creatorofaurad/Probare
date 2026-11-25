//! Linux `vmalloc` / `vmap` / `vmap_stack` virtual memory model for `probare-ir`.
//!
//! Models non-contiguous physical pages mapped into the kernel `vmalloc` virtual
//! address window, `vmap`/`vunmap`/`vmalloc`/`vfree` transitions, and per-CPU
//! `vmap_stack` allocations protected by unmapped guard pages.

use std::collections::BTreeMap;

use crate::kernel::page_table::PAGE_SIZE_4K;
use crate::{Formula, Term};

/// Canonical x86-64 Linux `vmalloc` virtual range start (`0xffff_c900_0000_0000`).
pub const DEFAULT_VMALLOC_START: u64 = 0xffff_c900_0000_0000;
/// Canonical x86-64 Linux `vmalloc` virtual range end (`0xffff_e8ff_ffff_ffff`).
pub const DEFAULT_VMALLOC_END: u64 = 0xffff_e8ff_ffff_ffff;

/// A single `vmalloc` / `vmap` / `vmap_stack` virtual mapping entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmallocRegion {
    /// Logical identifier of this mapping.
    pub region_id: u64,
    /// Page-aligned base virtual address of usable mapped memory.
    pub va_start: u64,
    /// Usable mapped size in bytes (non-zero multiple of `PAGE_SIZE_4K`).
    pub va_size: u64,
    /// Guard page size placed directly below `va_start` (always `>= PAGE_SIZE_4K` for `vmap_stack`).
    pub lower_guard_bytes: u64,
    /// Guard page size placed directly above `va_start + va_size`.
    pub upper_guard_bytes: u64,
    /// Ordered list of physical 4 KiB page frame terms backing this virtual range (`BV64`).
    pub phys_pages: Vec<Term>,
    /// 1-bit active mapping flag (`1` = currently mapped, `0` = `vunmap`/`vfree`'d).
    pub is_mapped: Term,
    /// Whether this region is a kernel per-CPU `vmap_stack`.
    pub is_vmap_stack: bool,
    /// Optional owning CPU for `vmap_stack` regions.
    pub owner_cpu: Option<u32>,
}

impl VmallocRegion {
    /// Total virtual reservation start including lower guard page.
    pub const fn reserved_start(&self) -> u64 {
        self.va_start.saturating_sub(self.lower_guard_bytes)
    }

    /// Total virtual reservation exclusive end including upper guard page.
    pub const fn reserved_end(&self) -> u64 {
        self.va_start
            .saturating_add(self.va_size)
            .saturating_add(self.upper_guard_bytes)
    }
}

/// Bounded symbolic `vmalloc` / `vmap` state table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmallocState {
    /// Inclusive lower bound of the kernel `vmalloc` aperture.
    pub vmalloc_start: u64,
    /// Inclusive upper bound of the kernel `vmalloc` aperture.
    pub vmalloc_end: u64,
    /// Deterministic bump cursor for allocating fresh non-overlapping virtual regions.
    pub next_va_cursor: u64,
    /// Active and historical `vmalloc` regions sorted deterministically by `region_id`.
    pub regions: BTreeMap<u64, VmallocRegion>,
    next_region_id: u64,
}

impl Default for VmallocState {
    fn default() -> Self {
        Self::new(DEFAULT_VMALLOC_START, DEFAULT_VMALLOC_END)
    }
}

impl VmallocState {
    /// Creates an empty `vmalloc` state spanning `[vmalloc_start, vmalloc_end]`.
    pub fn new(vmalloc_start: u64, vmalloc_end: u64) -> Self {
        Self {
            vmalloc_start,
            vmalloc_end,
            next_va_cursor: vmalloc_start.saturating_add(PAGE_SIZE_4K),
            regions: BTreeMap::new(),
            next_region_id: 1,
        }
    }

    /// Models `vmalloc(size)` / `vmap(pages)`, installing a mapped region with an upper guard page.
    pub fn vmalloc_map(&mut self, num_pages: u64, phys_pages: Vec<Term>) -> u64 {
        let va_size = num_pages.max(1).saturating_mul(PAGE_SIZE_4K);
        let va_start = self.next_va_cursor;
        let id = self.next_region_id;
        self.next_region_id = self.next_region_id.saturating_add(1);
        let region = VmallocRegion {
            region_id: id,
            va_start,
            va_size,
            lower_guard_bytes: 0,
            upper_guard_bytes: PAGE_SIZE_4K,
            phys_pages,
            is_mapped: Term::bv_lit(1, 1),
            is_vmap_stack: false,
            owner_cpu: None,
        };
        self.next_va_cursor = region.reserved_end().saturating_add(PAGE_SIZE_4K);
        self.regions.insert(id, region);
        id
    }

    /// Models `vmap_stack` allocation for `cpu_id` with mandatory lower and upper 4 KiB guard pages.
    pub fn vmap_stack_alloc(
        &mut self,
        cpu_id: u32,
        stack_pages: u64,
        phys_pages: Vec<Term>,
    ) -> u64 {
        let va_size = stack_pages.max(1).saturating_mul(PAGE_SIZE_4K);
        let lower_guard_bytes = PAGE_SIZE_4K;
        let va_start = self.next_va_cursor.saturating_add(lower_guard_bytes);
        let id = self.next_region_id;
        self.next_region_id = self.next_region_id.saturating_add(1);
        let region = VmallocRegion {
            region_id: id,
            va_start,
            va_size,
            lower_guard_bytes,
            upper_guard_bytes: PAGE_SIZE_4K,
            phys_pages,
            is_mapped: Term::bv_lit(1, 1),
            is_vmap_stack: true,
            owner_cpu: Some(cpu_id),
        };
        self.next_va_cursor = region.reserved_end().saturating_add(PAGE_SIZE_4K);
        self.regions.insert(id, region);
        id
    }

    /// Models `vunmap` / `vfree` of `region_id` under `path_cond`, returning the double-unmap guard.
    pub fn vunmap(&mut self, region_id: u64, path_cond: &Formula) -> Formula {
        match self.regions.get_mut(&region_id) {
            Some(region) => {
                let was_mapped = Formula::eq(region.is_mapped.clone(), Term::bv_lit(1, 1));
                let safety = Formula::implies(path_cond.clone(), was_mapped);
                region.is_mapped = Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(Term::bv_lit(0, 1)),
                    Box::new(region.is_mapped.clone()),
                );
                safety
            }
            None => Formula::False,
        }
    }

    /// Asserts that an access to `[addr, addr + width)` lies strictly inside some currently mapped
    /// `vmalloc` region and never touches a `vmap_stack` guard page.
    pub fn safe_vmalloc_access(&self, addr: &Term, width_bytes: u64) -> Formula {
        let end = Term::BVAdd(
            Box::new(addr.clone()),
            Box::new(Term::bv_lit(u128::from(width_bytes), 64)),
        );
        let no_wrap = Formula::BvUGe(Box::new(end.clone()), Box::new(addr.clone()));

        let mut in_any_mapped = Vec::with_capacity(self.regions.len());
        for region in self.regions.values() {
            let start_t = Term::bv_lit(u128::from(region.va_start), 64);
            let end_t = Term::bv_lit(
                u128::from(region.va_start.saturating_add(region.va_size)),
                64,
            );
            let mapped = Formula::eq(region.is_mapped.clone(), Term::bv_lit(1, 1));
            let in_bounds = Formula::and(vec![
                mapped,
                Formula::BvUGe(Box::new(addr.clone()), Box::new(start_t)),
                Formula::BvULe(Box::new(end.clone()), Box::new(end_t)),
            ]);
            in_any_mapped.push(in_bounds);
        }

        Formula::and(vec![no_wrap, Formula::or(in_any_mapped)])
    }

    /// Asserts that `sp` does NOT spill into the lower guard page of any `vmap_stack` region.
    pub fn safe_vmap_stack_guard(&self, sp: &Term) -> Formula {
        let mut checks = Vec::new();
        for region in self.regions.values() {
            if !region.is_vmap_stack || region.lower_guard_bytes == 0 {
                continue;
            }
            let guard_start = Term::bv_lit(u128::from(region.reserved_start()), 64);
            let guard_end = Term::bv_lit(u128::from(region.va_start), 64);
            let in_guard = Formula::and(vec![
                Formula::BvUGe(Box::new(sp.clone()), Box::new(guard_start)),
                Formula::BvULt(Box::new(sp.clone()), Box::new(guard_end)),
            ]);
            checks.push(Formula::negate(in_guard));
        }
        Formula::and(checks)
    }

    /// Asserts every region stays within `[vmalloc_start, vmalloc_end]` and no two reservations overlap.
    pub fn safe_vmalloc_non_overlapping(&self) -> Formula {
        let mut spans: Vec<(u64, u64)> = self
            .regions
            .values()
            .map(|r| (r.reserved_start(), r.reserved_end()))
            .collect();
        spans.sort_unstable();

        let mut prev_end = self.vmalloc_start;
        for (start, end) in spans {
            if start < prev_end || end > self.vmalloc_end || start >= end {
                return Formula::False;
            }
            prev_end = end;
        }
        Formula::True
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_vmalloc_and_vmap_stack_guard() {
        let mut vm = VmallocState::default();
        let stack_id = vm.vmap_stack_alloc(0, 4, vec![Term::bv_lit(0x10_0000, 64); 4]);
        let env: HashMap<String, ModelValue> = HashMap::new();
        assert_eq!(
            eval_formula(&vm.safe_vmalloc_non_overlapping(), &env),
            Ok(true)
        );

        let region = match vm.regions.get(&stack_id) {
            Some(r) => r.clone(),
            None => panic!("expected stack region"),
        };
        let ok_sp = Term::bv_lit(u128::from(region.va_start + 128), 64);
        assert_eq!(
            eval_formula(&vm.safe_vmalloc_access(&ok_sp, 8), &env),
            Ok(true)
        );
        assert_eq!(
            eval_formula(&vm.safe_vmap_stack_guard(&ok_sp), &env),
            Ok(true)
        );

        // Touching the lower guard page must fail both access and stack-guard checks.
        let guard_sp = Term::bv_lit(u128::from(region.va_start - 16), 64);
        assert_eq!(
            eval_formula(&vm.safe_vmalloc_access(&guard_sp, 8), &env),
            Ok(false)
        );
        assert_eq!(
            eval_formula(&vm.safe_vmap_stack_guard(&guard_sp), &env),
            Ok(false)
        );

        // After vunmap, access must fail and a second vunmap must fail.
        let unmap1 = vm.vunmap(stack_id, &Formula::True);
        assert_eq!(eval_formula(&unmap1, &env), Ok(true));
        assert_eq!(
            eval_formula(&vm.safe_vmalloc_access(&ok_sp, 8), &env),
            Ok(false)
        );
        let unmap2 = vm.vunmap(stack_id, &Formula::True);
        assert_eq!(eval_formula(&unmap2, &env), Ok(false));
    }
}
