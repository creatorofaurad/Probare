//! Hostile shared-memory region classification (`shared_region.rs`, Primitive 1).
//!
//! Classifies memory objects in an LLVM [`Module`] / [`Function`] into [`RegionClass`]:
//! - [`RegionClass::Private`]: kernel/local stack, private heap, single-threaded locals.
//!   Reads from `Select(mem, addr)` are sound and deterministic across re-reads.
//! - [`RegionClass::Dma`]: DMA-mapped ring buffers (`dma_alloc_coherent`, `virtio_ring_init`).
//! - [`RegionClass::User`]: user-space memory (`__user` / `addrspace(1)` or `copy_from_user` source).
//! - [`RegionClass::Mmio`]: hardware MMIO registers (`__iomem` / `addrspace(3)` / `readl`).
//! - [`RegionClass::Volatile`]: `volatile` loads/stores, `READ_ONCE`, `WRITE_ONCE`, `smp_load_acquire`.
//!
//! Unsynchronized reads from any shared region mint fresh symbolic bitvectors
//! (`shared_load_0`, `shared_load_1`, ...) via `Ite(Select(shared_flags, obj_id) == 1, fresh, cached)`,
//! exposing hostile TOCTOU double-fetch vulnerabilities to existing `Oob` / `Overflow` / `NullDeref`
//! safety predicates without false positives on single-fetch copies or spinlock-guarded critical sections.

use std::collections::{HashMap, HashSet};

use probare_core::mutant;
use probare_ir::{Sort, Term};

use crate::ir::{Function, Inst, Module, Operand, Type};

/// Memory mutability classification under hostile external / concurrent environment models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegionClass {
    /// Kernel stack, private heap, or single-threaded local memory (`Select(mem, addr)` is sound).
    Private,
    /// DMA-mapped device / hypervisor ring memory (`dma_alloc_coherent`, `vring_init`).
    Dma,
    /// User-space pointer (`__user` / `addrspace(1)` or `copy_from_user` / `get_user` source).
    User,
    /// Hardware memory-mapped I/O register (`__iomem` / `addrspace(3)` / `ioread*`).
    Mmio,
    /// Explicitly `volatile` or `READ_ONCE` / `WRITE_ONCE` / `smp_load_acquire` shared memory.
    Volatile,
}

impl RegionClass {
    /// Returns `true` when external hardware, user threads, or guests can mutate this region
    /// between unlocked reads (`Dma`, `User`, `Mmio`, `Volatile`).
    pub const fn is_shared(self) -> bool {
        !matches!(self, Self::Private)
    }
}

/// Mapping from logical `obj_id` (`u32`) to [`RegionClass`] and its SMT `shared_flags` array.
#[derive(Clone, Debug)]
pub struct SharedRegionMap {
    /// Classified `(obj_id, RegionClass)` pairs in deterministic discovery order.
    pub regions: Vec<(u32, RegionClass)>,
    /// SMT array `Array(BV32, BV1)` where `shared_flags[obj_id] == 1` iff `SHARED`.
    pub shared_flags: Term,
}

impl SharedRegionMap {
    /// Looks up the static [`RegionClass`] assigned to `obj_id` (defaults to [`RegionClass::Private`]).
    pub fn class_of(&self, obj_id: u32) -> RegionClass {
        self.regions
            .iter()
            .find(|(id, _)| *id == obj_id)
            .map(|(_, cls)| *cls)
            .unwrap_or(RegionClass::Private)
    }
}

/// Returns `true` if `callee` is a DMA ring or coherent buffer allocator/initializer (Rule 4).
pub fn is_dma_or_ring_call(callee: &str) -> bool {
    let c = callee.trim_start_matches('_');
    c.starts_with("dma_alloc")
        || c.starts_with("dmam_alloc")
        || c.contains("ring_init")
        || c.starts_with("vring_init")
        || c.starts_with("virtqueue_create")
}

/// Returns `Some(src_arg_idx)` if `callee` is a user-space copy/fetch primitive (Rule 5).
pub fn copy_from_user_src_arg(callee: &str) -> Option<usize> {
    let c = callee.trim_start_matches('_');
    if c == "copy_from_user" || c == "copyin" || c.starts_with("get_user") {
        Some(1)
    } else {
        None
    }
}

/// Returns `true` if `callee` is an explicit `READ_ONCE` / `smp_load_acquire` / MMIO read helper (Rule 6 / Rule 3).
pub fn is_shared_read_helper_call(callee: &str) -> bool {
    let c = callee.trim_start_matches('_');
    c.starts_with("READ_ONCE")
        || c.starts_with("read_once")
        || c.starts_with("smp_load_acquire")
        || c.starts_with("mmio_read")
        || c.starts_with("ioread")
        || c == "readb"
        || c == "readw"
        || c == "readl"
        || c == "readq"
}

/// Returns `true` if `callee` is an explicit `WRITE_ONCE` / `smp_store_release` helper (Rule 6).
pub fn is_shared_write_helper_call(callee: &str) -> bool {
    let c = callee.trim_start_matches('_');
    c.starts_with("WRITE_ONCE") || c.starts_with("write_once") || c.starts_with("smp_store_release")
}

/// Propagates root object IDs across SSA pointer aliases (including `-O0` stack pointer
/// `store ptr %src, ptr %slot` -> `%dst = load ptr, ptr %slot`, `getelementptr`, `phi`, `select`).
pub fn propagate_pointer_roots(
    func: &Function,
    initial_roots: &HashMap<String, u32>,
) -> HashMap<String, HashSet<u32>> {
    let mut ptr_roots: HashMap<String, HashSet<u32>> = HashMap::new();
    for (name, &oid) in initial_roots {
        ptr_roots.entry(name.clone()).or_default().insert(oid);
    }

    let mut slot_contents: HashMap<String, HashSet<u32>> = HashMap::new();
    let mut changed = true;
    while changed {
        changed = false;
        for block in &func.blocks {
            for inst in &block.insts {
                match inst {
                    Inst::GetElementPtr {
                        base: Operand::Local(b),
                        result,
                        ..
                    } => {
                        if let Some(roots) = ptr_roots.get(b).cloned() {
                            let entry = ptr_roots.entry(result.clone()).or_default();
                            for r in roots {
                                if entry.insert(r) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    Inst::Phi {
                        ty: Type::Ptr,
                        incoming,
                        result,
                    } => {
                        let mut acc = Vec::new();
                        for (op, _) in incoming {
                            if let Operand::Local(n) = op {
                                if let Some(rs) = ptr_roots.get(n) {
                                    acc.extend(rs.iter().copied());
                                }
                            }
                        }
                        let entry = ptr_roots.entry(result.clone()).or_default();
                        for r in acc {
                            if entry.insert(r) {
                                changed = true;
                            }
                        }
                    }
                    Inst::Select {
                        ty: Type::Ptr,
                        t,
                        f,
                        result,
                        ..
                    } => {
                        let mut acc = Vec::new();
                        for op in [t, f] {
                            if let Operand::Local(n) = op {
                                if let Some(rs) = ptr_roots.get(n) {
                                    acc.extend(rs.iter().copied());
                                }
                            }
                        }
                        let entry = ptr_roots.entry(result.clone()).or_default();
                        for r in acc {
                            if entry.insert(r) {
                                changed = true;
                            }
                        }
                    }
                    Inst::Store {
                        ty: Type::Ptr,
                        val: Operand::Local(vname),
                        ptr: Operand::Local(sname),
                        ..
                    } => {
                        if let Some(roots) = ptr_roots.get(vname).cloned() {
                            let slot = slot_contents.entry(sname.clone()).or_default();
                            for r in roots {
                                if slot.insert(r) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    Inst::Load {
                        ty: Type::Ptr,
                        ptr: Operand::Local(sname),
                        result,
                        ..
                    } => {
                        if let Some(roots) = slot_contents.get(sname).cloned() {
                            let entry = ptr_roots.entry(result.clone()).or_default();
                            for r in roots {
                                if entry.insert(r) {
                                    changed = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    ptr_roots
}

/// Builds the SMT `shared_flags : Array(BV32, BV1)` term from `(obj_id, RegionClass)` entries
/// across `all_obj_ids`.
pub fn build_shared_flags_array(all_obj_ids: &[u32], regions: &[(u32, RegionClass)]) -> Term {
    let base = Term::var(
        "shared_flags",
        Sort::array(Sort::BitVec(32), Sort::BitVec(1)),
    );
    let mut arr = base;
    let mut class_map: HashMap<u32, RegionClass> = HashMap::new();
    for &(oid, cls) in regions {
        class_map.insert(oid, cls);
    }

    for &oid in all_obj_ids {
        let cls = class_map.get(&oid).copied().unwrap_or(RegionClass::Private);
        let bit: u128 = if mutant!("M307", true, false) {
            0
        } else if mutant!("M306", true, false) || cls.is_shared() {
            1
        } else {
            0
        };
        arr = Term::Store(
            Box::new(arr),
            Box::new(Term::bv_lit(u128::from(oid), 32)),
            Box::new(Term::bv_lit(bit, 1)),
        );
    }
    arr
}

/// Classifies every concrete object in `func` given its lowering root `obj_id` table.
pub fn classify_function_regions(
    func: &Function,
    root_objs: &HashMap<String, u32>,
    global_objs: &HashMap<String, u32>,
    all_obj_ids: &[u32],
) -> SharedRegionMap {
    let ptr_roots = propagate_pointer_roots(func, root_objs);
    let mut regions: Vec<(u32, RegionClass)> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();

    let mut tag_obj = |oid: u32, cls: RegionClass| {
        if mutant!("M307", true, false) {
            if seen.insert(oid) {
                regions.push((oid, RegionClass::Private));
            }
            return;
        }
        if seen.insert(oid) {
            regions.push((oid, cls));
        }
    };

    let resolve_op = |op: &Operand| -> Vec<u32> {
        match op {
            Operand::Local(n) => ptr_roots
                .get(n)
                .map(|s| {
                    let mut v: Vec<u32> = s.iter().copied().collect();
                    v.sort_unstable();
                    v
                })
                .unwrap_or_default(),
            Operand::Global(g) => global_objs.get(g).copied().into_iter().collect(),
            _ => Vec::new(),
        }
    };

    // Parameter address-space rules (Rule 2: addrspace(1) -> User, Rule 3: addrspace(3) -> Mmio)
    for (idx, (pname, _)) in func.params.iter().enumerate() {
        let as_id = func.param_addrspaces.get(idx).copied().unwrap_or(0);
        if as_id == 1 {
            if let Some(&oid) = root_objs.get(pname) {
                tag_obj(oid, RegionClass::User);
            }
        } else if as_id == 3 {
            if let Some(&oid) = root_objs.get(pname) {
                tag_obj(oid, RegionClass::Mmio);
            }
        }
    }

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::Load {
                    volatile,
                    addrspace,
                    ptr,
                    ..
                }
                | Inst::Store {
                    volatile,
                    addrspace,
                    ptr,
                    ..
                } => {
                    // Rule 1: volatile load/store (unless disabled by M308)
                    if *volatile && !mutant!("M308", true, false) {
                        for oid in resolve_op(ptr) {
                            tag_obj(oid, RegionClass::Volatile);
                        }
                    }
                    // Rule 2: __user (addrspace 1)
                    if *addrspace == 1 {
                        for oid in resolve_op(ptr) {
                            tag_obj(oid, RegionClass::User);
                        }
                    }
                    // Rule 3: __iomem (addrspace 3)
                    if *addrspace == 3 {
                        for oid in resolve_op(ptr) {
                            tag_obj(oid, RegionClass::Mmio);
                        }
                    }
                }
                Inst::Call {
                    callee,
                    args,
                    result,
                    ..
                } => {
                    // Rule 4: DMA-mapped / virtio ring init
                    if is_dma_or_ring_call(callee) {
                        if let Some(res) = result {
                            if let Some(&oid) = root_objs.get(res) {
                                tag_obj(oid, RegionClass::Dma);
                            }
                        }
                        if let Some((arg0, _)) = args.first() {
                            for oid in resolve_op(arg0) {
                                tag_obj(oid, RegionClass::Dma);
                            }
                        }
                    }
                    // Rule 5: copy_from_user / get_user source pointer -> User
                    if let Some(src_idx) = copy_from_user_src_arg(callee) {
                        if let Some((src_op, _)) = args.get(src_idx) {
                            for oid in resolve_op(src_op) {
                                tag_obj(oid, RegionClass::User);
                            }
                        }
                    }
                    // Rule 6 & Rule 3: READ_ONCE / WRITE_ONCE / smp_load_acquire / MMIO helpers
                    if is_shared_read_helper_call(callee) || is_shared_write_helper_call(callee) {
                        let cls = if callee.contains("mmio")
                            || callee.contains("ioread")
                            || callee.starts_with("read")
                        {
                            RegionClass::Mmio
                        } else {
                            RegionClass::Volatile
                        };
                        if let Some((arg0, _)) = args.first() {
                            for oid in resolve_op(arg0) {
                                tag_obj(oid, cls);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    for &oid in all_obj_ids {
        if mutant!("M306", true, false) && seen.insert(oid) {
            regions.push((oid, RegionClass::Volatile));
        }
    }

    let shared_flags = build_shared_flags_array(all_obj_ids, &regions);
    SharedRegionMap {
        regions,
        shared_flags,
    }
}

/// Scans an entire LLVM [`Module`] and builds a module-wide [`SharedRegionMap`].
pub fn classify_regions(module: &Module) -> SharedRegionMap {
    let mut next_id = 0u32;
    let mut global_objs = HashMap::new();
    let mut all_ids = Vec::new();
    for (gname, _) in &module.globals {
        let id = next_id;
        next_id += 1;
        global_objs.insert(gname.clone(), id);
        all_ids.push(id);
    }

    let mut merged_regions: Vec<(u32, RegionClass)> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();

    for func in &module.functions {
        let mut roots = HashMap::new();
        for (pname, pty) in &func.params {
            if *pty == Type::Ptr {
                let id = next_id;
                next_id += 1;
                roots.insert(pname.clone(), id);
                all_ids.push(id);
            }
        }
        for block in &func.blocks {
            for inst in &block.insts {
                match inst {
                    Inst::Alloca { result, .. } => {
                        let id = next_id;
                        next_id += 1;
                        roots.insert(result.clone(), id);
                        all_ids.push(id);
                    }
                    Inst::Call {
                        ret_ty: Type::Ptr,
                        result: Some(res),
                        ..
                    } => {
                        let id = next_id;
                        next_id += 1;
                        roots.insert(res.clone(), id);
                        all_ids.push(id);
                    }
                    _ => {}
                }
            }
        }
        let fmap = classify_function_regions(func, &roots, &global_objs, &all_ids);
        for (oid, cls) in fmap.regions {
            if seen.insert(oid) {
                merged_regions.push((oid, cls));
            }
        }
    }

    let shared_flags = build_shared_flags_array(&all_ids, &merged_regions);
    SharedRegionMap {
        regions: merged_regions,
        shared_flags,
    }
}
