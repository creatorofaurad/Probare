//! LLVM IR heap/slab allocator lowering (`heap_model.rs`).
//!
//! Connects LLVM heap allocation (`malloc`, `calloc`, `kmalloc`, `kzalloc`,
//! `kmem_cache_alloc`, `zalloc`, `k_malloc`, `CxPlatAlloc*`) and deallocation
//! (`free`, `kfree`, `kmem_cache_free`, `zfree`, `k_free`, `CxPlatFree`) calls
//! to [`probare_ir::AllocatorState`], emitting [`SafetyPredicate::HeapCorruption`]
//! obligations on memory writes that could overwrite active freelist metadata (`fd`/`bk`).

use probare_core::mutant;
use probare_ir::{
    AllocatorState, Formula, SafetyPredicate, Term, DEFAULT_ARENA_SIZE, DEFAULT_HEAP_BASE,
};

use crate::labels::obligation_label;
use crate::lower::Obligation;

/// Emission context for heap-metadata safety obligations at a single instruction site.
#[derive(Clone, Copy, Debug)]
pub struct HeapEmitCtx<'a> {
    /// Enclosing function name.
    pub func_name: &'a str,
    /// Enclosing basic block label.
    pub block_name: &'a str,
    /// Instruction key / SSA name.
    pub instr_label: &'a str,
    /// Active path-condition hypotheses.
    pub hypotheses: &'a [Formula],
    /// Optional `!dbg` metadata ID.
    pub dbg_id: Option<u64>,
    /// Optional source line resolved from `!DILocation`.
    pub source_line: Option<u32>,
}

/// Initializes a fresh bounded [`AllocatorState`] for intra-procedural heap modeling.
pub fn new_function_allocator() -> AllocatorState {
    AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE)
}

/// Records a heap/slab allocation of `size_64` bytes for `obj_id` under `path_cond`.
pub fn record_heap_alloc(
    alloc_state: &mut AllocatorState,
    obj_id: u64,
    size_64: &Term,
    path_cond: &Formula,
) -> Term {
    alloc_state.malloc_transition(obj_id, size_64, path_cond)
}

/// Records an explicit or refcount-zero deallocation of `obj_id` under `path_cond`.
pub fn record_heap_free(alloc_state: &mut AllocatorState, obj_id: u64, path_cond: &Formula) {
    let mark_bit: u128 = if mutant!("M133", true, false) { 0 } else { 1 };
    alloc_state.free_transition(obj_id, path_cond, mark_bit);
}

/// Emits [`SafetyPredicate::HeapCorruption`] obligations checking that a `write_bytes`-byte
/// store to `(writer_obj_id, off)` does not corrupt any active free chunk's `fd`/`bk` header.
pub fn push_heap_write_obligations(
    alloc_state: &AllocatorState,
    writer_obj_id: u64,
    off: &Term,
    write_bytes: u64,
    ctx: &HeapEmitCtx<'_>,
    obligations: &mut Vec<Obligation>,
) {
    if mutant!("M132", true, false) {
        return;
    }
    let preds: Vec<SafetyPredicate> =
        alloc_state.check_write_safety(writer_obj_id, off, write_bytes);
    if preds.is_empty() {
        return;
    }
    let goals: Vec<Formula> = preds.iter().map(SafetyPredicate::to_formula).collect();
    let combined_goal = Formula::and(goals);
    obligations.push(Obligation {
        label: obligation_label(
            ctx.func_name,
            ctx.block_name,
            ctx.instr_label,
            "HeapCorruption",
        ),
        kind: "HeapCorruption".to_string(),
        hypotheses: ctx.hypotheses.to_vec(),
        goal: combined_goal,
        dbg_id: ctx.dbg_id,
        source_line: ctx.source_line,
    });
}
