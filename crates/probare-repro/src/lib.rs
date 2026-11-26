//! Automatic standalone C, Rust, and Linux KUnit crash reproducer synthesis and live
//! sanitizer validation from SMT `SAT` counterexamples.
//!
//! This crate is untrusted (`trust = "untrusted"`) and has zero impact on the `probare-verify` TCB.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod composed;
pub mod emit_c;
pub mod emit_rs;
pub mod heap_synth;
pub mod kernel_kunit;
pub mod minimize;
pub mod model_extract;
pub mod oracle;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use probare_ir::{AllocatorState, Formula, MemoryState};
use probare_solver::NormalizedModel;
use probare_verdict::Outcome;

pub use composed::{
    concrete_val_to_c_expr, emit_kunit_test_c, emit_test_repro_c, emit_test_repro_rs,
    render_composed_c_test, synthesize_and_validate_composed, ComposedArgWiring,
    ComposedReproArtifacts, ComposedStepTarget, ComposedTargetSpec, DefectPromotion,
};
pub use emit_c::{emit_c_reproducer, render_c_reproducer, CTargetSpec, EmittedCRepro};
pub use emit_rs::{
    emit_rust_reproducer, render_rust_reproducer, EmittedRustRepro, RustEmitMode, RustTargetSpec,
};
pub use heap_synth::{synthesize_heap, AllocBackend, HeapPlan, SynthObject, TemporalAction};
pub use kernel_kunit::{
    emit_kunit_reproducer, render_kunit_reproducer, EmittedKUnitRepro, KernelTargetSpec,
};
pub use minimize::{
    minimize_model_offline, minimize_with_smt, MinimizeConfig, DEFAULT_MAX_BUFFER_SIZE,
};
pub use model_extract::{
    extract_concrete_model, extract_from_raw_solver_output, parse_raw_solver_model, AllocId,
    ConcreteModel, ConcreteVal, ObligationKind, ParamSpec, ParamType, ReproError, SymbolicObject,
};
pub use oracle::{
    crash_matches_target, detect_sanitizer_crash, validate_c_reproducer,
    validate_c_reproducer_multi_target, OracleConfig, ReproVerdict, SanitizerKind,
    DEFAULT_EXEC_TIMEOUT,
};

/// End-to-end reproducer synthesis and live validation request for a single `SAT` obligation.
#[derive(Clone, Debug)]
pub struct ReproRequest {
    /// Target C function, source file, flags, and typed parameter specifications.
    pub target: CTargetSpec,
    /// Raw Z3 or cvc5 SMT-LIB2 stdout (used when `normalized_model` is `None`).
    pub raw_solver_output: Option<String>,
    /// Pre-parsed normalized solver model (takes precedence over `raw_solver_output`).
    pub normalized_model: Option<NormalizedModel>,
    /// Optional SMT hypotheses enabling bounded Z3 minimization re-queries.
    pub hypotheses: Vec<Formula>,
    /// Optional SMT safety goal enabling bounded Z3 minimization re-queries.
    pub goal: Option<Formula>,
    /// Optional symbolic heap/slab [`AllocatorState`] from `probare-ir`.
    pub alloc_state: Option<AllocatorState>,
    /// Optional symbolic byte-addressed [`MemoryState`] from `probare-ir`.
    pub memory_state: Option<MemoryState>,
    /// Counterexample minimization settings.
    pub minimize_config: MinimizeConfig,
    /// Hard wall-clock timeout for executing the compiled sanitizer binary.
    pub exec_timeout: Duration,
}

impl ReproRequest {
    /// Constructs a [`ReproRequest`] from a pre-parsed [`NormalizedModel`].
    pub fn from_normalized_model(target: CTargetSpec, model: NormalizedModel) -> Self {
        Self {
            target,
            raw_solver_output: None,
            normalized_model: Some(model),
            hypotheses: Vec::new(),
            goal: None,
            alloc_state: None,
            memory_state: None,
            minimize_config: MinimizeConfig::default(),
            exec_timeout: DEFAULT_EXEC_TIMEOUT,
        }
    }

    /// Constructs a [`ReproRequest`] from raw Z3/cvc5 SMT-LIB2 stdout.
    pub fn from_raw_solver_output(target: CTargetSpec, raw_stdout: impl Into<String>) -> Self {
        Self {
            target,
            raw_solver_output: Some(raw_stdout.into()),
            normalized_model: None,
            hypotheses: Vec::new(),
            goal: None,
            alloc_state: None,
            memory_state: None,
            minimize_config: MinimizeConfig::default(),
            exec_timeout: DEFAULT_EXEC_TIMEOUT,
        }
    }
}

/// Full structured output of [`synthesize_and_validate_detailed`].
#[derive(Clone, Debug)]
pub struct ReproArtifacts {
    /// Final live sanitizer validation verdict.
    pub verdict: ReproVerdict,
    /// Minimized typed concrete model used for code generation.
    pub model: ConcreteModel,
    /// Synthesized deterministic heap plan.
    pub heap: HeapPlan,
    /// Path to the emitted `repro_<fn>.c`.
    pub repro_c_path: PathBuf,
    /// Path to the emitted executable `run_repro.sh`.
    pub run_sh_path: PathBuf,
    /// Path to `crash.log` when [`ReproVerdict::ConfirmedBug`] was observed.
    pub crash_log_path: Option<PathBuf>,
    /// Probare specification version embedded in artifacts.
    pub spec_version: &'static str,
}

/// Computes the canonical report verdict string after running live reproducer validation.
///
/// - Upgrades to `"confirmed_bug"` ONLY when [`ReproVerdict::ConfirmedBug`] was observed.
/// - On [`ReproVerdict::SpuriousOrUnmodeledEnv`], downgrades unconfirmed refutations to
///   `"possible_violation"` and never promotes to `"confirmed_bug"`.
pub fn verdict_label_with_repro(solver_outcome: &Outcome, repro: &ReproVerdict) -> &'static str {
    match repro {
        ReproVerdict::ConfirmedBug { .. } => "confirmed_bug",
        ReproVerdict::SpuriousOrUnmodeledEnv { .. } => match solver_outcome {
            Outcome::RefutedConfirmed { .. }
            | Outcome::Refuted
            | Outcome::PossibleViolation => "possible_violation",
            other => other.code(),
        },
    }
}

/// Synthesizes, compiles, executes, and empirically validates a standalone C crash reproducer
/// in `out_dir`, returning full [`ReproArtifacts`].
pub fn synthesize_and_validate_detailed(
    req: &ReproRequest,
    out_dir: &Path,
) -> Result<ReproArtifacts, ReproError> {
    let norm = match (&req.normalized_model, &req.raw_solver_output) {
        (Some(m), _) => m.clone(),
        (None, Some(raw)) => parse_raw_solver_model(raw)?,
        (None, None) => {
            return Err(ReproError::MalformedModel(
                "neither normalized_model nor raw_solver_output provided".to_string(),
            ));
        }
    };

    let model = if let Some(ref goal) = req.goal {
        minimize_with_smt(
            &req.hypotheses,
            goal,
            &norm,
            &req.target.func_name,
            &req.target.params,
            &req.minimize_config,
        )?
    } else {
        let extracted =
            extract_concrete_model(&norm, &req.target.func_name, &req.target.params)?;
        minimize_model_offline(&extracted, &req.minimize_config)
    };

    let heap = synthesize_heap(
        &model,
        req.alloc_state.as_ref(),
        req.memory_state.as_ref(),
        &req.target.obligation_kind,
        req.minimize_config.max_buffer_size,
    );

    let emitted = emit_c_reproducer(&req.target, &model, &heap, out_dir)?;

    let mut oracle_cfg = OracleConfig::new(
        &req.target.func_name,
        &req.target.source_path,
        req.target.obligation_kind.clone(),
    );
    oracle_cfg.include_dirs = req.target.include_dirs.clone();
    oracle_cfg.defines = req.target.defines.clone();
    oracle_cfg.exec_timeout = req.exec_timeout;

    let verdict = validate_c_reproducer(&emitted.repro_c_path, &oracle_cfg);

    let crash_log_path = if let ReproVerdict::ConfirmedBug { ref crash_log, .. } = verdict {
        let log_path = out_dir.join("crash.log");
        fs::write(&log_path, crash_log).map_err(|e| {
            ReproError::Io(format!("failed to write '{}': {e}", log_path.display()))
        })?;
        Some(log_path)
    } else {
        None
    };

    Ok(ReproArtifacts {
        verdict,
        model,
        heap,
        repro_c_path: emitted.repro_c_path,
        run_sh_path: emitted.run_sh_path,
        crash_log_path,
        spec_version: probare_core::SPEC_VERSION,
    })
}

/// Primary entry point: synthesizes `repro_<fn>.c` + `run_repro.sh` into `out_dir`,
/// compiles and executes it under live ASan+UBSan, writes `crash.log` on confirmation,
/// and returns the resulting [`ReproVerdict`].
pub fn synthesize_and_validate(
    req: &ReproRequest,
    out_dir: &Path,
) -> Result<ReproVerdict, ReproError> {
    let artifacts = synthesize_and_validate_detailed(req, out_dir)?;
    Ok(artifacts.verdict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::process::Command;

    use probare_ir::{Sort, Term, DEFAULT_ARENA_SIZE, DEFAULT_HEAP_BASE};
    use probare_solver::NormalizedValue;

    fn unique_tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "probare_repro_test_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn test_model_extract_typed_params_null_and_strict_rejections() {
        let z3_out = r#"sat
((demo.a #xffffffff)
 (demo.b #x000000000000002a)
 (demo.p #x0000000000000000)
 (demo.q #x0000000040000004)
 (demo.flag true)
 (demo.s #x0000000700000005)
 (demo.arr (store ((as const (Array (_ BitVec 64) (_ BitVec 32))) #x00000000) #x0000000000000001 #x00000009))
 (global.mem.0 (let ((a!1 (store ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00) #x0000000040000000 #x41)))
                 (store a!1 #x0000000040000004 #x7f))))
"#;
        let params = vec![
            ParamSpec::new(0, "a", "demo.a", ParamType::Int { bits: 32 }),
            ParamSpec::new(1, "b", "demo.b", ParamType::UInt { bits: 64 }),
            ParamSpec::new(
                2,
                "p",
                "demo.p",
                ParamType::Ptr {
                    pointee: Box::new(ParamType::Int { bits: 32 }),
                    c_type: "int *".to_string(),
                },
            ),
            ParamSpec::new(
                3,
                "q",
                "demo.q",
                ParamType::Ptr {
                    pointee: Box::new(ParamType::UInt { bits: 8 }),
                    c_type: "uint8_t *".to_string(),
                },
            ),
            ParamSpec::new(4, "flag", "demo.flag", ParamType::Bool),
            ParamSpec::new(
                5,
                "s",
                "demo.s",
                ParamType::Struct {
                    name: "Pair".to_string(),
                    size_bytes: 8,
                    fields: vec![
                        ("lo".to_string(), 0, ParamType::UInt { bits: 32 }),
                        ("hi".to_string(), 4, ParamType::UInt { bits: 32 }),
                    ],
                },
            ),
            ParamSpec::new(
                6,
                "arr",
                "demo.arr",
                ParamType::Array {
                    elem: Box::new(ParamType::UInt { bits: 32 }),
                    len: 2,
                },
            ),
        ];

        let extracted = match extract_from_raw_solver_output(z3_out, "demo", &params) {
            Ok(m) => m,
            Err(e) => panic!("expected clean extraction, got {e}"),
        };

        assert_eq!(
            extracted.args.get(&0),
            Some(&ConcreteVal::Int {
                bits: 32,
                value: -1
            })
        );
        assert_eq!(
            extracted.args.get(&1),
            Some(&ConcreteVal::UInt {
                bits: 64,
                value: 42
            })
        );
        assert_eq!(
            extracted.args.get(&2),
            Some(&ConcreteVal::Ptr {
                raw_addr: 0,
                target: None
            })
        );
        assert_eq!(
            extracted.args.get(&3),
            Some(&ConcreteVal::Ptr {
                raw_addr: 0x4000_0004,
                target: Some((0, 4))
            })
        );
        assert_eq!(extracted.args.get(&4), Some(&ConcreteVal::Bool(true)));
        assert!(matches!(
            extracted.args.get(&5),
            Some(ConcreteVal::Struct { name, .. }) if name == "Pair"
        ));
        assert_eq!(
            extracted.args.get(&6),
            Some(&ConcreteVal::Array {
                elems: vec![
                    ConcreteVal::UInt { bits: 32, value: 0 },
                    ConcreteVal::UInt { bits: 32, value: 9 },
                ]
            })
        );

        let Some(obj0) = extracted.objects.get(&0) else {
            panic!("expected arena object 0");
        };
        assert_eq!(obj0.bytes.get(&0), Some(&0x41));
        assert_eq!(obj0.bytes.get(&4), Some(&0x7f));

        // Reject malformed output explicitly.
        assert!(matches!(
            extract_from_raw_solver_output("sat\n((demo.a #x12", "demo", &params),
            Err(ReproError::MalformedModel(_))
        ));
        assert!(matches!(
            extract_from_raw_solver_output("unsat\n", "demo", &params),
            Err(ReproError::MalformedModel(_))
        ));

        // Reject incomplete model explicitly instead of defaulting to zero.
        let incomplete = "sat\n((demo.a #x00000001))\n";
        assert!(matches!(
            extract_from_raw_solver_output(incomplete, "demo", &params),
            Err(ReproError::IncompleteModel { missing }) if !missing.is_empty()
        ));
    }

    #[test]
    fn test_minimize_clamps_oversized_buffers_and_requeries_smt() {
        // 1. Offline clamping of huge symbolic buffer.
        let mut model = ConcreteModel::default();
        let mut bytes = BTreeMap::new();
        bytes.insert(4, 0xAB);
        model.objects.insert(
            1,
            SymbolicObject {
                id: 1,
                base_addr: 0x4000_0000,
                size: 1_000_000,
                bytes,
                is_freed: false,
                free_order: None,
            },
        );
        let cfg = MinimizeConfig::default();
        let shrunk = minimize_model_offline(&model, &cfg);
        let Some(obj) = shrunk.objects.get(&1) else {
            panic!("missing object 1");
        };
        assert!(obj.size <= DEFAULT_MAX_BUFFER_SIZE);
        assert!(obj.size >= 5);
        assert_eq!(obj.bytes.get(&4), Some(&0xAB));

        // 2. Live Z3 minimization turns ugly 64-bit constant into small non-zero integer.
        let x = Term::var("f.x", Sort::BitVec(32));
        let hyps = vec![Formula::BvUGt(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(10, 32)),
        )];
        let goal = Formula::BvULt(Box::new(x), Box::new(Term::bv_lit(5, 32)));
        let mut ugly = NormalizedModel::default();
        ugly.bindings.insert(
            "f.x".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 0x7fff_ff00,
            },
        );
        let params = vec![ParamSpec::new(
            0,
            "x",
            "f.x",
            ParamType::UInt { bits: 32 },
        )];
        let min_model = match minimize_with_smt(&hyps, &goal, &ugly, "f", &params, &cfg) {
            Ok(m) => m,
            Err(e) => panic!("SMT minimization failed: {e}"),
        };
        match min_model.args.get(&0) {
            Some(ConcreteVal::UInt { value, .. }) => {
                assert!(*value > 10 && *value <= 256, "expected minimized value in 11..=256, got {value}");
            }
            other => panic!("unexpected minimized value: {other:?}"),
        }
    }

    #[test]
    fn test_heap_synth_pointer_rewrites_and_temporal_uaf_ordering() {
        let mut alloc = AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE);
        let a_addr = alloc.malloc_transition(1, &Term::bv_lit(32, 64), &Formula::True);
        let b_addr = alloc.malloc_transition(2, &Term::bv_lit(24, 64), &Formula::True);
        // Free obj 2 FIRST, then obj 1 -> temporal order must preserve exact free order.
        alloc.free_transition(2, &Formula::True, 1);
        alloc.free_transition(1, &Formula::True, 1);

        let mut mem = MemoryState::new(64, 8);
        let _ = mem.store(
            Term::BVAdd(Box::new(a_addr), Box::new(Term::bv_lit(4, 64))),
            Term::bv_lit(0x5A, 8),
        );
        let _ = mem.store(b_addr, Term::bv_lit(0xCC, 8));

        let mut model = ConcreteModel::default();
        model.objects.insert(
            1,
            SymbolicObject {
                id: 1,
                base_addr: DEFAULT_HEAP_BASE,
                size: 32,
                bytes: BTreeMap::new(),
                is_freed: true,
                free_order: Some(1),
            },
        );
        model.objects.insert(
            2,
            SymbolicObject {
                id: 2,
                base_addr: DEFAULT_HEAP_BASE + 32,
                size: 24,
                bytes: BTreeMap::new(),
                is_freed: true,
                free_order: Some(0),
            },
        );

        let plan = synthesize_heap(
            &model,
            Some(&alloc),
            Some(&mem),
            &ObligationKind::UseAfterFree,
            DEFAULT_MAX_BUFFER_SIZE,
        );
        let rendered = plan.render_setup_c(AllocBackend::Userspace, "    ");

        assert!(rendered.contains("calloc(1, 32ULL)"));
        assert!(rendered.contains("assert(obj_0 != NULL)"));
        assert!(rendered.contains("obj_0[4ULL] = 0x5aU;"));
        assert!(rendered.contains("obj_1[0ULL] = 0xccU;"));

        // Pointer rewrite checks: NULL -> NULL, inside chunk -> (T *)(obj_0 + off).
        assert_eq!(plan.rewrite_pointer_c(0, None, "int *"), "NULL");
        assert_eq!(
            plan.rewrite_pointer_c(DEFAULT_HEAP_BASE + 8, None, "int *"),
            "(int *)(obj_0 + 8ULL)"
        );
        assert_eq!(
            plan.rewrite_pointer_c(DEFAULT_HEAP_BASE + 32, None, "uint8_t *"),
            "(uint8_t *)(obj_1)"
        );

        // Verify exact temporal free order: obj_1 (free_order=0) freed BEFORE obj_0 (free_order=1).
        let pos_free_1 = rendered.find("free(obj_1);");
        let pos_free_0 = rendered.find("free(obj_0);");
        assert!(
            matches!((pos_free_1, pos_free_0), (Some(p1), Some(p0)) if p1 < p0),
            "expected free(obj_1) before free(obj_0), got:\n{rendered}"
        );
        // Freed objects must NOT be freed again in post-call cleanup.
        assert!(plan.cleanup_frees.is_empty());
    }

    #[test]
    fn test_live_oracle_confirms_bugs_and_rejects_safe_and_mismatched_stack() {
        let dir = unique_tmp("oracle_live");

        // 1. Live heap OOB + pointer rewrite confirmation.
        let oob_src = dir.join("oob_target.c");
        let _ = fs::write(
            &oob_src,
            "int read_oob(int *buf, int idx) {\n    return buf[idx];\n}\n",
        );
        let mut oob_model = NormalizedModel::default();
        oob_model.bindings.insert(
            "read_oob.buf".to_string(),
            NormalizedValue::BitVec {
                width: 64,
                value: u128::from(DEFAULT_HEAP_BASE),
            },
        );
        oob_model.bindings.insert(
            "read_oob.buf.size".to_string(),
            NormalizedValue::BitVec {
                width: 64,
                value: 16,
            },
        );
        oob_model.bindings.insert(
            "read_oob.idx".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 20,
            },
        );
        let oob_req = ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "read_oob".to_string(),
                obligation_label: "read_oob:entry:load:Oob".to_string(),
                obligation_kind: ObligationKind::Oob,
                source_path: oob_src,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(
                        0,
                        "buf",
                        "read_oob.buf",
                        ParamType::Ptr {
                            pointee: Box::new(ParamType::Int { bits: 32 }),
                            c_type: "int *".to_string(),
                        },
                    ),
                    ParamSpec::new(1, "idx", "read_oob.idx", ParamType::Int { bits: 32 }),
                ],
                returns_void: false,
            },
            oob_model,
        );
        let oob_out = dir.join("out_oob");
        let oob_verdict = match synthesize_and_validate(&oob_req, &oob_out) {
            Ok(v) => v,
            Err(e) => panic!("OOB synthesis failed: {e}"),
        };
        assert!(
            matches!(
                oob_verdict,
                ReproVerdict::ConfirmedBug {
                    sanitizer_kind: SanitizerKind::AddressSanitizer,
                    ..
                }
            ),
            "expected live ASan ConfirmedBug for heap OOB, got {oob_verdict:?}"
        );
        assert!(oob_out.join("crash.log").is_file());

        // 2. Live unsigned wrap confirmation (`-fsanitize=unsigned-integer-overflow`).
        let wrap_src = dir.join("wrap_target.c");
        let _ = fs::write(
            &wrap_src,
            "uint32_t add_wrap(uint32_t a, uint32_t b) {\n    return a + b;\n}\n",
        );
        let mut wrap_model = NormalizedModel::default();
        wrap_model.bindings.insert(
            "add_wrap.a".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 0xffff_ffff,
            },
        );
        wrap_model.bindings.insert(
            "add_wrap.b".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 1,
            },
        );
        let wrap_req = ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "add_wrap".to_string(),
                obligation_label: "add_wrap:entry:add:AddNuw".to_string(),
                obligation_kind: ObligationKind::UnsignedOverflow,
                source_path: wrap_src,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(0, "a", "add_wrap.a", ParamType::UInt { bits: 32 }),
                    ParamSpec::new(1, "b", "add_wrap.b", ParamType::UInt { bits: 32 }),
                ],
                returns_void: false,
            },
            wrap_model,
        );
        let wrap_verdict = match synthesize_and_validate(&wrap_req, &dir.join("out_wrap")) {
            Ok(v) => v,
            Err(e) => panic!("unsigned wrap synthesis failed: {e}"),
        };
        assert!(
            matches!(
                wrap_verdict,
                ReproVerdict::ConfirmedBug {
                    sanitizer_kind: SanitizerKind::UndefinedBehaviorSanitizer,
                    ..
                }
            ),
            "expected live UBSan ConfirmedBug for unsigned wrap, got {wrap_verdict:?}"
        );

        // 3. Negative test: safe function MUST return SpuriousOrUnmodeledEnv.
        let safe_src = dir.join("safe_target.c");
        let _ = fs::write(
            &safe_src,
            "int safe_add(int a, int b) {\n    if (a > 100 || b > 100 || a < -100 || b < -100) return 0;\n    return a + b;\n}\n",
        );
        let mut safe_model = NormalizedModel::default();
        safe_model.bindings.insert(
            "safe_add.a".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 5,
            },
        );
        safe_model.bindings.insert(
            "safe_add.b".to_string(),
            NormalizedValue::BitVec {
                width: 32,
                value: 7,
            },
        );
        let safe_req = ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "safe_add".to_string(),
                obligation_label: "safe_add:entry:add:AddNsw".to_string(),
                obligation_kind: ObligationKind::SignedOverflow,
                source_path: safe_src,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(0, "a", "safe_add.a", ParamType::Int { bits: 32 }),
                    ParamSpec::new(1, "b", "safe_add.b", ParamType::Int { bits: 32 }),
                ],
                returns_void: false,
            },
            safe_model,
        );
        let safe_verdict = match synthesize_and_validate(&safe_req, &dir.join("out_safe")) {
            Ok(v) => v,
            Err(e) => panic!("safe synthesis failed: {e}"),
        };
        assert!(
            matches!(safe_verdict, ReproVerdict::SpuriousOrUnmodeledEnv { .. }),
            "safe function must never be ConfirmedBug, got {safe_verdict:?}"
        );

        // 4. Negative test: stack-match invariant rejects crash in unrelated function.
        let fake_stderr = "==123==ERROR: AddressSanitizer: heap-buffer-overflow\n    #0 0x401234 in harness_setup repro_other.c:12\n";
        assert!(!crash_matches_target(
            fake_stderr,
            "target_func",
            Path::new("/tmp/real_target.c")
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_out_of_order_aliased_pointers_coalesce_into_single_heap_object() {
        let dir = unique_tmp("alias_coalesce");
        let alias_src = dir.join("alias_target.c");
        let _ = fs::write(
            &alias_src,
            "#include <stdint.h>\nvoid aliased_write(uint32_t *p, uint32_t *q) {\n    q[1] = 2U;\n    *p = 40U;\n    uint32_t idx = q[1];\n    q[idx] = 0xDEADBEEFU;\n}\n",
        );

        let mut model = NormalizedModel::default();
        // Deliberately list interior pointer `p = base + 4` before base pointer `q = base`.
        model.bindings.insert(
            "aliased_write.p".to_string(),
            NormalizedValue::BitVec {
                width: 64,
                value: u128::from(DEFAULT_HEAP_BASE + 4),
            },
        );
        model.bindings.insert(
            "aliased_write.q".to_string(),
            NormalizedValue::BitVec {
                width: 64,
                value: u128::from(DEFAULT_HEAP_BASE),
            },
        );
        model.bindings.insert(
            "aliased_write.q.size".to_string(),
            NormalizedValue::BitVec {
                width: 64,
                value: 16,
            },
        );

        let params = vec![
            ParamSpec::new(
                0,
                "p",
                "aliased_write.p",
                ParamType::Ptr {
                    pointee: Box::new(ParamType::UInt { bits: 32 }),
                    c_type: "uint32_t *".to_string(),
                },
            ),
            ParamSpec::new(
                1,
                "q",
                "aliased_write.q",
                ParamType::Ptr {
                    pointee: Box::new(ParamType::UInt { bits: 32 }),
                    c_type: "uint32_t *".to_string(),
                },
            ),
        ];

        let extracted = match extract_concrete_model(&model, "aliased_write", &params) {
            Ok(m) => m,
            Err(e) => panic!("aliased extraction failed: {e}"),
        };
        assert_eq!(
            extracted.objects.len(),
            1,
            "aliased pointers p and q must coalesce into one allocation, got {:?}",
            extracted.objects
        );
        let Some(obj) = extracted.objects.values().next() else {
            panic!("expected single coalesced symbolic object");
        };
        assert_eq!(obj.base_addr, DEFAULT_HEAP_BASE);
        assert_eq!(obj.size, 16);
        assert_eq!(
            extracted.args.get(&0),
            Some(&ConcreteVal::Ptr {
                raw_addr: DEFAULT_HEAP_BASE + 4,
                target: Some((obj.id, 4)),
            })
        );
        assert_eq!(
            extracted.args.get(&1),
            Some(&ConcreteVal::Ptr {
                raw_addr: DEFAULT_HEAP_BASE,
                target: Some((obj.id, 0)),
            })
        );

        let req = ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "aliased_write".to_string(),
                obligation_label: "aliased_write:store:Oob".to_string(),
                obligation_kind: ObligationKind::Oob,
                source_path: alias_src,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params,
                returns_void: true,
            },
            model,
        );
        let verdict = match synthesize_and_validate(&req, &dir.join("out_alias")) {
            Ok(v) => v,
            Err(e) => panic!("aliased repro synthesis failed: {e}"),
        };
        assert!(
            matches!(
                verdict,
                ReproVerdict::ConfirmedBug {
                    sanitizer_kind: SanitizerKind::AddressSanitizer,
                    ..
                }
            ),
            "expected live ASan ConfirmedBug for aliased pointer OOB write, got {verdict:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_emit_rust_and_kernel_kunit_reproducers() {
        let dir = unique_tmp("rs_kunit");

        let mut model = ConcreteModel::default();
        model.args.insert(
            0,
            ConcreteVal::Int {
                bits: 32,
                value: i32::MAX as i128,
            },
        );
        model
            .args
            .insert(1, ConcreteVal::Int { bits: 32, value: 1 });
        let heap = HeapPlan::default();

        // Rust emitter compiles cleanly with live `rustc --test`.
        let rs_target = RustTargetSpec {
            func_name: "checked_target".to_string(),
            obligation_label: "checked_target:0:add:AddNsw".to_string(),
            obligation_kind: ObligationKind::SignedOverflow,
            inline_source: Some(
                "fn checked_target(a: i32, b: i32) -> i32 { a.wrapping_add(b) }".to_string(),
            ),
            use_import: None,
            params: vec![
                ParamSpec::new(0, "a", "checked_target.a", ParamType::Int { bits: 32 }),
                ParamSpec::new(1, "b", "checked_target.b", ParamType::Int { bits: 32 }),
            ],
            mode: RustEmitMode::Test,
        };
        let rs_out = match emit_rust_reproducer(&rs_target, &model, &heap, &dir) {
            Ok(o) => o,
            Err(e) => panic!("emit_rust_reproducer failed: {e}"),
        };
        assert!(rs_out.rust_source.contains("#[test]"));
        let rs_bin = dir.join("rs_repro_test_bin");
        let rustc_status = Command::new("rustc")
            .args(["--test", "-o"])
            .arg(&rs_bin)
            .arg(&rs_out.repro_rs_path)
            .status();
        assert!(
            matches!(rustc_status, Ok(s) if s.success()),
            "emitted Rust reproducer must compile cleanly with rustc --test"
        );

        // KUnit emitter uses `kunit_kzalloc`, `KUNIT_ASSERT_NOT_NULL`, `kunit_kfree`, and `run_qemu_kasan.sh`.
        let mut alloc = AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE);
        let _ = alloc.malloc_transition(1, &Term::bv_lit(64, 64), &Formula::True);
        alloc.free_transition(1, &Formula::True, 1);

        let mut kmodel = ConcreteModel::default();
        kmodel.args.insert(
            0,
            ConcreteVal::Ptr {
                raw_addr: DEFAULT_HEAP_BASE,
                target: Some((1, 0)),
            },
        );
        let kheap = synthesize_heap(
            &kmodel,
            Some(&alloc),
            None,
            &ObligationKind::UseAfterFree,
            DEFAULT_MAX_BUFFER_SIZE,
        );
        let kspec = KernelTargetSpec {
            func_name: "pkvm_handle_uaf".to_string(),
            obligation_label: "pkvm_handle_uaf:1:load:UseAfterFree".to_string(),
            obligation_kind: ObligationKind::UseAfterFree,
            kernel_headers: vec!["linux/kvm_host.h".to_string()],
            extern_prototype: Some("extern int pkvm_handle_uaf(u8 *ctx);".to_string()),
            params: vec![ParamSpec::new(
                0,
                "ctx",
                "pkvm_handle_uaf.ctx",
                ParamType::Ptr {
                    pointee: Box::new(ParamType::UInt { bits: 8 }),
                    c_type: "uint8_t *".to_string(),
                },
            )],
            kernel_tree: None,
        };
        let kout = match emit_kunit_reproducer(&kspec, &kmodel, &kheap, &dir) {
            Ok(o) => o,
            Err(e) => panic!("emit_kunit_reproducer failed: {e}"),
        };
        assert!(kout.kunit_source.contains("kunit_kzalloc(test, 64ULL, GFP_KERNEL)"));
        assert!(kout.kunit_source.contains("KUNIT_ASSERT_NOT_NULL(test, obj_0)"));
        assert!(kout.kunit_source.contains("kunit_kfree(test, obj_0);"));
        assert!(kout.kunit_source.contains("kunit_test_suite("));
        assert!(kout.qemu_script.contains("CONFIG_KASAN=y"));
        assert!(kout.qemu_script_path.is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
