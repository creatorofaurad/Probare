//! LLVM IR text frontend (playbook T5, decisions D1/D2/D3/D4).
//!
//! Reads a textual `.ll` file produced by clang (D2 flags) and verifies each
//! function against the existing SMT back end. Everything outside the
//! supported subset is reported as `Unsupported`, never silently ignored.

pub mod block_lower;
pub mod cegar;
pub mod debuginfo;
pub mod error;
pub mod evex_lowering;
pub mod ir;
pub mod labels;
pub mod loop_estimator;
pub mod lower;
pub mod parser;
pub mod replay;
pub mod unroll;
pub mod verify;

pub use block_lower::{lower_function_blocks, LoweredBlock, LoweredCfg, TseitinDef};
pub use cegar::verify_with_cegar;
pub use error::{LlvmError, LlvmResult};
pub use evex_lowering::{lower_and_validate_evex, VectorizedLoopEmission};
pub use ir::{Module, Type};
pub use loop_estimator::{estimate_function_loop_bounds, LoopBoundEstimate};
pub use lower::{lower_function, lower_module, LoweredFunction, Obligation, ParamInfo};
pub use parser::{parse_module, parse_module_lenient};
pub use unroll::{has_loop, unroll_function, MAX_UNROLL_COPIES};
pub use verify::{
    verify_ll, verify_module_with_bound, verify_module_with_options, verify_module_with_solver,
    LlvmFunctionReport, LlvmObligationReport, LlvmVerificationReport, DEFAULT_UNWIND_BOUND,
    MAX_UNWIND_BOUND,
};

/// What replay engine produced the model replay result for this report.
/// The `.prb` path uses `interp`; the C path uses the concrete IR evaluator.
pub const REPLAY_ENGINE: &str = "concrete_ir_eval";
