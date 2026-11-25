//! Hardware 4-level and 5-level page table model for Linux kernel verification.
//!
//! Encodes x86-64 / canonical 64-bit hardware page-table descriptors (`P5D -> P4D -> PUD -> PMD -> PTE`),
//! virtual-to-physical address walks, permission validation (`PRESENT`, `WRITABLE`, `USER`, `NX`,
//! `HUGE`, `GLOBAL`, `PAT`, `PWT`, `PCD`, `ACCESSED`, `DIRTY`), KPTI user/kernel separation,
//! and TLB shootdown epoch coherence directly into `probare-ir` QF_ABV formulas.

use std::collections::BTreeMap;

use crate::{Formula, Sort, Term};

/// Page size in bytes (`4 KiB`).
pub const PAGE_SIZE_4K: u64 = 4096;
/// Huge page size at PMD level (`2 MiB`).
pub const PAGE_SIZE_2M: u64 = 2 * 1024 * 1024;
/// Huge page size at PUD level (`1 GiB`).
pub const PAGE_SIZE_1G: u64 = 1024 * 1024 * 1024;

/// Bit 0: Page present in physical memory.
pub const PTE_PRESENT: u64 = 1 << 0;
/// Bit 1: Page writable (`0` = read-only).
pub const PTE_WRITABLE: u64 = 1 << 1;
/// Bit 2: User-mode accessible (`0` = supervisor only).
pub const PTE_USER: u64 = 1 << 2;
/// Bit 3: Page-level write-through caching (`PWT`).
pub const PTE_PWT: u64 = 1 << 3;
/// Bit 4: Page-level cache disable (`PCD`).
pub const PTE_PCD: u64 = 1 << 4;
/// Bit 5: Hardware accessed bit (`A`).
pub const PTE_ACCESSED: u64 = 1 << 5;
/// Bit 6: Hardware dirty bit (`D`).
pub const PTE_DIRTY: u64 = 1 << 6;
/// Bit 7: Huge page (`PS` in PMD/PUD) or `PAT` in 4 KiB PTE.
pub const PTE_HUGE_OR_PAT: u64 = 1 << 7;
/// Bit 8: Global TLB translation (`G`).
pub const PTE_GLOBAL: u64 = 1 << 8;
/// Bit 9: Software-defined sticky / special mapping flag.
pub const PTE_STICKY: u64 = 1 << 9;
/// Bit 12: PAT bit in huge-page descriptors.
pub const PTE_HUGE_PAT: u64 = 1 << 12;
/// Bit 63: No-Execute (`NX` / `XD`).
pub const PTE_NX: u64 = 1 << 63;
/// Bits `[51:12]`: 40-bit physical frame address field mask.
pub const PTE_PHYS_ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
/// Reserved high bits `[62:52]` that must remain zero on standard 52-bit physical hardware.
pub const PTE_RESERVED_MASK: u64 = 0x7ff0_0000_0000_0000;

/// Hardware paging hierarchy depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PagingMode {
    /// 4-level paging (`P4D -> PUD -> PMD -> PTE`, 48-bit canonical virtual address).
    FourLevel,
    /// 5-level paging (`P5D -> P4D -> PUD -> PMD -> PTE`, 57-bit canonical virtual address).
    FiveLevel,
}

impl PagingMode {
    /// Number of page-table walk levels (`4` or `5`).
    pub const fn levels(self) -> usize {
        match self {
            Self::FourLevel => 4,
            Self::FiveLevel => 5,
        }
    }

    /// Number of active virtual address bits (`48` or `57`).
    pub const fn va_bits(self) -> u32 {
        match self {
            Self::FourLevel => 48,
            Self::FiveLevel => 57,
        }
    }
}

/// Kind of memory access checked against page-table permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageAccess {
    /// Whether the access writes to the target page.
    pub is_write: bool,
    /// Whether the access is an instruction fetch.
    pub is_exec: bool,
    /// Whether the access originates from user privilege (`CPL = 3` / `EL0`).
    pub is_user_mode: bool,
    /// Whether SMAP (Supervisor Mode Access Prevention) is enabled for supervisor accesses.
    pub smap_enabled: bool,
    /// Whether SMEP (Supervisor Mode Execution Prevention) is enabled for supervisor fetches.
    pub smep_enabled: bool,
}

/// Concrete or symbolic mapping descriptor tracked in [`PageTableState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageMapping {
    /// Page-aligned virtual base address.
    pub va_base: u64,
    /// Mapping byte length (multiple of `PAGE_SIZE_4K`).
    pub length: u64,
    /// Symbolic 64-bit physical base address (`BV64`).
    pub phys_base: Term,
    /// Symbolic 64-bit hardware PTE value (`BV64`).
    pub pte_value: Term,
    /// Page-table epoch at which this mapping was installed or last updated.
    pub epoch: u64,
    /// Whether this mapping is marked as a KPTI user-visible trampoline.
    pub kpti_trampoline: bool,
}

/// Symbolic multi-level page-table state with KPTI and TLB shootdown tracking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageTableState {
    /// Active paging hierarchy mode (4-level or 5-level).
    pub mode: PagingMode,
    /// Kernel page-table root physical address (`CR3` / `TTBR1`, `BV64`).
    pub kernel_root_cr3: Term,
    /// User-space page-table root physical address under KPTI (`BV64`).
    pub user_root_cr3: Term,
    /// Whether Kernel Page Table Isolation (KPTI) is enabled.
    pub kpti_enabled: bool,
    /// Symbolic table arrays mapping 64-bit entry address -> 64-bit descriptor (`Array BV64 BV64`).
    pub p5d_table: Term,
    /// P4D / PGD descriptor array (`Array BV64 BV64`).
    pub p4d_table: Term,
    /// PUD descriptor array (`Array BV64 BV64`).
    pub pud_table: Term,
    /// PMD descriptor array (`Array BV64 BV64`).
    pub pmd_table: Term,
    /// Leaf PTE descriptor array (`Array BV64 BV64`).
    pub pte_table: Term,
    /// Current monotonically increasing page-table modification epoch.
    pub pt_epoch: u64,
    /// Per-CPU TLB shootdown epoch (`cpu_id -> tlb_epoch`, deterministic [`BTreeMap`]).
    pub cpu_tlb_epochs: BTreeMap<u32, Term>,
    /// Tracked virtual memory mappings sorted deterministically by `va_base`.
    pub mappings: BTreeMap<u64, PageMapping>,
}

/// Result of symbolically walking a virtual address through [`PageTableState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageWalkResult {
    /// Resulting 64-bit translated physical address (`BV64`).
    pub phys_addr: Term,
    /// Final leaf 64-bit PTE descriptor (`BV64`).
    pub leaf_pte: Term,
    /// Formula asserting no page fault occurred at any level of the walk.
    pub no_page_fault: Formula,
    /// Formula asserting access permissions (W/X/U/SMEP/SMAP) are satisfied.
    pub permissions_ok: Formula,
    /// Formula asserting structural PTE bit-field validity (reserved bits clear, W^X check).
    pub entry_valid: Formula,
}

/// Extracts a 9-bit page-table index slice from a 64-bit virtual address and zero-extends to 64 bits.
fn extract_pt_index_64(va: &Term, hi: u32, lo: u32) -> Term {
    Term::ZeroExtend(55, Box::new(Term::Extract(hi, lo, Box::new(va.clone()))))
}

/// Extracts the 9-bit P5D index (`VA[56:48]`) zero-extended to `BV64`.
pub fn p5d_index(va: &Term) -> Term {
    extract_pt_index_64(va, 56, 48)
}

/// Extracts the 9-bit P4D / PGD index (`VA[47:39]`) zero-extended to `BV64`.
pub fn p4d_index(va: &Term) -> Term {
    extract_pt_index_64(va, 47, 39)
}

/// Extracts the 9-bit PUD index (`VA[38:30]`) zero-extended to `BV64`.
pub fn pud_index(va: &Term) -> Term {
    extract_pt_index_64(va, 38, 30)
}

/// Extracts the 9-bit PMD index (`VA[29:21]`) zero-extended to `BV64`.
pub fn pmd_index(va: &Term) -> Term {
    extract_pt_index_64(va, 29, 21)
}

/// Extracts the 9-bit PTE index (`VA[20:12]`) zero-extended to `BV64`.
pub fn pte_index(va: &Term) -> Term {
    extract_pt_index_64(va, 20, 12)
}

/// Extracts the 12-bit 4 KiB page offset (`VA[11:0]`) zero-extended to `BV64`.
pub fn page_offset_4k(va: &Term) -> Term {
    Term::ZeroExtend(52, Box::new(Term::Extract(11, 0, Box::new(va.clone()))))
}

/// Tests whether a specific bit-mask is non-zero in a 64-bit descriptor term.
pub fn pte_flag_set(entry: &Term, mask: u64) -> Formula {
    Formula::negate(Formula::eq(
        Term::BVAnd(
            Box::new(entry.clone()),
            Box::new(Term::bv_lit(mask as u128, 64)),
        ),
        Term::bv_lit(0, 64),
    ))
}

/// Tests whether a specific bit-mask is completely zero in a 64-bit descriptor term.
pub fn pte_flag_clear(entry: &Term, mask: u64) -> Formula {
    Formula::eq(
        Term::BVAnd(
            Box::new(entry.clone()),
            Box::new(Term::bv_lit(mask as u128, 64)),
        ),
        Term::bv_lit(0, 64),
    )
}

/// Masks a 64-bit page-table entry to extract its 4 KiB-aligned physical frame address (`[51:12]`).
pub fn pte_phys_frame(entry: &Term) -> Term {
    Term::BVAnd(
        Box::new(entry.clone()),
        Box::new(Term::bv_lit(PTE_PHYS_ADDR_MASK as u128, 64)),
    )
}

/// Computes the byte address of entry `index` inside a page-table frame (`frame + (index << 3)`).
fn table_entry_addr(frame: Term, index: Term) -> Term {
    let offset = Term::BVShl(Box::new(index), Box::new(Term::bv_lit(3, 64)));
    Term::BVAdd(Box::new(frame), Box::new(offset))
}

/// Asserts canonical hardware validity of a single 64-bit page-table entry:
/// - Reserved bits `[62:52]` must be zero whenever `PRESENT == 1`.
/// - Kernel W^X discipline: if `enforce_wx` is true, a present page cannot be both
///   `WRITABLE` and executable (`NX == 0`).
pub fn safe_page_table_entry(entry: &Term, enforce_wx: bool) -> Formula {
    let present = pte_flag_set(entry, PTE_PRESENT);
    let reserved_clear = pte_flag_clear(entry, PTE_RESERVED_MASK);
    let mut checks = vec![reserved_clear];
    if enforce_wx {
        let writable_and_exec = Formula::and(vec![
            pte_flag_set(entry, PTE_WRITABLE),
            pte_flag_clear(entry, PTE_NX),
        ]);
        checks.push(Formula::negate(writable_and_exec));
    }
    Formula::implies(present, Formula::and(checks))
}

impl PageTableState {
    /// Creates a fresh symbolic [`PageTableState`] for `num_cpus` CPUs with deterministic SMT array names.
    pub fn new_symbolic(mode: PagingMode, num_cpus: u32, kpti_enabled: bool) -> Self {
        let table_sort = Sort::array(Sort::bitvec(64), Sort::bitvec(64));
        let mut cpu_tlb_epochs = BTreeMap::new();
        for cpu in 0..num_cpus {
            cpu_tlb_epochs.insert(
                cpu,
                Term::var(format!("tlb_epoch_cpu{cpu}"), Sort::bitvec(64)),
            );
        }
        Self {
            mode,
            kernel_root_cr3: Term::var("kernel_cr3", Sort::bitvec(64)),
            user_root_cr3: Term::var("user_cr3", Sort::bitvec(64)),
            kpti_enabled,
            p5d_table: Term::var("pt_p5d", table_sort.clone()),
            p4d_table: Term::var("pt_p4d", table_sort.clone()),
            pud_table: Term::var("pt_pud", table_sort.clone()),
            pmd_table: Term::var("pt_pmd", table_sort.clone()),
            pte_table: Term::var("pt_pte", table_sort),
            pt_epoch: 0,
            cpu_tlb_epochs,
            mappings: BTreeMap::new(),
        }
    }

    /// Registers a page mapping and advances the page-table epoch.
    pub fn map_region(&mut self, mut mapping: PageMapping) {
        self.pt_epoch = self.pt_epoch.saturating_add(1);
        mapping.epoch = self.pt_epoch;
        self.mappings.insert(mapping.va_base, mapping);
    }

    /// Removes a mapping at `va_base` and advances `pt_epoch` (requiring a TLB shootdown).
    pub fn unmap_region(&mut self, va_base: u64) -> Option<PageMapping> {
        let removed = self.mappings.remove(&va_base);
        if removed.is_some() {
            self.pt_epoch = self.pt_epoch.saturating_add(1);
        }
        removed
    }

    /// Models an IPI-based TLB shootdown synchronizing every CPU's TLB epoch to `self.pt_epoch`.
    pub fn tlb_shootdown_all(&mut self) {
        let current = Term::bv_lit(u128::from(self.pt_epoch), 64);
        for epoch in self.cpu_tlb_epochs.values_mut() {
            *epoch = current.clone();
        }
    }

    /// Performs a full symbolic 4-level or 5-level page-table walk for `va` under `access`.
    pub fn translate_va_walk(&self, va: &Term, access: PageAccess) -> PageWalkResult {
        let root = if self.kpti_enabled && access.is_user_mode {
            self.user_root_cr3.clone()
        } else {
            self.kernel_root_cr3.clone()
        };

        let mut present_checks = Vec::new();
        let mut entry_validity = Vec::new();
        let mut user_chain = Vec::new();
        let mut writable_chain = Vec::new();
        let mut nx_chain = Vec::new();

        let p4d_base = match self.mode {
            PagingMode::FiveLevel => {
                let p5e_addr = table_entry_addr(root, p5d_index(va));
                let p5e = Term::Select(Box::new(self.p5d_table.clone()), Box::new(p5e_addr));
                present_checks.push(pte_flag_set(&p5e, PTE_PRESENT));
                entry_validity.push(safe_page_table_entry(&p5e, false));
                user_chain.push(pte_flag_set(&p5e, PTE_USER));
                writable_chain.push(pte_flag_set(&p5e, PTE_WRITABLE));
                nx_chain.push(pte_flag_clear(&p5e, PTE_NX));
                pte_phys_frame(&p5e)
            }
            PagingMode::FourLevel => root,
        };

        let p4e_addr = table_entry_addr(p4d_base, p4d_index(va));
        let p4e = Term::Select(Box::new(self.p4d_table.clone()), Box::new(p4e_addr));
        present_checks.push(pte_flag_set(&p4e, PTE_PRESENT));
        entry_validity.push(safe_page_table_entry(&p4e, false));
        user_chain.push(pte_flag_set(&p4e, PTE_USER));
        writable_chain.push(pte_flag_set(&p4e, PTE_WRITABLE));
        nx_chain.push(pte_flag_clear(&p4e, PTE_NX));

        let pude_addr = table_entry_addr(pte_phys_frame(&p4e), pud_index(va));
        let pude = Term::Select(Box::new(self.pud_table.clone()), Box::new(pude_addr));
        present_checks.push(pte_flag_set(&pude, PTE_PRESENT));
        entry_validity.push(safe_page_table_entry(&pude, false));
        user_chain.push(pte_flag_set(&pude, PTE_USER));
        writable_chain.push(pte_flag_set(&pude, PTE_WRITABLE));
        nx_chain.push(pte_flag_clear(&pude, PTE_NX));

        let pmde_addr = table_entry_addr(pte_phys_frame(&pude), pmd_index(va));
        let pmde = Term::Select(Box::new(self.pmd_table.clone()), Box::new(pmde_addr));
        present_checks.push(pte_flag_set(&pmde, PTE_PRESENT));
        entry_validity.push(safe_page_table_entry(&pmde, false));
        user_chain.push(pte_flag_set(&pmde, PTE_USER));
        writable_chain.push(pte_flag_set(&pmde, PTE_WRITABLE));
        nx_chain.push(pte_flag_clear(&pmde, PTE_NX));

        let pte_addr = table_entry_addr(pte_phys_frame(&pmde), pte_index(va));
        let leaf_pte = Term::Select(Box::new(self.pte_table.clone()), Box::new(pte_addr));
        present_checks.push(pte_flag_set(&leaf_pte, PTE_PRESENT));
        entry_validity.push(safe_page_table_entry(&leaf_pte, true));
        user_chain.push(pte_flag_set(&leaf_pte, PTE_USER));
        writable_chain.push(pte_flag_set(&leaf_pte, PTE_WRITABLE));
        nx_chain.push(pte_flag_clear(&leaf_pte, PTE_NX));

        let phys_addr = Term::BVOr(
            Box::new(pte_phys_frame(&leaf_pte)),
            Box::new(page_offset_4k(va)),
        );

        let mut perm_checks = Vec::new();
        if access.is_write {
            perm_checks.push(Formula::and(writable_chain));
        }
        if access.is_exec {
            perm_checks.push(Formula::and(nx_chain));
        }
        if access.is_user_mode {
            perm_checks.push(Formula::and(user_chain));
        } else {
            if access.smap_enabled {
                perm_checks.push(pte_flag_clear(&leaf_pte, PTE_USER));
            }
            if access.is_exec && access.smep_enabled {
                perm_checks.push(pte_flag_clear(&leaf_pte, PTE_USER));
            }
        }

        PageWalkResult {
            phys_addr,
            leaf_pte,
            no_page_fault: Formula::and(present_checks),
            permissions_ok: Formula::and(perm_checks),
            entry_valid: Formula::and(entry_validity),
        }
    }

    /// Asserts KPTI isolation: when KPTI is active, `user_root_cr3 != kernel_root_cr3` and
    /// no non-trampoline supervisor mapping is marked `PTE_USER` + `PTE_PRESENT`.
    pub fn safe_kpti_isolation(&self) -> Formula {
        if !self.kpti_enabled {
            return Formula::True;
        }
        let mut checks = vec![Formula::negate(Formula::eq(
            self.user_root_cr3.clone(),
            self.kernel_root_cr3.clone(),
        ))];
        for mapping in self.mappings.values() {
            if !mapping.kpti_trampoline {
                let exposed_to_user = Formula::and(vec![
                    pte_flag_set(&mapping.pte_value, PTE_PRESENT),
                    pte_flag_set(&mapping.pte_value, PTE_USER),
                ]);
                checks.push(Formula::negate(exposed_to_user));
            }
        }
        Formula::and(checks)
    }

    /// Asserts that `cpu_id`'s TLB epoch is coherent (`>= self.pt_epoch`) after page-table updates.
    pub fn safe_tlb_coherent(&self, cpu_id: u32) -> Formula {
        match self.cpu_tlb_epochs.get(&cpu_id) {
            Some(cpu_epoch) => Formula::BvUGe(
                Box::new(cpu_epoch.clone()),
                Box::new(Term::bv_lit(u128::from(self.pt_epoch), 64)),
            ),
            None => Formula::False,
        }
    }

    /// Asserts no two tracked mappings overlap in virtual address space and every entry is valid.
    pub fn safe_page_table_integrity(&self) -> Formula {
        let mut checks = Vec::new();
        let mut prev_end: Option<u64> = None;
        for mapping in self.mappings.values() {
            checks.push(safe_page_table_entry(&mapping.pte_value, true));
            if let Some(end) = prev_end {
                if mapping.va_base < end {
                    checks.push(Formula::False);
                }
            }
            prev_end = Some(mapping.va_base.saturating_add(mapping.length));
        }
        Formula::and(checks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_pte_wx_and_reserved_bit_checks() {
        let valid_ro_exec = Term::bv_lit((0x0010_0000 | PTE_PRESENT) as u128, 64);
        let f_ok = safe_page_table_entry(&valid_ro_exec, true);
        let env: HashMap<String, ModelValue> = HashMap::new();
        assert_eq!(eval_formula(&f_ok, &env), Ok(true));

        // Present + Writable + Executable (NX == 0) violates W^X.
        let wx_bad = Term::bv_lit((0x0010_0000 | PTE_PRESENT | PTE_WRITABLE) as u128, 64);
        let f_bad = safe_page_table_entry(&wx_bad, true);
        assert_eq!(eval_formula(&f_bad, &env), Ok(false));

        // Reserved bit set violates hardware PTE integrity.
        let rsvd_bad = Term::bv_lit((0x0010_0000 | PTE_PRESENT | (1u64 << 55)) as u128, 64);
        let f_rsvd = safe_page_table_entry(&rsvd_bad, true);
        assert_eq!(eval_formula(&f_rsvd, &env), Ok(false));
    }

    #[test]
    fn test_five_level_walk_and_tlb_shootdown() {
        let mut pt = PageTableState::new_symbolic(PagingMode::FiveLevel, 4, true);
        assert_eq!(pt.mode.levels(), 5);
        assert_eq!(pt.mode.va_bits(), 57);

        let va = Term::var("va", Sort::bitvec(64));
        let walk = pt.translate_va_walk(
            &va,
            PageAccess {
                is_write: true,
                is_exec: false,
                is_user_mode: false,
                smap_enabled: true,
                smep_enabled: true,
            },
        );
        assert_eq!(walk.phys_addr.bit_width(), Some(64));

        pt.map_region(PageMapping {
            va_base: 0xffff_8880_0000_0000,
            length: PAGE_SIZE_4K,
            phys_base: Term::bv_lit(0x0020_0000, 64),
            pte_value: Term::bv_lit(
                (0x0020_0000 | PTE_PRESENT | PTE_WRITABLE | PTE_NX) as u128,
                64,
            ),
            epoch: 0,
            kpti_trampoline: false,
        });
        pt.tlb_shootdown_all();

        let env: HashMap<String, ModelValue> = HashMap::new();
        assert_eq!(eval_formula(&pt.safe_tlb_coherent(0), &env), Ok(true));
        assert_eq!(
            eval_formula(&pt.safe_page_table_integrity(), &env),
            Ok(true)
        );
    }
}
