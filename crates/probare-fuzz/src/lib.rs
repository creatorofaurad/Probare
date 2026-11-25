//! Directed hybrid verification and fuzzing engine (`probare-fuzz`).
//!
//! Public modules:
//! - [`config`]: `probare.toml` configuration parser, CLI override merger, and RAM auto-scaler.
//! - [`map`]: Basic-block dual-solver (`Z3` + `cvc5`) verification mapper (`PROVED` / `REFUTED` / `UNKNOWN`).
//! - [`seeds`]: Path-constraint SMT model extraction and concrete seed synthesizer.
//! - [`daemon`]: Async Unix-domain socket server (`PROBARE_IPC_V2`) solving stuck branches for AFL++.
//! - [`harness_gen`]: Automatic C fuzz/sanitizer harness generator from LLVM SSA IR (`.ll`).
//! - [`run`]: End-to-end AFL++ / native directed fuzzing orchestrator.
//! - [`triage`]: Concrete IR + sanitizer crash confirmation, 1,000-eval minimizer, standalone `exploit.c` synthesis, SARIF 2.1.0, and `.pch` v2 sealing.
//! - [`pch_fuzz`]: 256-byte `LPCH` v2 certificate emission and verification helpers.

pub mod config;
pub mod daemon;
pub mod harness_gen;
pub mod kernel_fuzz;
pub mod map;
pub mod pch_fuzz;
pub mod run;
pub mod seeds;
pub mod triage;

pub use config::{CliOverrides, FuzzConfig};
pub use daemon::{
    spawn_fuzz_daemon, DaemonHandle, OP_GET_SEEDS, OP_QUEUE_FILTER, OP_SHUTDOWN, OP_SOLVE_STUCK,
};
pub use harness_gen::{
    compile_c_harness, generate_c_harness, generate_ops_harness, GeneratedHarness, OpSpec, OpsTable,
};
pub use map::{
    build_map, build_map_with_includes, BlockVerdict, ParamSpec, ProbareMap, VerdictStatus,
};
pub use pch_fuzz::{emit_fuzz_pch, emit_verdict_pch, verify_fuzz_pch, PchFuzzSummary};
pub use run::{audit_target_c, link_subsystem, run_fuzz_session, AuditOutcome, FuzzSessionReport};
pub use seeds::{
    synthesize_heap_feng_shui_seed, synthesize_race_schedule_seed, synthesize_seeds,
    synthesize_seeds_mut, synthesize_uaf_lifecycle_seed, FuzzSeed,
};
pub use triage::{triage_crashes, triage_crashes_with_harness, TriageResult};
