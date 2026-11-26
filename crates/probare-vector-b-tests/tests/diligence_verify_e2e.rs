//! End-to-end acceptance gates for the 100% deterministic, LLM-free whole-codebase
//! formal verification pipeline (`probare verify`).
//!
//! Gates verified live (zero mocks, live Z3 + live Spacer + live `clang -fsanitize=address,undefined`
//! + live `/usr/bin/time -v` RSS telemetry + untouched offline `target/release/probare-verify`):
//! 1. Low-RAM Streaming Gate (`probare verify /home/charles/Probare --max-ram-mb 1024` < 1024 MB RSS,
//!    0 panics, deterministic `--resume`).
//! 2. Math & Logic Gate (QF_BV modular cancellation, 2-safety constant-time branch leak,
//!    cross-caller Houdini >= 90% invariant mining outlier, and Spacer CHC state machine).
//! 3. Composition & Regression-Test Gate (`probare-compose` A* + live SMT 2-defect trace ->
//!    `probare-repro` live ASan/UBSan stack-matched `ConfirmedDefect`).
//! 4. Report Gate (`probare-report` SARIF 2.1.0 + Markdown + Text + Ed25519-signed `.pch` v3
//!    verified offline by `target/release/probare-verify`).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_compose::{
    search_composed_traces, ComposeConfig, DefectClass, DefectSummary, Scope,
};
use probare_logic::{
    mine_invariants_from_callsites, object_lifecycle_machine, verify_state_machine_chc,
    CallSiteEvidence, ChcVerificationResult, LogicConfig, PreconditionKind,
    DEFAULT_MIN_SUPPORT_PCT,
};
use probare_math::{
    check_modular_cancellation, verify_two_safety, MathConfig, MathDefectKind, ModularCancelSpec,
    TwoSafetyExpr, TwoSafetyFunction, TwoSafetyStmt,
};
use probare_report::{
    emit_audit_bundle, resolve_git_head_sha, AuditFinding, AuditPacket, ReportFormat,
};
use probare_repro::{
    synthesize_and_validate_composed, ComposedArgWiring, ComposedStepTarget, ComposedTargetSpec,
    DefectPromotion, ObligationKind, SanitizerKind,
};

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("/home/charles/Probare"), Path::to_path_buf)
}

fn locate_probare_bin(root: &Path) -> PathBuf {
    let rel = root.join("target/release/probare");
    if rel.is_file() {
        return rel;
    }
    let dbg = root.join("target/debug/probare");
    if dbg.is_file() {
        return dbg;
    }
    // Build release probare CLI on demand if neither binary is present yet.
    let status = Command::new("cargo")
        .args(["build", "--release", "-p", "probare-cli", "--bin", "probare"])
        .current_dir(root)
        .status();
    assert!(
        matches!(status, Ok(s) if s.success()),
        "failed building probare CLI binary"
    );
    rel
}

fn parse_time_v_max_rss_kb(stderr: &str) -> Option<u64> {
    for line in stderr.lines() {
        if let Some(pos) = line.find("Maximum resident set size (kbytes):") {
            let tail = line[pos + "Maximum resident set size (kbytes):".len()..].trim();
            return tail.parse::<u64>().ok();
        }
    }
    None
}

#[test]
fn gate1_low_ram_streaming_probare_verify_and_deterministic_resume() {
    let root = workspace_root();
    let probare_bin = locate_probare_bin(&root);
    let out_dir =
        std::env::temp_dir().join(format!("probare_diligence_gate1_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);

    // Run 1: Fresh whole-repo streaming scan under `--max-ram-mb 1024`, measured via `/usr/bin/time -v`.
    let out1 = match Command::new("/usr/bin/time")
        .arg("-v")
        .arg(&probare_bin)
        .arg("verify")
        .arg(&root)
        .arg("--profile")
        .arg("generic-make")
        .arg("--max-ram-mb")
        .arg("1024")
        .arg("--report-format")
        .arg("sarif")
        .arg("--output")
        .arg(&out_dir)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed running /usr/bin/time -v probare verify: {e}"),
    };

    let stdout1 = String::from_utf8_lossy(&out1.stdout);
    let stderr1 = String::from_utf8_lossy(&out1.stderr);
    assert!(
        out1.status.success(),
        "probare verify failed (status={:?})\nstdout:\n{stdout1}\nstderr:\n{stderr1}",
        out1.status.code()
    );
    assert!(
        !stderr1.contains("panicked at"),
        "probare verify must complete with 0 panics:\n{stderr1}"
    );

    let max_rss_kb = match parse_time_v_max_rss_kb(&stderr1) {
        Some(kb) => kb,
        None => panic!("could not parse Maximum resident set size from /usr/bin/time -v:\n{stderr1}"),
    };
    let max_rss_mb = max_rss_kb as f64 / 1024.0;
    println!("[Gate 1] Run 1 peak RSS: {max_rss_kb} KiB ({max_rss_mb:.2} MiB) < 1024 MiB");
    assert!(
        max_rss_kb < 1024 * 1024,
        "peak RSS {max_rss_kb} KiB exceeded 1024 MiB ceiling"
    );

    // Verify expected streaming artifacts exist on disk.
    assert!(out_dir.join("ledger.jsonl").is_file());
    assert!(out_dir.join("callgraph/graph.dat").is_file());
    assert!(out_dir.join("callgraph/graph.idx").is_file());
    assert!(out_dir.join("findings.sarif").is_file());
    assert!(out_dir.join("report.sarif").is_file());
    assert!(out_dir.join("audit_proof.pch").is_file());

    let sarif_run1 = fs::read_to_string(out_dir.join("report.sarif")).unwrap_or_default();
    let pch_run1 = fs::read(out_dir.join("audit_proof.pch")).unwrap_or_default();

    // Run 2: Deterministic `--resume` against unchanged repository must reuse 100% of SHA-256 ledger cache.
    let out2 = match Command::new("/usr/bin/time")
        .arg("-v")
        .arg(&probare_bin)
        .arg("verify")
        .arg(&root)
        .arg("--profile")
        .arg("generic-make")
        .arg("--max-ram-mb")
        .arg("1024")
        .arg("--report-format")
        .arg("sarif")
        .arg("--output")
        .arg(&out_dir)
        .arg("--resume")
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed running --resume pass: {e}"),
    };

    let stdout2 = String::from_utf8_lossy(&out2.stdout);
    let stderr2 = String::from_utf8_lossy(&out2.stderr);
    assert!(
        out2.status.success(),
        "probare verify --resume failed:\nstdout:\n{stdout2}\nstderr:\n{stderr2}"
    );
    assert!(
        stdout2.contains("Processed  : 0 files across 0 recycled worker(s)"),
        "expected deterministic --resume to skip all unchanged SHA-256 cached files:\n{stdout2}"
    );
    let resume_rss_kb = parse_time_v_max_rss_kb(&stderr2).unwrap_or(0);
    println!(
        "[Gate 1] Run 2 (--resume) peak RSS: {resume_rss_kb} KiB ({:.2} MiB)",
        resume_rss_kb as f64 / 1024.0
    );

    let sarif_run2 = fs::read_to_string(out_dir.join("report.sarif")).unwrap_or_default();
    let pch_run2 = fs::read(out_dir.join("audit_proof.pch")).unwrap_or_default();
    assert_eq!(sarif_run1, sarif_run2, "--resume SARIF output must be byte-identical");
    assert_eq!(pch_run1, pch_run2, "--resume .pch v3 certificate must be byte-identical");

    let _ = fs::remove_dir_all(&out_dir);
}

#[test]
fn gate2_math_and_logic_live_smt_and_spacer_engines() {
    let math_cfg = MathConfig::default();
    let logic_cfg = LogicConfig::default();

    // (a) Modular-cancellation bounds defect: a + (b - a) == b <=u cap (mod 2^32) with b <u a underflow!
    let cancel_res = check_modular_cancellation(
        &ModularCancelSpec {
            func_name: "ring_copy_bounds".to_string(),
            width: 32,
            capacity: 4096,
            extra_precond_smt: None,
        },
        &math_cfg,
    );
    let Ok(Some(cancel_finding)) = cancel_res else {
        panic!("Gate 2(a): expected live QF_BV modular cancellation defect, got {cancel_res:?}");
    };
    assert_eq!(cancel_finding.kind, MathDefectKind::ModularCancellation);
    let a = cancel_finding.counterexample.get("a").copied().unwrap_or(0) as u32;
    let b = cancel_finding.counterexample.get("b").copied().unwrap_or(0) as u32;
    assert!(b < a && a.wrapping_add(b.wrapping_sub(a)) == b && b <= 4096);

    // (b) Secret-dependent branch caught via automated 2-safety self-composition f(pub, sec_1) vs f(pub, sec_2).
    let mut pub_params = BTreeMap::new();
    pub_params.insert("nonce".to_string(), 32);
    let mut secret_params = BTreeMap::new();
    secret_params.insert("priv_key".to_string(), 32);

    let leaky_fn = TwoSafetyFunction {
        name: "ecdsa_nonce_check".to_string(),
        public_params: pub_params,
        secret_params,
        stmts: vec![
            TwoSafetyStmt::Assign {
                name: "masked".to_string(),
                bits: 32,
                expr: TwoSafetyExpr::Xor(
                    Box::new(TwoSafetyExpr::Var("priv_key".to_string())),
                    Box::new(TwoSafetyExpr::Var("nonce".to_string())),
                ),
            },
            TwoSafetyStmt::Branch {
                label: "secret_msb_branch".to_string(),
                cond: TwoSafetyExpr::ULt(
                    Box::new(TwoSafetyExpr::Var("masked".to_string())),
                    Box::new(TwoSafetyExpr::Const(0x8000_0000, 32)),
                ),
            },
        ],
    };
    let two_safety_findings = match verify_two_safety(&leaky_fn, &math_cfg) {
        Ok(v) => v,
        Err(e) => panic!("Gate 2(b): verify_two_safety failed: {e}"),
    };
    assert!(
        two_safety_findings
            .iter()
            .any(|f| f.kind == MathDefectKind::SecretDependentBranch),
        "Gate 2(b): expected SecretDependentBranch violation, got {two_safety_findings:?}"
    );

    // (c) Missing-check outlier caller caught via cross-caller Houdini invariant mining (>= 90% support) + live Z3.
    let mut sites = Vec::new();
    for idx in 0..9 {
        let mut checks = BTreeSet::new();
        checks.insert(PreconditionKind::LockHeld("mm_spinlock".to_string()));
        checks.insert(PreconditionKind::NonNull(0));
        checks.insert(PreconditionKind::BoundsChecked {
            arg_index: 1,
            upper_bound: 4096,
        });
        sites.push(CallSiteEvidence {
            caller: format!("caller_guarded_{idx}"),
            sink: "dma_commit_region".to_string(),
            satisfied_checks: checks,
            caller_path_constraints_smt: Vec::new(),
            smt_var_decls: BTreeMap::new(),
        });
    }
    // 10th caller omits `LockHeld("mm_spinlock")` -> 9/10 = 90% mined invariant violated!
    let mut outlier_checks = BTreeSet::new();
    outlier_checks.insert(PreconditionKind::NonNull(0));
    outlier_checks.insert(PreconditionKind::BoundsChecked {
        arg_index: 1,
        upper_bound: 4096,
    });
    sites.push(CallSiteEvidence {
        caller: "caller_missing_lock".to_string(),
        sink: "dma_commit_region".to_string(),
        satisfied_checks: outlier_checks,
        caller_path_constraints_smt: Vec::new(),
        smt_var_decls: BTreeMap::new(),
    });

    let (mined, missing_findings) =
        match mine_invariants_from_callsites(&sites, DEFAULT_MIN_SUPPORT_PCT, &logic_cfg) {
            Ok(res) => res,
            Err(e) => panic!("Gate 2(c): invariant miner failed: {e}"),
        };
    assert_eq!(mined.len(), 3);
    assert_eq!(missing_findings.len(), 1);
    assert_eq!(missing_findings[0].outlier_caller, "caller_missing_lock");
    assert_eq!(
        missing_findings[0].violated_invariant.precondition,
        PreconditionKind::LockHeld("mm_spinlock".to_string())
    );

    // Bonus verification: Spacer CHC state machine catches lifecycle UAF and proves clean lifecycle safe.
    let safe_chc = verify_state_machine_chc(&object_lifecycle_machine(false, false), &logic_cfg);
    assert!(matches!(safe_chc, Ok(ChcVerificationResult::Safe { .. })));
    let uaf_chc = verify_state_machine_chc(&object_lifecycle_machine(true, false), &logic_cfg);
    assert!(matches!(uaf_chc, Ok(ChcVerificationResult::Unsafe { .. })));
}

#[test]
fn gate3_and_gate4_compose_live_asan_repro_and_offline_verified_report_bundle() {
    let root = workspace_root();
    let dir = std::env::temp_dir().join(format!("probare_diligence_gate34_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);

    // Synthetic 2-function C target:
    //   D1 (`alloc_frame_buf`): 32-bit allocation size wrap (`count * 8U`) under-allocates heap buffer.
    //   D2 (`copy_frame_hdr`): writes at `hdr_offset = 24` into the under-allocated buffer -> live ASan heap-buffer-overflow!
    let c_target = dir.join("frame_pipeline.c");
    let c_source = r#"
#include <stdint.h>
#include <stdlib.h>

uint8_t *alloc_frame_buf(uint32_t frame_count) {
    uint32_t total_bytes = frame_count * 8U;
    if (total_bytes == 0U) {
        total_bytes = 8U;
    }
    return (uint8_t *)calloc(1, total_bytes);
}

void copy_frame_hdr(uint8_t *buf, uint32_t hdr_offset) {
    buf[hdr_offset] = 0xAAU;
}
"#;
    let _ = fs::write(&c_target, c_source);

    let mut d1_vars = BTreeMap::new();
    d1_vars.insert("frame_count".to_string(), "(_ BitVec 32)".to_string());
    d1_vars.insert("total_bytes".to_string(), "(_ BitVec 32)".to_string());
    let d1 = DefectSummary {
        id: "D1_alloc_wrap".to_string(),
        func_name: "alloc_frame_buf".to_string(),
        source_file: c_target.to_string_lossy().into_owned(),
        obligation_label: "alloc_frame_buf:mul:UnsignedOverflow".to_string(),
        obligation_kind: "UnsignedOverflow".to_string(),
        class: DefectClass::MemoryBounds,
        scope: Scope::SharedObject("frame_buf".to_string()),
        state_vars: d1_vars,
        precondition_smt: "(bvuge frame_count (_ bv536870913 32))".to_string(),
        postcondition_effect_smt:
            "(and (= total_bytes (bvmul frame_count (_ bv8 32))) (bvugt total_bytes (_ bv0 32)) (bvule total_bytes (_ bv16 32)))"
                .to_string(),
        is_entry_triggerable: true,
        is_critical_sink: false,
        witness_values: BTreeMap::new(),
    };

    let mut d2_vars = BTreeMap::new();
    d2_vars.insert("total_bytes".to_string(), "(_ BitVec 32)".to_string());
    d2_vars.insert("hdr_offset".to_string(), "(_ BitVec 32)".to_string());
    let d2 = DefectSummary {
        id: "D2_oob_store".to_string(),
        func_name: "copy_frame_hdr".to_string(),
        source_file: c_target.to_string_lossy().into_owned(),
        obligation_label: "copy_frame_hdr:store:Oob".to_string(),
        obligation_kind: "Oob".to_string(),
        class: DefectClass::MemoryBounds,
        scope: Scope::SharedObject("frame_buf".to_string()),
        state_vars: d2_vars,
        precondition_smt:
            "(and (bvule total_bytes (_ bv16 32)) (= hdr_offset (_ bv24 32)) (bvuge hdr_offset total_bytes))"
                .to_string(),
        postcondition_effect_smt: "(bvuge hdr_offset total_bytes)".to_string(),
        is_entry_triggerable: false,
        is_critical_sink: true,
        witness_values: BTreeMap::new(),
    };

    // Gate 3A: Compositional A* + live SMT proves SAT(Effect(D1) /\ Precondition(D2)).
    let traces = match search_composed_traces(&[d1, d2], &ComposeConfig::default()) {
        Ok(t) => t,
        Err(e) => panic!("Gate 3A: search_composed_traces failed: {e}"),
    };
    assert_eq!(traces.len(), 1);
    let trace = &traces[0];
    assert_eq!(trace.steps.len(), 2);
    assert_eq!(trace.edge_witnesses.len(), 1);

    // Gate 3B: `probare-repro` synthesizes standalone regression test and confirms live ASan failure.
    let mut comp_spec = ComposedTargetSpec::new("frame_pipeline_chain", vec![c_target.clone()]);
    comp_spec.step_targets = vec![
        ComposedStepTarget {
            func_name: "alloc_frame_buf".to_string(),
            obligation_kind: ObligationKind::Oob,
            return_c_type: Some("uint8_t *".to_string()),
            args: vec![ComposedArgWiring::FromJointModel {
                var_name: "frame_count".to_string(),
                c_type: "uint32_t".to_string(),
                unsigned: true,
                fallback: 0x2000_0001,
            }],
        },
        ComposedStepTarget {
            func_name: "copy_frame_hdr".to_string(),
            obligation_kind: ObligationKind::Oob,
            return_c_type: None,
            args: vec![
                ComposedArgWiring::FromStepReturn {
                    step_index: 0,
                    c_type: "uint8_t *".to_string(),
                },
                ComposedArgWiring::FromJointModel {
                    var_name: "hdr_offset".to_string(),
                    c_type: "uint32_t".to_string(),
                    unsigned: true,
                    fallback: 24,
                },
            ],
        },
    ];

    let repro_dir = dir.join("repro");
    let repro_artifacts = match synthesize_and_validate_composed(trace, &comp_spec, &repro_dir) {
        Ok(a) => a,
        Err(e) => panic!("Gate 3B: synthesize_and_validate_composed failed: {e}"),
    };

    let sanitizer_log = match &repro_artifacts.status {
        DefectPromotion::ConfirmedDefect {
            sanitizer_log,
            sanitizer_kind,
            ..
        } => {
            assert_eq!(*sanitizer_kind, SanitizerKind::AddressSanitizer);
            println!("[Gate 3] Live ASan output:\n{sanitizer_log}");
            sanitizer_log.clone()
        }
        other => panic!("Gate 3B: expected ConfirmedDefect (AddressSanitizer), got {other:?}"),
    };
    assert!(sanitizer_log.contains("ERROR: AddressSanitizer: heap-buffer-overflow"));
    assert!(sanitizer_log.contains("copy_frame_hdr"));

    // Gate 4: `probare-report` compiles SARIF 2.1.0, Markdown, and plain-text packets + Ed25519 `.pch` v3,
    // verified offline by the untouched `target/release/probare-verify` binary!
    let commit_sha = resolve_git_head_sha(&root);
    let mut packet = AuditPacket {
        target_root: dir.to_string_lossy().into_owned(),
        commit_sha: commit_sha.clone(),
        profile: "generic-make".to_string(),
        files_scanned: 1,
        files_skipped_missing_headers: 0,
        findings: vec![AuditFinding {
            id: "PRB-E2E-0001".to_string(),
            file_path: "frame_pipeline.c".to_string(),
            line: 13,
            commit_sha,
            function_name: "copy_frame_hdr".to_string(),
            obligation_label: "copy_frame_hdr:store:Oob".to_string(),
            obligation_kind: "Oob".to_string(),
            severity: "critical".to_string(),
            confirmed_defect: true,
            root_cause: "Composed 2-step defect: 32-bit allocation wrap in alloc_frame_buf causes heap-buffer-overflow in copy_frame_hdr".to_string(),
            composed_trace: Some(trace.clone()),
            regression_test_path: Some(
                repro_artifacts
                    .test_c_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("test_repro_frame_pipeline_chain.c")
                    .to_string(),
            ),
            regression_test_source: Some(repro_artifacts.c_source.clone()),
            sanitizer_log: Some(sanitizer_log.clone()),
            pch_v3_path: None,
            pch_v3_sha256: None,
        }],
        pch_v3_bytes: Vec::new(),
    };

    let report_dir = dir.join("audit_bundle");
    let bundle = match emit_audit_bundle(&mut packet, &report_dir, ReportFormat::Sarif) {
        Ok(b) => b,
        Err(e) => panic!("Gate 4: emit_audit_bundle failed: {e}"),
    };

    // Validate SARIF, Markdown, and Text report contents.
    let sarif_txt = fs::read_to_string(&bundle.sarif_path).unwrap_or_default();
    let md_txt = fs::read_to_string(&bundle.markdown_path).unwrap_or_default();
    let plain_txt = fs::read_to_string(&bundle.text_path).unwrap_or_default();

    assert!(sarif_txt.contains("\"version\": \"2.1.0\""));
    assert!(sarif_txt.contains("\"codeFlows\""));
    assert!(sarif_txt.contains("\"confirmedDefect\": true"));
    assert!(sarif_txt.contains(&bundle.pch_v3_sha256));

    assert!(md_txt.contains("PRB-E2E-0001"));
    assert!(md_txt.contains("Composed Reachability Trace"));
    assert!(md_txt.contains("ERROR: AddressSanitizer: heap-buffer-overflow"));

    assert!(plain_txt.contains("PRB-E2E-0001"));
    assert!(plain_txt.contains("ObligationKind  : Oob"));
    assert!(plain_txt.contains("Composed Trace  :"));

    // Verify `.pch` v3 proof offline using the untouched `target/release/probare-verify` TCB binary!
    let verifier_bin = root.join("target/release/probare-verify");
    assert!(
        verifier_bin.is_file(),
        "expected untouched TCB verifier at '{}'",
        verifier_bin.display()
    );
    let verify_out = match Command::new(&verifier_bin).arg(&bundle.pch_v3_path).output() {
        Ok(o) => o,
        Err(e) => panic!("Gate 4: failed invoking probare-verify: {e}"),
    };
    let verify_stdout = String::from_utf8_lossy(&verify_out.stdout);
    let verify_stderr = String::from_utf8_lossy(&verify_out.stderr);
    println!("[Gate 4] Offline probare-verify output:\n{verify_stdout}");
    assert!(
        verify_out.status.success(),
        "probare-verify failed (code {:?})\nstdout:\n{verify_stdout}\nstderr:\n{verify_stderr}",
        verify_out.status.code()
    );
    assert!(verify_stdout.contains("VERIFIED (.pch v3)"));
    assert!(verify_stdout.contains("Ed25519 VALID"));

    let _ = fs::remove_dir_all(&dir);
}
