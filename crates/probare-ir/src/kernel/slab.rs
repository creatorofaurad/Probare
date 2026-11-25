//! Linux SLUB and SLAB kernel allocator model for `probare-ir`.
//!
//! Models the 15 standard `kmalloc` caches (`kmalloc-8` through `kmalloc-2048`),
//! per-CPU SLUB partial lists (`s->cpu_slab`, `s->partial`, `s->full`), SLAB
//! (`s_mem`, `s_free`), `kmem_cache_create` / `kmem_cache_alloc` / `kmem_cache_free`,
//! minimum pointer-sized object validation (`>= sizeof(void*)`), and freelist
//! acyclicity, double-free, and dangling-pointer invariants.

use std::collections::BTreeMap;

use crate::{Formula, Sort, Term};

/// Minimum valid slab object size on 64-bit kernels (`sizeof(void*) = 8`).
pub const SLAB_MIN_OBJECT_SIZE: u32 = 8;

/// Maximum cache size covered by the 15 standard `kmalloc` buckets (`2048` bytes).
pub const KMALLOC_MAX_STANDARD_SIZE: u32 = 2048;

/// The 15 standard Linux `kmalloc` cache sizes (`kmalloc-8` through `kmalloc-2048`).
pub const KMALLOC_CACHE_SIZES: [u32; 15] = [
    8, 16, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048,
];

/// Kernel slab allocator backend flavor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SlabFlavor {
    /// Linux SLUB (default unqueued per-CPU slab allocator with embedded freelist pointers).
    Slub,
    /// Legacy Linux SLAB allocator (`s_mem` + `s_free` array).
    Slab,
}

/// Symbolic state of a single object slot inside a slab cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlabObject {
    /// Deterministic logical object identifier within its cache.
    pub slot_id: u32,
    /// 64-bit virtual address of this slab object (`BV64`).
    pub addr: Term,
    /// 64-bit embedded next-freelist pointer (`BV64`, `0` when tail or allocated).
    pub freelist_next: Term,
    /// 1-bit flag: `1` = currently on freelist, `0` = live allocated object.
    pub is_free: Term,
    /// 32-bit strict freelist rank (`BV32`) used to enforce acyclicity (`next_rank < rank`).
    pub freelist_rank: Term,
    /// Owning CPU ID when on a SLUB per-CPU freelist (`BV32`).
    pub cpu_owner: Term,
}

/// Descriptor for a single `kmem_cache` instance (SLUB or SLAB).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlabCache {
    /// Unique cache identifier.
    pub cache_id: u32,
    /// Cache name (e.g. `"kmalloc-64"`, `"skbuff_head_cache"`).
    pub name: String,
    /// Slab allocator implementation flavor.
    pub flavor: SlabFlavor,
    /// Configured object byte size (must be `>= SLAB_MIN_OBJECT_SIZE`).
    pub object_size: u32,
    /// Object alignment in bytes (power of two).
    pub align: u32,
    /// Base virtual address of this slab page backing store (`BV64`).
    pub slab_mem_base: Term,
    /// Total byte span of this slab backing store (`BV64`).
    pub slab_mem_span: Term,
    /// Per-CPU SLUB active freelist heads (`cpu_id -> head_ptr BV64`).
    pub cpu_slab_heads: BTreeMap<u32, Term>,
    /// Shared node partial freelist head (`BV64`).
    pub partial_head: Term,
    /// Count of full slabs (`BV32`).
    pub full_slabs: Term,
    /// Tracked object slots inside this cache (bounded for SMT tractability).
    pub objects: Vec<SlabObject>,
}

/// Aggregate kernel slab allocator state containing all `kmalloc` and custom `kmem_cache`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelSlabState {
    /// Slab implementation flavor.
    pub flavor: SlabFlavor,
    /// Number of CPUs modeled for per-CPU SLUB caches.
    pub num_cpus: u32,
    /// Registered caches keyed deterministically by `cache_id`.
    pub caches: BTreeMap<u32, SlabCache>,
    next_cache_id: u32,
}

/// Selects the smallest standard `kmalloc` bucket index (`0..15`) fitting `request_bytes`.
pub fn kmalloc_bucket_for_size(request_bytes: u32) -> Option<(usize, u32)> {
    for (idx, &size) in KMALLOC_CACHE_SIZES.iter().enumerate() {
        if request_bytes <= size {
            return Some((idx, size));
        }
    }
    None
}

impl SlabCache {
    /// Creates a new bounded symbolic slab cache with `capacity_slots` object slots.
    #[allow(clippy::too_many_arguments)]
    pub fn new_bounded(
        cache_id: u32,
        name: impl Into<String>,
        flavor: SlabFlavor,
        object_size: u32,
        align: u32,
        num_cpus: u32,
        base_addr: u64,
        capacity_slots: u32,
    ) -> Self {
        let stride = u64::from(object_size.max(SLAB_MIN_OBJECT_SIZE).max(align));
        let span = stride.saturating_mul(u64::from(capacity_slots));
        let mut cpu_slab_heads = BTreeMap::new();
        for cpu in 0..num_cpus {
            cpu_slab_heads.insert(
                cpu,
                Term::bv_lit(
                    if cpu == 0 && capacity_slots > 0 {
                        base_addr as u128
                    } else {
                        0
                    },
                    64,
                ),
            );
        }

        let mut objects = Vec::with_capacity(capacity_slots as usize);
        for slot in 0..capacity_slots {
            let addr = base_addr.saturating_add(stride.saturating_mul(u64::from(slot)));
            let next_addr = if slot + 1 < capacity_slots {
                base_addr.saturating_add(stride.saturating_mul(u64::from(slot + 1)))
            } else {
                0
            };
            objects.push(SlabObject {
                slot_id: slot,
                addr: Term::bv_lit(addr as u128, 64),
                freelist_next: Term::bv_lit(next_addr as u128, 64),
                is_free: Term::bv_lit(1, 1),
                freelist_rank: Term::bv_lit(u128::from(capacity_slots - slot), 32),
                cpu_owner: Term::bv_lit(0, 32),
            });
        }

        Self {
            cache_id,
            name: name.into(),
            flavor,
            object_size,
            align,
            slab_mem_base: Term::bv_lit(base_addr as u128, 64),
            slab_mem_span: Term::bv_lit(span as u128, 64),
            cpu_slab_heads,
            partial_head: Term::bv_lit(0, 64),
            full_slabs: Term::bv_lit(0, 32),
            objects,
        }
    }

    /// Asserts `object_size >= sizeof(void*)` and non-zero power-of-two alignment.
    pub fn safe_object_size(&self) -> Formula {
        let valid_size = self.object_size >= SLAB_MIN_OBJECT_SIZE;
        let valid_align = self.align > 0 && self.align.is_power_of_two();
        if valid_size && valid_align {
            Formula::True
        } else {
            Formula::False
        }
    }

    /// Asserts that freeing `target_ptr` does NOT double-free any already-free object in this cache.
    pub fn safe_no_double_free(&self, target_ptr: &Term) -> Formula {
        let mut checks = Vec::with_capacity(self.objects.len());
        for obj in &self.objects {
            let matches_ptr = Formula::eq(target_ptr.clone(), obj.addr.clone());
            let already_free = Formula::eq(obj.is_free.clone(), Term::bv_lit(1, 1));
            checks.push(Formula::negate(Formula::and(vec![
                matches_ptr,
                already_free,
            ])));
        }
        Formula::and(checks)
    }

    /// Asserts freelist pointer integrity for every free object:
    /// 1. `freelist_next == 0` OR `freelist_next` points to another free object within `[slab_mem_base, slab_mem_base + slab_mem_span)`.
    /// 2. Acyclicity: if `obj_i.freelist_next == obj_j.addr`, then `obj_i.freelist_rank > obj_j.freelist_rank`
    ///    (strictly decreasing rank rules out any freelist cycle, including self-loops).
    pub fn safe_freelist_integrity(&self) -> Formula {
        let mut checks = Vec::new();
        let slab_end = Term::BVAdd(
            Box::new(self.slab_mem_base.clone()),
            Box::new(self.slab_mem_span.clone()),
        );

        for obj in &self.objects {
            let is_free = Formula::eq(obj.is_free.clone(), Term::bv_lit(1, 1));
            let is_null = Formula::eq(obj.freelist_next.clone(), Term::bv_lit(0, 64));

            // Bounds check for non-null freelist pointer (no dangling out-of-slab pointer).
            let in_slab_bounds = Formula::and(vec![
                Formula::BvUGe(
                    Box::new(obj.freelist_next.clone()),
                    Box::new(self.slab_mem_base.clone()),
                ),
                Formula::BvULt(
                    Box::new(obj.freelist_next.clone()),
                    Box::new(slab_end.clone()),
                ),
            ]);

            // Target must be an existing free object with strictly smaller rank (acyclic + non-dangling).
            let mut valid_targets = Vec::new();
            for other in &self.objects {
                let ptr_eq = Formula::eq(obj.freelist_next.clone(), other.addr.clone());
                let other_free = Formula::eq(other.is_free.clone(), Term::bv_lit(1, 1));
                let strict_rank = Formula::BvUGt(
                    Box::new(obj.freelist_rank.clone()),
                    Box::new(other.freelist_rank.clone()),
                );
                valid_targets.push(Formula::and(vec![ptr_eq, other_free, strict_rank]));
            }

            let valid_next = Formula::or(vec![
                is_null,
                Formula::and(vec![in_slab_bounds, Formula::or(valid_targets)]),
            ]);
            checks.push(Formula::implies(is_free, valid_next));
        }

        Formula::and(checks)
    }

    /// Performs a symbolic `kmem_cache_alloc` transition on `cpu_id`, returning the allocated address
    /// (or `0` if exhausted).
    pub fn alloc_transition(&mut self, cpu_id: u32, path_cond: &Formula) -> Term {
        let mut chosen = Term::bv_lit(0, 64);
        let mut already_picked = Formula::False;
        let cpu_term = Term::bv_lit(u128::from(cpu_id), 32);

        for obj in &mut self.objects {
            let can_pick = Formula::and(vec![
                path_cond.clone(),
                Formula::negate(already_picked.clone()),
                Formula::eq(obj.is_free.clone(), Term::bv_lit(1, 1)),
            ]);
            chosen = Term::Ite(
                Box::new(can_pick.clone()),
                Box::new(obj.addr.clone()),
                Box::new(chosen),
            );
            obj.is_free = Term::Ite(
                Box::new(can_pick.clone()),
                Box::new(Term::bv_lit(0, 1)),
                Box::new(obj.is_free.clone()),
            );
            obj.cpu_owner = Term::Ite(
                Box::new(can_pick.clone()),
                Box::new(cpu_term.clone()),
                Box::new(obj.cpu_owner.clone()),
            );
            already_picked = Formula::or(vec![already_picked, can_pick]);
        }
        chosen
    }

    /// Performs a symbolic `kmem_cache_free` transition for `ptr` on `cpu_id`, returning
    /// the double-free safety formula that must hold prior to freeing.
    pub fn free_transition(&mut self, cpu_id: u32, ptr: &Term, path_cond: &Formula) -> Formula {
        let safety = Formula::implies(path_cond.clone(), self.safe_no_double_free(ptr));
        let cpu_term = Term::bv_lit(u128::from(cpu_id), 32);
        let head = self
            .cpu_slab_heads
            .get(&cpu_id)
            .cloned()
            .unwrap_or_else(|| Term::bv_lit(0, 64));

        for obj in &mut self.objects {
            let matches = Formula::and(vec![
                path_cond.clone(),
                Formula::eq(ptr.clone(), obj.addr.clone()),
            ]);
            obj.is_free = Term::Ite(
                Box::new(matches.clone()),
                Box::new(Term::bv_lit(1, 1)),
                Box::new(obj.is_free.clone()),
            );
            obj.freelist_next = Term::Ite(
                Box::new(matches.clone()),
                Box::new(head.clone()),
                Box::new(obj.freelist_next.clone()),
            );
            obj.cpu_owner = Term::Ite(
                Box::new(matches),
                Box::new(cpu_term.clone()),
                Box::new(obj.cpu_owner.clone()),
            );
        }

        let new_head = Term::Ite(
            Box::new(path_cond.clone()),
            Box::new(ptr.clone()),
            Box::new(head),
        );
        self.cpu_slab_heads.insert(cpu_id, new_head);
        safety
    }
}

impl KernelSlabState {
    /// Initializes a [`KernelSlabState`] pre-populated with all 15 standard `kmalloc-8..kmalloc-2048` caches.
    pub fn new_with_kmalloc_caches(
        flavor: SlabFlavor,
        num_cpus: u32,
        slots_per_cache: u32,
    ) -> Self {
        let mut state = Self {
            flavor,
            num_cpus,
            caches: BTreeMap::new(),
            next_cache_id: 0,
        };
        let mut arena_cursor: u64 = 0xffff_8881_0000_0000;
        for &sz in &KMALLOC_CACHE_SIZES {
            let name = format!("kmalloc-{sz}");
            let align = sz.min(64).next_power_of_two();
            let cache_id = state.next_cache_id;
            state.next_cache_id = state.next_cache_id.saturating_add(1);
            let cache = SlabCache::new_bounded(
                cache_id,
                name,
                flavor,
                sz,
                align,
                num_cpus,
                arena_cursor,
                slots_per_cache,
            );
            arena_cursor = arena_cursor.saturating_add(0x0010_0000);
            state.caches.insert(cache_id, cache);
        }
        state
    }

    /// Creates a custom `kmem_cache` (modeling `kmem_cache_create`) and returns its `cache_id`.
    pub fn kmem_cache_create(
        &mut self,
        name: impl Into<String>,
        object_size: u32,
        align: u32,
        base_addr: u64,
        capacity_slots: u32,
    ) -> u32 {
        let id = self.next_cache_id;
        self.next_cache_id = self.next_cache_id.saturating_add(1);
        let cache = SlabCache::new_bounded(
            id,
            name,
            self.flavor,
            object_size,
            align,
            self.num_cpus,
            base_addr,
            capacity_slots,
        );
        self.caches.insert(id, cache);
        id
    }

    /// Asserts full slab integrity across every registered cache.
    pub fn safe_all_caches_integrity(&self) -> Formula {
        let mut checks = Vec::with_capacity(self.caches.len() * 2);
        for cache in self.caches.values() {
            checks.push(cache.safe_object_size());
            checks.push(cache.safe_freelist_integrity());
        }
        Formula::and(checks)
    }

    /// Symbolic pointer-size validity predicate (`size >= sizeof(void*)`).
    pub fn safe_dynamic_object_size(size_term: &Term) -> Formula {
        Formula::BvUGe(
            Box::new(size_term.clone()),
            Box::new(Term::bv_lit(u128::from(SLAB_MIN_OBJECT_SIZE), 32)),
        )
    }

    /// Creates a symbolic `BV64` pointer variable for slab tests/lowering.
    pub fn symbolic_slab_ptr(name: &str) -> Term {
        Term::var(name, Sort::bitvec(64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{eval_formula, ModelValue};
    use std::collections::HashMap;

    #[test]
    fn test_kmalloc_15_caches_initialized_and_acyclic() {
        let state = KernelSlabState::new_with_kmalloc_caches(SlabFlavor::Slub, 4, 4);
        assert_eq!(state.caches.len(), 15);
        assert_eq!(kmalloc_bucket_for_size(1), Some((0, 8)));
        assert_eq!(kmalloc_bucket_for_size(64), Some((4, 64)));
        assert_eq!(kmalloc_bucket_for_size(2048), Some((14, 2048)));
        assert_eq!(kmalloc_bucket_for_size(2049), None);

        let env: HashMap<String, ModelValue> = HashMap::new();
        assert_eq!(
            eval_formula(&state.safe_all_caches_integrity(), &env),
            Ok(true)
        );
    }

    #[test]
    fn test_slab_freelist_cycle_and_double_free_detection() {
        let mut cache = SlabCache::new_bounded(
            0,
            "test-cache",
            SlabFlavor::Slub,
            64,
            64,
            2,
            0xffff_8882_0000_0000,
            3,
        );
        let env: HashMap<String, ModelValue> = HashMap::new();
        assert_eq!(
            eval_formula(&cache.safe_freelist_integrity(), &env),
            Ok(true)
        );

        // Freeing an already-free object must falsify safe_no_double_free.
        let obj0_addr = cache.objects[0].addr.clone();
        let dbl_free = cache.free_transition(0, &obj0_addr, &Formula::True);
        assert_eq!(eval_formula(&dbl_free, &env), Ok(false));

        // Corrupt freelist_next into a self-loop: must falsify safe_freelist_integrity.
        cache.objects[0].freelist_next = obj0_addr;
        assert_eq!(
            eval_formula(&cache.safe_freelist_integrity(), &env),
            Ok(false)
        );
    }
}
