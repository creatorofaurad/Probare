//! LLVM IR text frontend (playbook T5, decisions D1/D2/D3/D4).
//!
//! Reads a textual `.ll` file produced by clang (D2 flags) and verifies each
//! function against the existing SMT back end. Everything outside the
//! supported subset is reported as `Unsupported`, never silently ignored.

pub mod accelerate;
pub mod assumptions;
pub mod block_lower;
pub mod cegar;
pub mod cegar_interp;
pub mod concurrency;
pub mod debuginfo;
pub mod error;
pub mod evex_lowering;
pub mod heap_model;
pub mod ir;
pub mod labels;
pub mod loop_estimator;
pub mod lower;
pub mod parser;
pub mod refcount;
pub mod replay;
pub mod shared_region;
pub mod size_overflow;
pub mod summary;
pub mod taint_diff;
pub mod type_graph;
pub mod unroll;
pub mod verify;

pub use accelerate::{
    accelerate_or_unroll_function, detect_induction, AcceleratedLoop, InductionVar, LoopInfo,
};
pub use assumptions::{
    parse_assumptions_json, FunctionAssumptions, ParamAssumption, VerifyOptions,
};
pub use block_lower::{
    lower_function_blocks, lower_function_blocks_compact, LoweredBlock, LoweredCfg, TseitinDef,
    TseitinSlicer,
};
pub use cegar::verify_with_cegar;
pub use cegar_interp::{cegar_interp, CegarOutcome};
pub use concurrency::{SyncKind, ThreadInfo, DEFAULT_CTX_BOUND};
pub use error::{LlvmError, LlvmResult};
pub use evex_lowering::{lower_and_validate_evex, VectorizedLoopEmission};
pub use ir::{Module, Type};
pub use loop_estimator::{estimate_function_loop_bounds, LoopBoundEstimate};
pub use lower::{lower_function, lower_module, LoweredFunction, Obligation, ParamInfo};
pub use parser::{parse_module, parse_module_for_funcs, parse_module_lenient};
pub use refcount::{classify_alloc_call, classify_free_call, AllocSpec};
pub use shared_region::{classify_regions, RegionClass, SharedRegionMap};
pub use size_overflow::{analyze_size_overflow_ops, size_overflow_formula, SizeSinkKind};
pub use summary::{compute_summaries, FunctionSummary, SUMMARY_BLOCK_THRESHOLD};
pub use taint_diff::{
    classify_taint_sink_arg, classify_taint_source_call, is_capability_guard_call,
    is_taint_sanitizer_call, verify_differential_equivalence,
};
pub use type_graph::{build_type_graph, FieldInfo, TypeGraph, TypeNode};
pub use unroll::{has_loop, unroll_function, MAX_UNROLL_COPIES};
pub use verify::{
    verify_ll, verify_module_with_bound, verify_module_with_config, verify_module_with_options,
    verify_module_with_solver, LlvmFunctionReport, LlvmObligationReport, LlvmVerificationReport,
    DEFAULT_UNWIND_BOUND, MAX_UNWIND_BOUND,
};

/// What replay engine produced the model replay result for this report.
/// The `.prb` path uses `interp`; the C path uses the concrete IR evaluator.
pub const REPLAY_ENGINE: &str = "concrete_ir_eval";
