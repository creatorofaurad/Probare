//! Standalone regression-test synthesis and live ASan/UBSan oracle validation for
//! multi-step [`probare_compose::ComposedTrace`] sequences (`test_repro_<fn>.c`,
//! `test_repro_<fn>.rs`, `kunit_test_<fn>.c`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use probare_compose::ComposedTrace;

use crate::emit_c::{
    render_c_reproducer, render_run_sh, sanitize_ident, source_defines_main, CTargetSpec,
    EmittedCRepro,
};
use crate::emit_rs::{render_rust_reproducer, EmittedRustRepro, RustTargetSpec};
use crate::heap_synth::{synthesize_heap, AllocBackend, HeapPlan};
use crate::kernel_kunit::{
    render_kunit_reproducer, render_qemu_kasan_script, EmittedKUnitRepro, KernelTargetSpec,
};
use crate::minimize::DEFAULT_MAX_BUFFER_SIZE;
use crate::model_extract::{
    AllocId, ConcreteModel, ConcreteVal, ObligationKind, ReproError, SymbolicObject,
};
use crate::oracle::{
    validate_c_reproducer_multi_target, ReproVerdict, SanitizerKind, DEFAULT_EXEC_TIMEOUT,
};

/// Promotion status enforcing the live ASan/UBSan stack-match oracle gate before declaring
/// a finding to be a [`DefectPromotion::ConfirmedDefect`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefectPromotion {
    /// Stack-matched live sanitizer failure empirically confirmed the defect.
    ConfirmedDefect {
        /// Path to the validated standalone regression unit test.
        test_path: PathBuf,
        /// Captured live ASan/UBSan crash log.
        sanitizer_log: String,
        /// Triggered sanitizer/signal classification.
        sanitizer_kind: SanitizerKind,
    },
    /// Counterexample did not trigger a stack-matched sanitizer failure.
    Unconfirmed {
        /// Explanation of why confirmation failed.
        reason: String,
        /// Raw compiler or execution stderr.
        stderr: String,
    },
}

impl DefectPromotion {
    /// Returns `true` iff this finding was promoted to [`DefectPromotion::ConfirmedDefect`].
    pub const fn is_confirmed(&self) -> bool {
        matches!(self, Self::ConfirmedDefect { .. })
    }
}

impl From<ReproVerdict> for DefectPromotion {
    fn from(v: ReproVerdict) -> Self {
        match v {
            ReproVerdict::ConfirmedBug {
                repro_path,
                crash_log,
                sanitizer_kind,
            } => Self::ConfirmedDefect {
                test_path: repro_path,
                sanitizer_log: crash_log,
                sanitizer_kind,
            },
            ReproVerdict::SpuriousOrUnmodeledEnv { reason, stderr } => {
                Self::Unconfirmed { reason, stderr }
            }
        }
    }
}

/// Argument wiring for a single step in a composed inter-procedural C regression harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposedArgWiring {
    /// Concrete scalar value directly from the SMT joint model or literal.
    Literal {
        /// Explicit C type spelling (e.g. `"uint32_t"`, `"int"`).
        c_type: String,
        /// C literal expression (e.g. `"20U"`, `"0x40000001U"`).
        c_expr: String,
    },
    /// Value read dynamically from `ComposedTrace::joint_model` by SMT state variable name.
    FromJointModel {
        /// SMT variable name in `ComposedTrace::joint_model`.
        var_name: String,
        /// Explicit C type spelling.
        c_type: String,
        /// Whether to format as unsigned (`U`/`ULL`).
        unsigned: bool,
        /// Fallback value if omitted from model.
        fallback: i128,
    },
    /// Pass the captured return value of an earlier step `step_index`.
    FromStepReturn {
        /// Index of the earlier step whose return variable `step_<idx>_ret` is forwarded.
        step_index: usize,
        /// C cast/parameter type spelling.
        c_type: String,
    },
    /// Pass a `calloc`-synthesized shared heap buffer (`obj_<i> + offset`).
    SharedHeapObj {
        /// Allocation ID present in `ComposedTargetSpec::shared_objects`.
        alloc_id: AllocId,
        /// Byte offset inside the synthesized buffer.
        offset: u64,
        /// C pointer type spelling (e.g. `"uint8_t *"`).
        c_type: String,
    },
}

/// Target C call descriptor corresponding to one step of a [`ComposedTrace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedStepTarget {
    /// C function name invoked at this step.
    pub func_name: String,
    /// Violated obligation kind at this step.
    pub obligation_kind: ObligationKind,
    /// Optional C return type (`Some("uint8_t *")` / `Some("uint32_t")`) to capture `step_<i>_ret`.
    pub return_c_type: Option<String>,
    /// Ordered argument wirings for this function call.
    pub args: Vec<ComposedArgWiring>,
}

/// Specification for synthesizing a standalone C regression test from a [`ComposedTrace`].
#[derive(Clone, Debug)]
pub struct ComposedTargetSpec {
    /// Test suite / target name used for `test_repro_<name>.c`.
    pub name: String,
    /// C source file paths included into the regression harness.
    pub source_paths: Vec<PathBuf>,
    /// Extra headers to `#include`.
    pub extra_headers: Vec<String>,
    /// Preprocessor `-I` directories.
    pub include_dirs: Vec<PathBuf>,
    /// Preprocessor `-D` macro defines.
    pub defines: Vec<String>,
    /// Shared symbolic heap objects materialized via `calloc` before executing the sequence.
    pub shared_objects: BTreeMap<AllocId, SymbolicObject>,
    /// Ordered call descriptors matching the steps of [`ComposedTrace`].
    pub step_targets: Vec<ComposedStepTarget>,
    /// Hard wall-clock timeout for executing the sanitizer-instrumented regression binary.
    pub exec_timeout: Duration,
}

impl ComposedTargetSpec {
    /// Creates a minimal [`ComposedTargetSpec`] with default 2-second execution timeout.
    pub fn new(name: impl Into<String>, source_paths: Vec<PathBuf>) -> Self {
        Self {
            name: name.into(),
            source_paths,
            extra_headers: Vec::new(),
            include_dirs: Vec::new(),
            defines: Vec::new(),
            shared_objects: BTreeMap::new(),
            step_targets: Vec::new(),
            exec_timeout: DEFAULT_EXEC_TIMEOUT,
        }
    }
}

/// Complete artifacts emitted and validated for a composed inter-procedural regression test.
#[derive(Clone, Debug)]
pub struct ComposedReproArtifacts {
    /// Final sanitizer confirmation promotion status (`ConfirmedDefect` iff live ASan/UBSan matched).
    pub status: DefectPromotion,
    /// Underlying [`ReproVerdict`].
    pub verdict: ReproVerdict,
    /// Path to emitted `test_repro_<name>.c`.
    pub test_c_path: PathBuf,
    /// Path to emitted executable `run_repro.sh`.
    pub run_sh_path: PathBuf,
    /// Path to `crash.log` when live ASan/UBSan fired.
    pub crash_log_path: Option<PathBuf>,
    /// Emitted standalone C regression test source code.
    pub c_source: String,
    /// Synthesized deterministic heap plan.
    pub heap: HeapPlan,
}

/// Emits a clean standalone C regression test named `test_repro_<fn>.c` (+ `run_repro.sh`).
pub fn emit_test_repro_c(
    target: &CTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedCRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;
    let safe_fn = sanitize_ident(&target.func_name);
    let filename = format!("test_repro_{safe_fn}.c");
    let repro_c_path = out_dir.join(&filename);
    let run_sh_path = out_dir.join("run_repro.sh");

    let c_source = render_c_reproducer(target, model, heap)?;
    let run_script = render_run_sh(target, &filename);
    fs::write(&repro_c_path, &c_source)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", repro_c_path.display())))?;
    fs::write(&run_sh_path, &run_script)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", run_sh_path.display())))?;
    set_exec_perm(&run_sh_path)?;

    Ok(EmittedCRepro {
        repro_c_path,
        run_sh_path,
        c_source,
        run_script,
    })
}

/// Emits a clean standalone Rust regression test named `test_repro_<fn>.rs`.
pub fn emit_test_repro_rs(
    target: &RustTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedRustRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;
    let safe_fn = sanitize_ident(&target.func_name);
    let repro_rs_path = out_dir.join(format!("test_repro_{safe_fn}.rs"));
    let rust_source = render_rust_reproducer(target, model, heap)?;
    fs::write(&repro_rs_path, &rust_source)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", repro_rs_path.display())))?;
    Ok(EmittedRustRepro {
        repro_rs_path,
        rust_source,
    })
}

/// Emits a clean standalone Linux KUnit regression test named `kunit_test_<fn>.c`.
pub fn emit_kunit_test_c(
    target: &KernelTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedKUnitRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;
    let safe_fn = sanitize_ident(&target.func_name);
    let kunit_filename = format!("kunit_test_{safe_fn}.c");
    let kunit_c_path = out_dir.join(&kunit_filename);
    let qemu_script_path = out_dir.join("run_qemu_kasan.sh");

    let kunit_source = render_kunit_reproducer(target, model, heap)?;
    let qemu_script = render_qemu_kasan_script(target, &kunit_filename);
    fs::write(&kunit_c_path, &kunit_source)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", kunit_c_path.display())))?;
    fs::write(&qemu_script_path, &qemu_script)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", qemu_script_path.display())))?;
    set_exec_perm(&qemu_script_path)?;

    Ok(EmittedKUnitRepro {
        kunit_c_path,
        qemu_script_path,
        kunit_source,
        qemu_script,
    })
}

/// Renders a standalone C regression harness executing a composed [`ComposedTrace`] step sequence.
pub fn render_composed_c_test(
    trace: &ComposedTrace,
    spec: &ComposedTargetSpec,
    heap: &HeapPlan,
) -> Result<String, ReproError> {
    if spec.step_targets.is_empty() {
        return Err(ReproError::InvalidTarget(
            "composed target spec contains no step targets".to_string(),
        ));
    }

    let mut c = String::with_capacity(2048);
    c.push_str("/*\n");
    c.push_str(" * Probare Auto-Synthesized Composed Inter-Procedural Regression Unit Test\n");
    c.push_str(&format!(" * Suite            : {}\n", spec.name));
    c.push_str(&format!(" * Target Invariant : {}\n", trace.target_invariant));
    c.push_str(&format!(" * Composed Steps   : {}\n", trace.steps.len()));
    for (i, st) in trace.steps.iter().enumerate() {
        c.push_str(&format!(
            " *   Step {}: {} ({} / {})\n",
            i + 1,
            st.func_name,
            st.obligation_kind,
            st.scope.describe()
        ));
    }
    c.push_str(" */\n\n");

    c.push_str("#include <assert.h>\n");
    c.push_str("#include <stdbool.h>\n");
    c.push_str("#include <stdint.h>\n");
    c.push_str("#include <stdio.h>\n");
    c.push_str("#include <stdlib.h>\n");
    c.push_str("#include <string.h>\n");
    for hdr in &spec.extra_headers {
        c.push_str(&format!("#include \"{hdr}\"\n"));
    }
    c.push('\n');

    for src_path in &spec.source_paths {
        let content = fs::read_to_string(src_path).map_err(|e| {
            ReproError::Io(format!("failed to read '{}': {e}", src_path.display()))
        })?;
        let abs = fs::canonicalize(src_path).unwrap_or_else(|_| src_path.clone());
        let abs_s = abs.to_string_lossy().replace('\\', "/");
        if source_defines_main(&content) {
            c.push_str("#define main probare_composed_target_main\n");
            c.push_str(&format!("#include \"{abs_s}\"\n"));
            c.push_str("#undef main\n\n");
        } else {
            c.push_str(&format!("#include \"{abs_s}\"\n\n"));
        }
    }

    c.push_str("int main(void) {\n");
    c.push_str(&heap.render_setup_c(AllocBackend::Userspace, "    "));

    for (step_idx, step_target) in spec.step_targets.iter().enumerate() {
        c.push_str(&format!(
            "    /* Step {}: invoke {} */\n",
            step_idx + 1,
            step_target.func_name
        ));
        let mut arg_names = Vec::with_capacity(step_target.args.len());

        for (arg_idx, wiring) in step_target.args.iter().enumerate() {
            let var_name = format!("s{step_idx}_arg{arg_idx}");
            match wiring {
                ComposedArgWiring::Literal { c_type, c_expr } => {
                    c.push_str(&format!("    {c_type} {var_name} = {c_expr};\n"));
                }
                ComposedArgWiring::FromJointModel {
                    var_name: model_var,
                    c_type,
                    unsigned,
                    fallback,
                } => {
                    let val = trace.joint_model.get(model_var).copied().unwrap_or(*fallback);
                    let lit = if *unsigned {
                        format!("{}ULL", val as u64)
                    } else {
                        format!("{}LL", val as i64)
                    };
                    c.push_str(&format!("    {c_type} {var_name} = ({c_type})({lit});\n"));
                }
                ComposedArgWiring::FromStepReturn {
                    step_index: prev_idx,
                    c_type,
                } => {
                    c.push_str(&format!(
                        "    {c_type} {var_name} = ({c_type})step_{prev_idx}_ret;\n"
                    ));
                }
                ComposedArgWiring::SharedHeapObj {
                    alloc_id,
                    offset,
                    c_type,
                } => {
                    let expr = heap.rewrite_pointer_c(
                        1,
                        Some((*alloc_id, *offset)),
                        c_type,
                    );
                    c.push_str(&format!("    {c_type} {var_name} = {expr};\n"));
                }
            }
            arg_names.push(var_name);
        }

        if let Some(ref ret_ty) = step_target.return_c_type {
            c.push_str(&format!(
                "    {ret_ty} step_{step_idx}_ret = {}({});\n",
                step_target.func_name,
                arg_names.join(", ")
            ));
        } else {
            c.push_str(&format!(
                "    {}({});\n",
                step_target.func_name,
                arg_names.join(", ")
            ));
        }
    }

    c.push_str(&heap.render_cleanup_c(AllocBackend::Userspace, "    "));
    c.push_str("    return 0;\n");
    c.push_str("}\n");

    Ok(c)
}

/// Synthesizes `test_repro_<name>.c` + `run_repro.sh` for a [`ComposedTrace`], compiles with
/// `clang -O0 -g -fsanitize=address,undefined -fno-sanitize-recover=all`, runs under a 2-second
/// timeout, and requires a stack-matched sanitizer failure before promoting to `ConfirmedDefect`.
pub fn synthesize_and_validate_composed(
    trace: &ComposedTrace,
    spec: &ComposedTargetSpec,
    out_dir: &Path,
) -> Result<ComposedReproArtifacts, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;

    let mut model = ConcreteModel::default();
    for (&id, obj) in &spec.shared_objects {
        model.objects.insert(id, obj.clone());
    }
    let has_temporal = spec
        .step_targets
        .iter()
        .any(|s| s.obligation_kind.is_temporal_memory());
    let heap_kind = if has_temporal {
        ObligationKind::UseAfterFree
    } else {
        ObligationKind::Oob
    };
    let heap = synthesize_heap(&model, None, None, &heap_kind, DEFAULT_MAX_BUFFER_SIZE);

    let safe_name = sanitize_ident(&spec.name);
    let test_filename = format!("test_repro_{safe_name}.c");
    let test_c_path = out_dir.join(&test_filename);
    let run_sh_path = out_dir.join("run_repro.sh");

    let c_source = render_composed_c_test(trace, spec, &heap)?;
    let enable_unsigned = spec
        .step_targets
        .iter()
        .any(|s| s.obligation_kind.is_unsigned_overflow());

    let mut flags = vec![
        "-O0".to_string(),
        "-g".to_string(),
        "-fno-omit-frame-pointer".to_string(),
        "-fsanitize=address,undefined".to_string(),
        "-fno-sanitize-recover=all".to_string(),
    ];
    if enable_unsigned {
        flags.push("-fsanitize=unsigned-integer-overflow".to_string());
    }
    for inc in &spec.include_dirs {
        flags.push(format!("-I\"{}\"", inc.to_string_lossy()));
    }
    for def in &spec.defines {
        flags.push(format!("-D\"{def}\""));
    }
    let run_script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
         clang {} \"$DIR/{test_filename}\" -lm -o \"$DIR/test_repro.bin\"\n\
         ASAN_OPTIONS=detect_leaks=0:halt_on_error=1 UBSAN_OPTIONS=print_stacktrace=1:halt_on_error=1 \"$DIR/test_repro.bin\"\n",
        flags.join(" ")
    );

    fs::write(&test_c_path, &c_source)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", test_c_path.display())))?;
    fs::write(&run_sh_path, &run_script)
        .map_err(|e| ReproError::Io(format!("write '{}': {e}", run_sh_path.display())))?;
    set_exec_perm(&run_sh_path)?;

    let primary_src = spec
        .source_paths
        .first()
        .cloned()
        .unwrap_or_else(|| test_c_path.clone());
    let targets: Vec<(String, PathBuf)> = spec
        .step_targets
        .iter()
        .map(|st| (st.func_name.clone(), primary_src.clone()))
        .collect();

    let verdict = validate_c_reproducer_multi_target(
        &test_c_path,
        &targets,
        enable_unsigned,
        &spec.include_dirs,
        &spec.defines,
        spec.exec_timeout,
    );

    let crash_log_path = if let ReproVerdict::ConfirmedBug { ref crash_log, .. } = verdict {
        let log_p = out_dir.join("crash.log");
        fs::write(&log_p, crash_log)
            .map_err(|e| ReproError::Io(format!("write '{}': {e}", log_p.display())))?;
        Some(log_p)
    } else {
        None
    };

    let status = DefectPromotion::from(verdict.clone());

    Ok(ComposedReproArtifacts {
        status,
        verdict,
        test_c_path,
        run_sh_path,
        crash_log_path,
        c_source,
        heap,
    })
}

fn set_exec_perm(path: &Path) -> Result<(), ReproError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| ReproError::Io(format!("stat '{}': {e}", path.display())))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms)
            .map_err(|e| ReproError::Io(format!("chmod '{}': {e}", path.display())))?;
    }
    let _ = path;
    Ok(())
}

/// Converts a single [`ConcreteVal`] scalar into a C literal expression for composed wiring.
pub fn concrete_val_to_c_expr(val: &ConcreteVal) -> String {
    match val {
        ConcreteVal::Int { value, .. } => format!("{value}LL"),
        ConcreteVal::UInt { value, .. } => format!("{value}ULL"),
        ConcreteVal::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        ConcreteVal::Ptr { raw_addr: 0, .. } => "NULL".to_string(),
        ConcreteVal::Ptr { raw_addr, .. } => format!("(void *)(uintptr_t)0x{raw_addr:x}ULL"),
        _ => "0".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probare_compose::{search_composed_traces, ComposeConfig, DefectClass, DefectSummary, Scope};

    #[test]
    fn test_composed_trace_synthesizes_and_triggers_live_asan_failure() {
        let dir = std::env::temp_dir().join(format!("probare_repro_comp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);

        // Two-step C bug: step 1 wraps allocation size `count * 4` in uint32_t to small `alloc_bytes`,
        // step 2 writes out-of-bounds into the under-allocated buffer -> live ASan heap-buffer-overflow!
        let src_path = dir.join("composed_target.c");
        let c_code = r#"
#include <stdint.h>
#include <stdlib.h>

uint8_t *alloc_wrapped_buf(uint32_t req_count) {
    uint32_t alloc_bytes = req_count * 4U;
    if (alloc_bytes == 0U) alloc_bytes = 4U;
    return (uint8_t *)calloc(1, alloc_bytes);
}

void fill_packet(uint8_t *buf, uint32_t write_idx) {
    buf[write_idx] = 0x5AU;
}
"#;
        let _ = fs::write(&src_path, c_code);

        let mut v1 = BTreeMap::new();
        v1.insert("req_count".to_string(), "(_ BitVec 32)".to_string());
        v1.insert("alloc_bytes".to_string(), "(_ BitVec 32)".to_string());
        let d1 = DefectSummary {
            id: "D1_wrap".to_string(),
            func_name: "alloc_wrapped_buf".to_string(),
            source_file: src_path.to_string_lossy().into_owned(),
            obligation_label: "alloc_wrapped_buf:mul:UnsignedOverflow".to_string(),
            obligation_kind: "UnsignedOverflow".to_string(),
            class: DefectClass::MemoryBounds,
            scope: Scope::SharedObject("pkt_buf".to_string()),
            state_vars: v1,
            precondition_smt: "(bvuge req_count (_ bv1073741825 32))".to_string(),
            postcondition_effect_smt:
                "(and (= alloc_bytes (bvmul req_count (_ bv4 32))) (bvugt alloc_bytes (_ bv0 32)) (bvule alloc_bytes (_ bv16 32)))"
                    .to_string(),
            is_entry_triggerable: true,
            is_critical_sink: false,
            witness_values: BTreeMap::new(),
        };

        let mut v2 = BTreeMap::new();
        v2.insert("alloc_bytes".to_string(), "(_ BitVec 32)".to_string());
        v2.insert("write_idx".to_string(), "(_ BitVec 32)".to_string());
        let d2 = DefectSummary {
            id: "D2_oob".to_string(),
            func_name: "fill_packet".to_string(),
            source_file: src_path.to_string_lossy().into_owned(),
            obligation_label: "fill_packet:store:Oob".to_string(),
            obligation_kind: "Oob".to_string(),
            class: DefectClass::MemoryBounds,
            scope: Scope::SharedObject("pkt_buf".to_string()),
            state_vars: v2,
            precondition_smt:
                "(and (bvule alloc_bytes (_ bv16 32)) (= write_idx (_ bv32 32)) (bvuge write_idx alloc_bytes))"
                    .to_string(),
            postcondition_effect_smt: "(bvuge write_idx alloc_bytes)".to_string(),
            is_entry_triggerable: false,
            is_critical_sink: true,
            witness_values: BTreeMap::new(),
        };

        let traces = match search_composed_traces(&[d1, d2], &ComposeConfig::default()) {
            Ok(t) => t,
            Err(e) => panic!("compose failed: {e}"),
        };
        assert_eq!(traces.len(), 1);

        let mut spec = ComposedTargetSpec::new("packet_chain", vec![src_path]);
        spec.step_targets = vec![
            ComposedStepTarget {
                func_name: "alloc_wrapped_buf".to_string(),
                obligation_kind: ObligationKind::Oob,
                return_c_type: Some("uint8_t *".to_string()),
                args: vec![ComposedArgWiring::FromJointModel {
                    var_name: "req_count".to_string(),
                    c_type: "uint32_t".to_string(),
                    unsigned: true,
                    fallback: 0x4000_0001,
                }],
            },
            ComposedStepTarget {
                func_name: "fill_packet".to_string(),
                obligation_kind: ObligationKind::Oob,
                return_c_type: None,
                args: vec![
                    ComposedArgWiring::FromStepReturn {
                        step_index: 0,
                        c_type: "uint8_t *".to_string(),
                    },
                    ComposedArgWiring::FromJointModel {
                        var_name: "write_idx".to_string(),
                        c_type: "uint32_t".to_string(),
                        unsigned: true,
                        fallback: 32,
                    },
                ],
            },
        ];

        let out_dir = dir.join("out");
        let artifacts = match synthesize_and_validate_composed(&traces[0], &spec, &out_dir) {
            Ok(a) => a,
            Err(e) => panic!("composed repro synthesis failed: {e}"),
        };

        assert!(
            matches!(
                artifacts.status,
                DefectPromotion::ConfirmedDefect {
                    sanitizer_kind: SanitizerKind::AddressSanitizer,
                    ..
                }
            ),
            "expected live ASan ConfirmedDefect, got {:?}",
            artifacts.status
        );
        assert!(artifacts.test_c_path.ends_with("test_repro_packet_chain.c"));
        assert!(artifacts.crash_log_path.is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
