//! Symbolic heap and memory synthesis from `probare-ir` [`AllocatorState`] and [`MemoryState`].
//!
//! Materializes symbolic pointers and heap chunks into concrete host allocations:
//! - Userspace C: `uint8_t *obj_<i> = (uint8_t *)calloc(1, <size>); assert(obj_<i> != NULL);`
//! - Linux KUnit: `uint8_t *obj_<i> = (uint8_t *)kunit_kzalloc(test, <size>, GFP_KERNEL); KUNIT_ASSERT_NOT_NULL(test, obj_<i>);`
//! - Explicit byte/word initialization ONLY for offsets constrained in `SymbolicObject::bytes`.
//! - Pointer rewriting inside `[base_i, base_i + size_i)` to `(T *)(obj_<i> + <offset>)`.
//! - Strict `0 -> NULL` mapping.
//! - Temporal `free(obj_<i>)` ordering when the violated obligation is `UseAfterFree` or `DoubleFree`.

use std::collections::BTreeMap;

use probare_ir::{AllocatorState, Formula, MemoryState, Term, DEFAULT_HEAP_BASE};

use crate::model_extract::{
    AllocId, ConcreteModel, ObligationKind, SymbolicObject,
};

/// Allocation runtime backend targeted by heap synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocBackend {
    /// Standard userspace C (`calloc` / `free` / `assert`).
    Userspace,
    /// Linux kernel KUnit (`kunit_kzalloc` / `kunit_kfree` / `KUNIT_ASSERT_NOT_NULL`).
    KUnit,
}

/// A synthesized host memory object corresponding to a symbolic allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SynthObject {
    /// Deterministic allocation ID.
    pub id: AllocId,
    /// Emitted C variable name (e.g. `obj_0`, `obj_1`).
    pub var_name: String,
    /// Symbolic base address modeled in SMT.
    pub base_addr: u64,
    /// Concrete allocation byte size (`>= 1`).
    pub size: u64,
    /// Explicitly constrained byte values (`offset -> value`).
    pub init_bytes: BTreeMap<u64, u8>,
    /// True when this object must be freed BEFORE calling the target function (UAF/DoubleFree).
    pub freed_before_call: bool,
    /// Temporal ordering index for pre-call frees.
    pub free_order: Option<usize>,
}

/// Ordered host setup operation emitted before calling the target function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemporalAction {
    /// Allocate zero-initialized buffer `var_name` of `size` bytes.
    Alloc {
        /// Allocation ID.
        id: AllocId,
        /// Emitted variable name.
        var_name: String,
        /// Allocation byte count.
        size: u64,
    },
    /// Initialize a single constrained byte at `var_name[offset] = value`.
    WriteByte {
        /// Target object variable name.
        var_name: String,
        /// Byte offset within the object.
        offset: u64,
        /// Byte value.
        value: u8,
    },
    /// Initialize a contiguous little-endian word (`width` in `{4, 8}`) at `offset`.
    WriteWord {
        /// Target object variable name.
        var_name: String,
        /// Byte offset within the object.
        offset: u64,
        /// Width in bytes (`4` or `8`).
        width: u8,
        /// Little-endian integer value.
        value: u64,
    },
    /// Free `var_name` in exact temporal order prior to target invocation.
    Free {
        /// Allocation ID.
        id: AllocId,
        /// Emitted variable name.
        var_name: String,
    },
}

/// Complete deterministic heap materialization plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeapPlan {
    /// Synthesized objects ordered deterministically by [`AllocId`].
    pub objects: BTreeMap<AllocId, SynthObject>,
    /// Ordered sequence of allocations, byte/word initializations, and temporal frees.
    pub setup_actions: Vec<TemporalAction>,
    /// Remaining live object variable names to free cleanly after target invocation.
    pub cleanup_frees: Vec<String>,
}

/// Pure deterministic term evaluator over [`ConcreteModel`] scalar/bool maps
/// (uses `BTreeMap` exclusively; never relies on `HashMap`).
fn eval_term_det(term: &Term, model: &ConcreteModel) -> Option<u128> {
    match term {
        Term::BitVecLit(v, w) => {
            let mask = if *w >= 128 {
                u128::MAX
            } else {
                (1u128 << w) - 1
            };
            Some(*v & mask)
        }
        Term::BigBitVecLit(bv, _) => Some(u128::from(bv.as_u64())),
        Term::BoolLit(b) => Some(u128::from(*b)),
        Term::Var(name, _) => {
            if let Some(&(_, v)) = model.raw_scalars.get(name) {
                Some(v)
            } else {
                model.raw_bools.get(name).map(|&b| u128::from(b))
            }
        }
        Term::BVAdd(a, b) => Some(eval_term_det(a, model)?.wrapping_add(eval_term_det(b, model)?)),
        Term::BVSub(a, b) => Some(eval_term_det(a, model)?.wrapping_sub(eval_term_det(b, model)?)),
        Term::BVMul(a, b) => Some(eval_term_det(a, model)?.wrapping_mul(eval_term_det(b, model)?)),
        Term::BVAnd(a, b) => Some(eval_term_det(a, model)? & eval_term_det(b, model)?),
        Term::BVOr(a, b) => Some(eval_term_det(a, model)? | eval_term_det(b, model)?),
        Term::BVXor(a, b) => Some(eval_term_det(a, model)? ^ eval_term_det(b, model)?),
        Term::ZeroExtend(_, a) => eval_term_det(a, model),
        Term::Extract(hi, lo, a) => {
            let v = eval_term_det(a, model)?;
            let w = hi.saturating_sub(*lo).saturating_add(1);
            let mask = if w >= 128 {
                u128::MAX
            } else {
                (1u128 << w) - 1
            };
            Some((v >> lo) & mask)
        }
        Term::Ite(cond, t, e) => {
            if eval_formula_det(cond, model)? {
                eval_term_det(t, model)
            } else {
                eval_term_det(e, model)
            }
        }
        _ => None,
    }
}

fn eval_formula_det(formula: &Formula, model: &ConcreteModel) -> Option<bool> {
    match formula {
        Formula::True => Some(true),
        Formula::False => Some(false),
        Formula::Var(name) => model.raw_bools.get(name).copied(),
        Formula::Not(p) => Some(!eval_formula_det(p, model)?),
        Formula::And(list) => {
            for f in list {
                if !eval_formula_det(f, model)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        Formula::Or(list) => {
            for f in list {
                if eval_formula_det(f, model)? {
                    return Some(true);
                }
            }
            Some(false)
        }
        Formula::Implies(a, b) => {
            if !eval_formula_det(a, model)? {
                Some(true)
            } else {
                eval_formula_det(b, model)
            }
        }
        Formula::Iff(a, b) => Some(eval_formula_det(a, model)? == eval_formula_det(b, model)?),
        Formula::Eq(a, b) => Some(eval_term_det(a, model)? == eval_term_det(b, model)?),
        Formula::BvULt(a, b) => Some(eval_term_det(a, model)? < eval_term_det(b, model)?),
        Formula::BvULe(a, b) => Some(eval_term_det(a, model)? <= eval_term_det(b, model)?),
        Formula::BvUGt(a, b) => Some(eval_term_det(a, model)? > eval_term_det(b, model)?),
        Formula::BvUGe(a, b) => Some(eval_term_det(a, model)? >= eval_term_det(b, model)?),
        _ => None,
    }
}

/// Walks `AllocatorState`, `MemoryState`, and `ConcreteModel` to synthesize a deterministic [`HeapPlan`].
pub fn synthesize_heap(
    model: &ConcreteModel,
    alloc_state: Option<&AllocatorState>,
    memory_state: Option<&MemoryState>,
    kind: &ObligationKind,
    max_buffer_size: u64,
) -> HeapPlan {
    let mut merged_objs: BTreeMap<AllocId, SymbolicObject> = model.objects.clone();
    let cap = max_buffer_size.max(1);
    let track_frees = kind.is_temporal_memory();

    // 1. Walk `AllocatorState::free_list` in exact allocation order.
    if let Some(alloc) = alloc_state {
        let mut free_seq = merged_objs
            .values()
            .filter_map(|o| o.free_order)
            .max()
            .map_or(0, |m| m.saturating_add(1));

        for chunk in &alloc.free_list {
            let base_addr = eval_term_det(&chunk.addr, model)
                .map_or(DEFAULT_HEAP_BASE, |v| (v & u128::from(u64::MAX)) as u64);
            let raw_size = eval_term_det(&chunk.size, model)
                .map_or(16, |v| (v & u128::from(u64::MAX)) as u64);
            let size = raw_size.clamp(1, cap);
            let is_free = eval_term_det(&chunk.is_free, model).is_some_and(|v| v != 0);

            let entry = merged_objs
                .entry(chunk.obj_id)
                .or_insert_with(|| SymbolicObject {
                    id: chunk.obj_id,
                    base_addr,
                    size,
                    bytes: BTreeMap::new(),
                    is_freed: false,
                    free_order: None,
                });

            if base_addr != 0 {
                entry.base_addr = base_addr;
            }
            entry.size = entry.size.max(size).min(cap.max(entry.size));
            if is_free {
                entry.is_freed = true;
                if entry.free_order.is_none() {
                    entry.free_order = Some(free_seq);
                    free_seq += 1;
                }
            }
        }
    }

    // 2. Walk `MemoryState::accesses` to ensure accesses that target a specific object
    //    (nearest preceding `base_addr <= addr`, without crossing into any later object)
    //    have sufficient byte capacity, and capture concrete stored bytes from `mem.array`.
    if let Some(mem) = memory_state {
        for &(_is_write, ref addr_term, width) in &mem.accesses {
            if let Some(addr_u128) = eval_term_det(addr_term, model) {
                let addr = (addr_u128 & u128::from(u64::MAX)) as u64;
                if addr == 0 {
                    continue;
                }
                // Find the owning object with the largest `base_addr <= addr`.
                let owner_id = merged_objs
                    .iter()
                    .filter(|(_, o)| o.base_addr != 0 && o.base_addr <= addr)
                    .max_by_key(|(_, o)| o.base_addr)
                    .map(|(&id, _)| id);
                if let Some(oid) = owner_id {
                    let next_base = merged_objs
                        .values()
                        .filter(|o| o.base_addr > merged_objs[&oid].base_addr)
                        .map(|o| o.base_addr)
                        .min();
                    if let Some(obj) = merged_objs.get_mut(&oid) {
                        let rel = addr - obj.base_addr;
                        let end = rel.saturating_add(u64::from(width.max(1)));
                        let max_non_overlapping = next_base
                            .map_or(cap, |nb| nb.saturating_sub(obj.base_addr).min(cap));
                        if end <= max_non_overlapping
                            && end > obj.size
                            && !matches!(kind, ObligationKind::Oob | ObligationKind::OobGep)
                        {
                            obj.size = end;
                        }
                    }
                }
            }
        }

        // Also walk Store chains on `mem.array` to capture concrete stored bytes.
        collect_memory_stores(&mem.array, model, &mut merged_objs);
    }

    // 3. Assign deterministic `obj_0`, `obj_1`, ... names sorted by AllocId.
    let mut objects = BTreeMap::new();
    let mut setup_actions = Vec::new();
    let mut cleanup_frees = Vec::new();
    let mut temporal_frees: Vec<(usize, AllocId, String)> = Vec::new();

    for (seq_idx, (&id, obj)) in merged_objs.iter().enumerate() {
        let var_name = format!("obj_{seq_idx}");
        let size = obj.size.max(1);
        let freed_before_call = track_frees && obj.is_freed;

        setup_actions.push(TemporalAction::Alloc {
            id,
            var_name: var_name.clone(),
            size,
        });

        // Emit explicit byte/word initialization ONLY for constrained offsets.
        emit_compact_byte_inits(&var_name, &obj.bytes, size, &mut setup_actions);

        if freed_before_call {
            temporal_frees.push((obj.free_order.unwrap_or(seq_idx), id, var_name.clone()));
        } else {
            cleanup_frees.push(var_name.clone());
        }

        objects.insert(
            id,
            SynthObject {
                id,
                var_name,
                base_addr: obj.base_addr,
                size,
                init_bytes: obj.bytes.clone(),
                freed_before_call,
                free_order: obj.free_order,
            },
        );
    }

    // Emit temporal `free(obj_<i>)` actions in exact temporal order for UAF / DoubleFree.
    temporal_frees.sort_by_key(|(order, id, _)| (*order, *id));
    for (_, id, var_name) in temporal_frees {
        setup_actions.push(TemporalAction::Free { id, var_name });
    }

    HeapPlan {
        objects,
        setup_actions,
        cleanup_frees,
    }
}

/// Extracts concrete `(addr, byte)` pairs from symbolic `Term::Store` chains on `MemoryState::array`.
fn collect_memory_stores(
    term: &Term,
    model: &ConcreteModel,
    objects: &mut BTreeMap<AllocId, SymbolicObject>,
) {
    if let Term::Store(base, idx, val) = term {
        collect_memory_stores(base, model, objects);
        if let (Some(addr_u128), Some(byte_u128)) =
            (eval_term_det(idx, model), eval_term_det(val, model))
        {
            let addr = (addr_u128 & u128::from(u64::MAX)) as u64;
            let byte = (byte_u128 & 0xff) as u8;
            if addr == 0 {
                return;
            }
            for obj in objects.values_mut() {
                let end = obj.base_addr.saturating_add(obj.size);
                if obj.base_addr != 0 && addr >= obj.base_addr && addr < end {
                    let off = addr - obj.base_addr;
                    obj.bytes.insert(off, byte);
                    return;
                }
            }
        }
    }
}

/// Groups contiguous 4-byte/8-byte aligned runs into word writes and leaves sparse
/// offsets as individual byte stores (never emitting writes for unconstrained zero bytes).
fn emit_compact_byte_inits(
    var_name: &str,
    bytes: &BTreeMap<u64, u8>,
    size: u64,
    actions: &mut Vec<TemporalAction>,
) {
    let offsets: Vec<u64> = bytes.keys().copied().filter(|&o| o < size).collect();
    let mut i = 0usize;
    while i < offsets.len() {
        let off = offsets[i];
        // Try coalescing 8 contiguous bytes at an 8-byte aligned offset.
        if off % 8 == 0
            && i + 7 < offsets.len()
            && offsets[i + 7] == off + 7
            && off.saturating_add(8) <= size
        {
            let mut word = 0u64;
            for k in 0..8u64 {
                let b = u64::from(bytes.get(&(off + k)).copied().unwrap_or(0));
                word |= b << (k * 8);
            }
            actions.push(TemporalAction::WriteWord {
                var_name: var_name.to_string(),
                offset: off,
                width: 8,
                value: word,
            });
            i += 8;
            continue;
        }
        // Try coalescing 4 contiguous bytes at a 4-byte aligned offset.
        if off % 4 == 0
            && i + 3 < offsets.len()
            && offsets[i + 3] == off + 3
            && off.saturating_add(4) <= size
        {
            let mut word = 0u64;
            for k in 0..4u64 {
                let b = u64::from(bytes.get(&(off + k)).copied().unwrap_or(0));
                word |= b << (k * 8);
            }
            actions.push(TemporalAction::WriteWord {
                var_name: var_name.to_string(),
                offset: off,
                width: 4,
                value: word,
            });
            i += 4;
            continue;
        }

        let value = bytes.get(&off).copied().unwrap_or(0);
        actions.push(TemporalAction::WriteByte {
            var_name: var_name.to_string(),
            offset: off,
            value,
        });
        i += 1;
    }
}

impl HeapPlan {
    /// Rewrites a symbolic pointer value into a concrete C expression referencing
    /// `obj_<i>` (with offset) or strictly `NULL` when `raw_addr == 0`.
    pub fn rewrite_pointer_c(
        &self,
        raw_addr: u64,
        target: Option<(AllocId, u64)>,
        c_type: &str,
    ) -> String {
        if raw_addr == 0 {
            return "NULL".to_string();
        }

        // 1. Direct containment check: raw_addr in [base_i, base_i + size_i).
        for obj in self.objects.values() {
            let end = obj.base_addr.saturating_add(obj.size);
            if obj.base_addr != 0 && raw_addr >= obj.base_addr && raw_addr < end {
                let offset = raw_addr - obj.base_addr;
                return format_c_ptr_cast(&obj.var_name, offset, c_type);
            }
        }

        // 2. Explicit `(AllocId, offset)` target from extraction.
        if let Some((id, offset)) = target {
            if let Some(obj) = self.objects.get(&id) {
                return format_c_ptr_cast(&obj.var_name, offset, c_type);
            }
        }

        // 3. Segmented pointer `(obj_id << 32) | offset`.
        let seg_id = raw_addr >> 32;
        let seg_off = raw_addr & 0xffff_ffff;
        if let Some(obj) = self.objects.get(&seg_id) {
            return format_c_ptr_cast(&obj.var_name, seg_off, c_type);
        }

        // 4. Near out-of-bounds offset past an object base (within 64 KiB) so ASan catches heap OOB.
        for obj in self.objects.values() {
            if obj.base_addr != 0 && raw_addr >= obj.base_addr {
                let offset = raw_addr - obj.base_addr;
                if offset <= 65_536 {
                    return format_c_ptr_cast(&obj.var_name, offset, c_type);
                }
            }
        }

        format!("({c_type})(uintptr_t)0x{raw_addr:x}ULL")
    }

    /// Renders setup C statements for either userspace (`calloc`/`assert`/`free`)
    /// or Linux KUnit (`kunit_kzalloc`/`KUNIT_ASSERT_NOT_NULL`/`kunit_kfree`).
    pub fn render_setup_c(&self, backend: AllocBackend, indent: &str) -> String {
        let mut out = String::new();
        for action in &self.setup_actions {
            match action {
                TemporalAction::Alloc { var_name, size, .. } => match backend {
                    AllocBackend::Userspace => {
                        out.push_str(&format!(
                            "{indent}uint8_t *{var_name} = (uint8_t *)calloc(1, {size}ULL);\n"
                        ));
                        out.push_str(&format!("{indent}assert({var_name} != NULL);\n"));
                    }
                    AllocBackend::KUnit => {
                        out.push_str(&format!(
                            "{indent}uint8_t *{var_name} = (uint8_t *)kunit_kzalloc(test, {size}ULL, GFP_KERNEL);\n"
                        ));
                        out.push_str(&format!(
                            "{indent}KUNIT_ASSERT_NOT_NULL(test, {var_name});\n"
                        ));
                    }
                },
                TemporalAction::WriteByte {
                    var_name,
                    offset,
                    value,
                } => {
                    out.push_str(&format!(
                        "{indent}{var_name}[{offset}ULL] = 0x{value:02x}U;\n"
                    ));
                }
                TemporalAction::WriteWord {
                    var_name,
                    offset,
                    width,
                    value,
                } => {
                    if *width == 8 {
                        out.push_str(&format!(
                            "{indent}{{ uint64_t _w = 0x{value:016x}ULL; memcpy({var_name} + {offset}ULL, &_w, 8); }}\n"
                        ));
                    } else {
                        let v32 = (*value & 0xffff_ffff) as u32;
                        out.push_str(&format!(
                            "{indent}{{ uint32_t _w = 0x{v32:08x}U; memcpy({var_name} + {offset}ULL, &_w, 4); }}\n"
                        ));
                    }
                }
                TemporalAction::Free { var_name, .. } => match backend {
                    AllocBackend::Userspace => {
                        out.push_str(&format!("{indent}free({var_name});\n"));
                    }
                    AllocBackend::KUnit => {
                        out.push_str(&format!("{indent}kunit_kfree(test, {var_name});\n"));
                    }
                },
            }
        }
        out
    }

    /// Renders post-call cleanup `free` statements for allocations still live after the target returns.
    pub fn render_cleanup_c(&self, backend: AllocBackend, indent: &str) -> String {
        let mut out = String::new();
        for var_name in &self.cleanup_frees {
            match backend {
                AllocBackend::Userspace => {
                    out.push_str(&format!("{indent}free({var_name});\n"));
                }
                AllocBackend::KUnit => {
                    out.push_str(&format!("{indent}kunit_kfree(test, {var_name});\n"));
                }
            }
        }
        out
    }
}

fn format_c_ptr_cast(var_name: &str, offset: u64, c_type: &str) -> String {
    if offset == 0 {
        format!("({c_type})({var_name})")
    } else {
        format!("({c_type})({var_name} + {offset}ULL)")
    }
}
