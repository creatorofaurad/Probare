//! Reference-count lifecycle recognition and Logic IR obligation helpers (Stage 1).
//!
//! Recognizes C / kernel / RTOS reference-counting and object-allocation idioms in
//! LLVM SSA IR:
//! - Heap/slab allocators: `malloc`, `calloc`, `kmalloc`, `kzalloc`, `kcalloc`,
//!   `kmem_cache_alloc`, `kmem_cache_zalloc`, `zalloc`, `k_malloc`, `CxPlatAlloc`.
//! - Explicit deallocators: `free`, `kfree`, `kmem_cache_free`, `zfree`, `k_free`,
//!   `vfree`, `kvfree`, `ch_free`, `CxPlatFree`.
//! - Refcount APIs: `kref_init`, `kref_get`, `kref_put`, `refcount_set`,
//!   `refcount_inc`, `refcount_dec`, `refcount_dec_and_test`, `atomic_set`,
//!   `atomic_inc`, `atomic_dec`, `atomic_dec_and_test`, `atomic_dec_return`,
//!   `os_ref_init`, `os_ref_retain`, `os_ref_release`, `ch_retain`, `ch_release`,
//!   `CxPlatRefInitialize`, `CxPlatRefIncrement`, `CxPlatRefDecrement`.
//! - Struct-field refcount GEP names (`refcnt`, `refcount`, `kref`, `ref_count`,
//!   `ch_refcnt`, `use_cnt`) and `atomicrmw add`/`sub` operations.

use std::collections::HashSet;

use probare_core::mutant;
use probare_ir::predicates::{safe_free_liveness, safe_refcount_underflow, safe_use_after_free};
use probare_ir::{Formula, Term};

use crate::ir::{Function, Inst, Module, Operand, Type};
use crate::labels::obligation_label;
use crate::lower::Obligation;

/// Specification of a recognized heap or slab allocation call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocSpec {
    /// Argument index carrying element/byte size, if present (`None` for fixed-slab allocators).
    pub size_arg: Option<usize>,
    /// Argument index carrying element count (`calloc`/`kcalloc`), if present.
    pub count_arg: Option<usize>,
    /// Whether the allocator zero-initializes all bytes (`kzalloc`, `calloc`, `zalloc`).
    pub zero_init: bool,
}

/// Semantic category of a recognized reference-count helper call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefcountCallKind {
    /// Initializes reference count to `1` (`kref_init`, `os_ref_init`, `CxPlatRefInitialize`).
    InitOne,
    /// Sets reference count to explicit integer argument (`refcount_set(p, v)`, `atomic_set(p, v)`).
    SetVal {
        /// Argument index containing the new count.
        val_arg: usize,
    },
    /// Increments live reference count by `1` (`kref_get`, `refcount_inc`, `ch_retain`).
    Inc,
    /// Decrements reference count by `1` and automatically frees object when count hits `0`
    /// (`kref_put`, `ch_release`, `ch_release_locked`). Returns `1` if freed, `0` otherwise.
    DecAutoFree,
    /// Decrements reference count by `1` and returns `true`/`1` iff new count equals `0`,
    /// leaving explicit `kfree(obj)` to the caller (`refcount_dec_and_test`, `CxPlatRefDecrement`).
    DecAndTest,
    /// Decrements reference count by `1` and returns the remaining reference count
    /// (`os_ref_release`, `os_ref_release_locked`, `atomic_dec_return`).
    DecReturnRemaining,
    /// Decrements reference count by `1` with `void` return (`refcount_dec`, `atomic_dec`).
    DecVoid,
}

/// Strips leading `_` or wrapper suffixes (`_noprof`, `_node`) to match canonical kernel/libc symbol names.
fn canonical_callee(callee: &str) -> &str {
    let mut s = callee.trim_start_matches('_');
    loop {
        let mut changed = false;
        for suf in ["_noprof", "_node"] {
            if let Some(trimmed) = s.strip_suffix(suf) {
                s = trimmed.trim_start_matches('_');
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    s
}

/// Classifies a call target as a heap/slab allocation primitive, if recognized.
pub fn classify_alloc_call(callee: &str) -> Option<AllocSpec> {
    match canonical_callee(callee) {
        "malloc" | "kmalloc" | "k_malloc" | "kvmalloc" | "vmalloc" | "CxPlatAlloc"
        | "probare_alloc" => Some(AllocSpec {
            size_arg: Some(0),
            count_arg: None,
            zero_init: false,
        }),
        "kzalloc"
        | "kvzalloc"
        | "vzalloc"
        | "probare_zalloc"
        | "dma_alloc_coherent"
        | "dma_alloc_coherent_u32"
        | "dma_alloc_attrs"
        | "dmam_alloc_coherent" => Some(AllocSpec {
            size_arg: Some(0),
            count_arg: None,
            zero_init: true,
        }),
        "kmalloc_array" | "kvmalloc_array" => Some(AllocSpec {
            size_arg: Some(1),
            count_arg: Some(0),
            zero_init: false,
        }),
        "calloc" | "kcalloc" | "kvcalloc" => Some(AllocSpec {
            size_arg: Some(1),
            count_arg: Some(0),
            zero_init: true,
        }),
        "kmemdup" | "memdup_user" | "memdup_user_nul" | "vmemdup_user" | "sock_kmalloc"
        | "krealloc" => Some(AllocSpec {
            size_arg: Some(1),
            count_arg: None,
            zero_init: false,
        }),
        "kmem_cache_alloc" => Some(AllocSpec {
            size_arg: None,
            count_arg: None,
            zero_init: false,
        }),
        "kmem_cache_alloc_typed" => Some(AllocSpec {
            size_arg: Some(1),
            count_arg: None,
            zero_init: false,
        }),
        "kmem_cache_zalloc" | "zalloc" => Some(AllocSpec {
            size_arg: None,
            count_arg: None,
            zero_init: true,
        }),
        _ => None,
    }
}

/// Extracts the target pointer operand freed by a deallocation call, if recognized.
pub fn classify_free_call<'a>(callee: &str, args: &'a [(Operand, Type)]) -> Option<&'a Operand> {
    match canonical_callee(callee) {
        "free" | "kfree" | "k_free" | "vfree" | "kvfree" | "kfree_sensitive" | "ch_free"
        | "CxPlatFree" | "probare_free" => args.first().map(|(op, _)| op),
        "kmem_cache_free" | "zfree" => {
            if args.len() >= 2 && args[1].1 == Type::Ptr {
                Some(&args[1].0)
            } else {
                args.first().map(|(op, _)| op)
            }
        }
        _ => None,
    }
}

/// Classifies a call target as a reference-count operation on `args[0]`, if recognized.
pub fn classify_refcount_call(callee: &str) -> Option<RefcountCallKind> {
    match canonical_callee(callee) {
        "kref_init"
        | "os_ref_init"
        | "os_ref_init_raw"
        | "CxPlatRefInitialize"
        | "probare_ref_init" => Some(RefcountCallKind::InitOne),
        "refcount_set" | "atomic_set" => Some(RefcountCallKind::SetVal { val_arg: 1 }),
        "kref_get"
        | "refcount_inc"
        | "atomic_inc"
        | "os_ref_retain"
        | "os_ref_retain_locked"
        | "ch_retain"
        | "ch_retain_locked"
        | "CxPlatRefIncrement"
        | "k_obj_ref_inc"
        | "probare_ref_get" => Some(RefcountCallKind::Inc),
        "kref_put"
        | "ch_release"
        | "ch_release_locked"
        | "os_ref_release_live"
        | "probare_ref_put" => Some(RefcountCallKind::DecAutoFree),
        "refcount_dec_and_test" | "atomic_dec_and_test" | "CxPlatRefDecrement" => {
            Some(RefcountCallKind::DecAndTest)
        }
        "os_ref_release" | "os_ref_release_locked" | "atomic_dec_return" => {
            Some(RefcountCallKind::DecReturnRemaining)
        }
        "refcount_dec" | "atomic_dec" | "k_obj_ref_dec" => Some(RefcountCallKind::DecVoid),
        _ => None,
    }
}

/// Determines whether an SSA GEP name denotes a struct reference-count field
/// (produced by Clang `-fno-discard-value-names` from `obj->refcnt`, `obj->refcount`, `obj->kref`, etc.).
pub fn is_refcount_field_name(ssa_name: &str) -> bool {
    let mut base = ssa_name;
    while let Some(pos) = base.rfind('.') {
        let tail = &base[pos + 1..];
        let is_unroll = tail
            .strip_prefix('k')
            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
        if is_unroll || tail == "merge" || tail.chars().all(|c| c.is_ascii_digit()) {
            base = &base[..pos];
        } else {
            break;
        }
    }
    let trimmed = base.trim_end_matches(|c: char| c.is_ascii_digit());
    let low = trimmed.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "refcnt" | "refcount" | "kref" | "ref_count" | "ch_refcnt" | "use_cnt"
    )
}

/// Infers a minimum byte size for an unsized slab allocation (`kmem_cache_alloc`/`zalloc`)
/// by inspecting `getelementptr` struct/array types derived from `alloc_ssa_name`.
pub fn infer_slab_object_size(func: &Function, module: &Module, alloc_ssa_name: &str) -> u64 {
    let mut aliases: HashSet<String> = HashSet::new();
    aliases.insert(alloc_ssa_name.to_string());
    let mut max_size: u64 = 64;

    for block in &func.blocks {
        for inst in &block.insts {
            if let Inst::GetElementPtr {
                ty, base, result, ..
            } = inst
            {
                if matches!(base, Operand::Local(b) if aliases.contains(b)) {
                    aliases.insert(result.clone());
                    let inferred = match ty {
                        Type::Other(s) => module
                            .structs
                            .iter()
                            .find(|(n, _)| n == s)
                            .map(|(_, l)| l.size)
                            .unwrap_or(64),
                        Type::Array(n, elem) => {
                            let esz = crate::ir::size_and_align(elem).map(|(s, _)| s).unwrap_or(8);
                            n.saturating_mul(esz)
                        }
                        other => crate::ir::size_and_align(other)
                            .map(|(s, _)| s)
                            .unwrap_or(64),
                    };
                    max_size = max_size.max(inferred);
                }
            }
        }
    }
    max_size
}

/// Determines whether a root pointer local (`param` or `alloca`) or any GEP/Phi/Select alias
/// of it participates in refcounting, explicit deallocation, `atomicrmw`, or a refcount struct field.
pub fn is_root_ptr_lifecycle_tracked(func: &Function, root_local: &str) -> bool {
    let mut aliases: HashSet<String> = HashSet::new();
    aliases.insert(root_local.to_string());

    let mut changed = true;
    while changed {
        changed = false;
        for block in &func.blocks {
            for inst in &block.insts {
                match inst {
                    Inst::GetElementPtr { base, result, .. } => {
                        if matches!(base, Operand::Local(b) if aliases.contains(b))
                            && aliases.insert(result.clone())
                        {
                            changed = true;
                        }
                    }
                    Inst::Phi {
                        ty: Type::Ptr,
                        incoming,
                        result,
                    } => {
                        let hit = incoming
                            .iter()
                            .any(|(op, _)| matches!(op, Operand::Local(n) if aliases.contains(n)));
                        if hit && aliases.insert(result.clone()) {
                            changed = true;
                        }
                    }
                    Inst::Select {
                        ty: Type::Ptr,
                        t,
                        f,
                        result,
                        ..
                    } => {
                        let hit = matches!(t, Operand::Local(n) if aliases.contains(n))
                            || matches!(f, Operand::Local(n) if aliases.contains(n));
                        if hit && aliases.insert(result.clone()) {
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::GetElementPtr { base, result, .. } => {
                    if matches!(base, Operand::Local(b) if aliases.contains(b))
                        && is_refcount_field_name(result)
                    {
                        return true;
                    }
                }
                Inst::AtomicRmw {
                    ptr: Operand::Local(p),
                    ..
                } => {
                    if aliases.contains(p) {
                        return true;
                    }
                }
                Inst::Call { callee, args, .. } => {
                    if let Some(Operand::Local(p)) = classify_free_call(callee, args) {
                        if aliases.contains(p) {
                            return true;
                        }
                    }
                    if classify_refcount_call(callee).is_some() {
                        if let Some((Operand::Local(p), _)) = args.first() {
                            if aliases.contains(p) {
                                return true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// Source context attached when emitting a temporal liveness or refcount obligation.
#[derive(Clone, Copy, Debug)]
pub struct RefcountEmitCtx<'a> {
    /// Enclosing function name.
    pub func_name: &'a str,
    /// Enclosing basic-block label.
    pub block_name: &'a str,
    /// Instruction key for obligation labeling.
    pub instr_label: &'a str,
    /// Path-condition hypotheses active at this program point.
    pub hypotheses: &'a [Formula],
    /// Optional `!dbg` metadata ID.
    pub dbg_id: Option<u64>,
    /// Optional resolved source line number.
    pub source_line: Option<u32>,
}

/// Pushes a `UseAfterFree` obligation (`freed == 0 && refcount > 0`) when `M124` is inactive.
pub fn push_uaf_obligation(
    ctx: &RefcountEmitCtx<'_>,
    rc: &Term,
    fr: &Term,
    obligations: &mut Vec<Obligation>,
) {
    if mutant!("M124", false, true) {
        obligations.push(Obligation {
            label: obligation_label(
                ctx.func_name,
                ctx.block_name,
                ctx.instr_label,
                "UseAfterFree",
            ),
            kind: "UseAfterFree".to_string(),
            hypotheses: ctx.hypotheses.to_vec(),
            goal: safe_use_after_free(rc.clone(), fr.clone()),
            dbg_id: ctx.dbg_id,
            source_line: ctx.source_line,
        });
    }
}

/// Pushes a `UseAfterFree` double-free check (`freed == 0`) on explicit deallocation.
pub fn push_free_liveness_obligation(
    ctx: &RefcountEmitCtx<'_>,
    fr: &Term,
    obligations: &mut Vec<Obligation>,
) {
    if mutant!("M124", false, true) {
        obligations.push(Obligation {
            label: obligation_label(
                ctx.func_name,
                ctx.block_name,
                ctx.instr_label,
                "UseAfterFree",
            ),
            kind: "UseAfterFree".to_string(),
            hypotheses: ctx.hypotheses.to_vec(),
            goal: safe_free_liveness(fr.clone()),
            dbg_id: ctx.dbg_id,
            source_line: ctx.source_line,
        });
    }
}

/// Pushes a `RefcountUnderflow` obligation (`freed == 0 && refcount > 0`) when `M125` is inactive.
pub fn push_refcount_underflow_obligation(
    ctx: &RefcountEmitCtx<'_>,
    rc: &Term,
    fr: &Term,
    obligations: &mut Vec<Obligation>,
) {
    if mutant!("M125", false, true) {
        obligations.push(Obligation {
            label: obligation_label(
                ctx.func_name,
                ctx.block_name,
                ctx.instr_label,
                "RefcountUnderflow",
            ),
            kind: "RefcountUnderflow".to_string(),
            hypotheses: ctx.hypotheses.to_vec(),
            goal: safe_refcount_underflow(rc.clone(), fr.clone()),
            dbg_id: ctx.dbg_id,
            source_line: ctx.source_line,
        });
    }
}
