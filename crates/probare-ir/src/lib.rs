//! Logic IR for verification conditions: sorts, terms, formulas.
//!
//! Backend-neutral. The SMT-LIB and WhyML emitters both consume this IR, which
//! is what lets tests compare the two paths.

pub mod allocator_model;
pub mod bigint;
pub mod c_path;
pub mod eval;
pub mod formula;
pub mod kernel;
pub mod memory;
pub mod predicates;
pub mod sort;
pub mod taint;
pub mod term;

pub use allocator_model::{
    align_chunk_size_64, safe_heap_corruption, AllocatorState, Chunk, DEFAULT_ARENA_SIZE,
    DEFAULT_HEAP_BASE, DEFAULT_K_ALLOC, FREE_CHUNK_METADATA_BYTES,
};
pub use bigint::BigBv;
pub use c_path::*;
pub use eval::{eval_formula, eval_safety_predicate, eval_term, EvalError, ModelValue};
pub use formula::Formula;
pub use kernel::KernelObligationKind;
pub use memory::{generate_strict_aliasing_assertion, MemoryState, ObligationKind};
pub use predicates::*;
pub use sort::Sort;
pub use taint::{safe_taint_sink, TaintSource, TaintState};
pub use term::Term;
