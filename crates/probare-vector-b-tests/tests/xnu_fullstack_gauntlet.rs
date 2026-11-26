//! Full-stack compiler, verifier, fuzzer, solver, reproducer, and TCB gauntlet
//! against real upstream Apple XNU sources and paired Safe/Buggy regression twins.
//!
//! Hard invariants enforced:
//! - Zero mocks, zero LLMs: invokes real `clang`, `opt`, `z3`, `cvc5`, `bitwuzla`,
//!   `probare`, `probare-fuzz`, and the untouched offline `target/release/probare-verify`.
//! - `#![forbid(unsafe_code)]`, zero external dependencies.
//! - Peak RSS strictly `< 768 MiB` via `/usr/bin/time -v`, zero leftover `.ll`/`.bin`
//!   temporaries, and zero orphan solver processes after exit.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use probare_compose::{
    search_composed_traces, ComposeConfig, DefectClass, DefectSummary, Scope,
};
use probare_driver::{
    parse_answer, run_solver, ModelValue, SolverAnswer, SolverConfig,
};
use probare_ir::DEFAULT_HEAP_BASE;
use probare_llvm::{parse_module, verify_ll};
use probare_logic::{
    mine_invariants_from_callsites, object_lifecycle_machine, refcount_machine,
    verify_state_machine_chc, CallSiteEvidence, ChcSort, ChcTransition, ChcVar,
    ChcVerificationResult, LogicConfig, PreconditionKind, StateMachineSpec,
    DEFAULT_MIN_SUPPORT_PCT,
};
use probare_math::{
    check_alloc_size_truncation, check_modular_cancellation, check_signed_unsigned_promotion,
    verify_two_safety, AllocTruncationSpec, MathConfig, MathDefectKind, ModularCancelSpec,
    SignedPromoSpec, TwoSafetyExpr, TwoSafetyFunction, TwoSafetyStmt,
};
use probare_report::{
    check_upstream_dedup, deduplicate_findings, emit_audit_bundle, resolve_git_head_sha,
    AuditFinding, AuditPacket, DedupConfig, DedupStatus, ReportFormat,
};
use probare_repro::{
    crash_matches_target, synthesize_and_validate, synthesize_and_validate_composed, CTargetSpec,
    ComposedArgWiring, ComposedStepTarget, ComposedTargetSpec, DefectPromotion, ObligationKind,
    ParamSpec, ParamType, ReproRequest, ReproVerdict, SanitizerKind,
};
use probare_scan::{
    discover_files, ingest_c_or_ll, normalize_flags_for_llvm, DiscoverConfig, FileStatus,
    FlagProfile, IngestOutcome, Lang, Ledger, RssLimits,
};
use probare_solver::{NormalizedModel, NormalizedValue};
use probare_verdict::Outcome;

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("/home/charles/Probare"), Path::to_path_buf)
}

fn locate_or_build_bin(root: &Path, pkg: &str, bin_name: &str) -> PathBuf {
    let rel = root.join("target/release").join(bin_name);
    if rel.is_file() {
        return rel;
    }
    let status = Command::new("cargo")
        .args(["build", "--release", "-p", pkg, "--bin", bin_name])
        .current_dir(root)
        .status();
    assert!(
        matches!(status, Ok(s) if s.success()),
        "failed building {bin_name} from package {pkg}"
    );
    rel
}

fn ensure_latest_xnu_checkout() -> (PathBuf, String, String) {
    let xnu_dir = PathBuf::from("/tmp/xnu-latest");
    if !xnu_dir.join(".git").exists() {
        let ls_out = Command::new("git")
            .args([
                "ls-remote",
                "--tags",
                "--sort=-v:refname",
                "https://github.com/apple-oss-distributions/xnu",
            ])
            .output()
            .expect("git ls-remote failed for apple-oss-distributions/xnu");
        assert!(ls_out.status.success(), "git ls-remote exited non-zero");
        let stdout = String::from_utf8_lossy(&ls_out.stdout);
        let latest_tag = stdout
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1))
            .filter(|r| r.starts_with("refs/tags/xnu-") && !r.ends_with("^{}"))
            .map(|r| r.trim_start_matches("refs/tags/").to_string())
            .next()
            .expect("could not resolve latest xnu-* tag");
        let clone = Command::new("git")
            .args([
                "clone",
                "--depth",
                "1",
                "--branch",
                &latest_tag,
                "https://github.com/apple-oss-distributions/xnu",
            ])
            .arg(&xnu_dir)
            .status()
            .expect("git clone xnu failed");
        assert!(clone.success(), "shallow clone of {latest_tag} failed");
    }

    let head_sha = resolve_git_head_sha(&xnu_dir);
    assert_ne!(head_sha, "untracked", "XNU checkout must have valid git HEAD");

    let tag_out = Command::new("git")
        .arg("-C")
        .arg(&xnu_dir)
        .args(["describe", "--tags", "--always"])
        .output()
        .expect("git describe failed");
    let tag = String::from_utf8_lossy(&tag_out.stdout).trim().to_string();
    assert!(
        tag.starts_with("xnu-"),
        "expected xnu-* release tag, got '{tag}'"
    );
    (xnu_dir, tag, head_sha)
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

fn compile_c_to_mem2reg_ll(dir: &Path, stem: &str, c_code: &str) -> String {
    let c_path = dir.join(format!("{stem}.c"));
    let raw_ll = dir.join(format!("{stem}_raw.ll"));
    let ssa_ll = dir.join(format!("{stem}.ll"));
    fs::write(&c_path, c_code).expect("write C source failed");

    let cc = Command::new("clang")
        .args([
            "-S",
            "-emit-llvm",
            "-O0",
            "-gline-tables-only",
            "-Xclang",
            "-disable-O0-optnone",
            "-fno-discard-value-names",
            "-Wno-everything",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&raw_ll)
        .output()
        .expect("clang spawn failed");
    assert!(
        cc.status.success(),
        "clang failed on {stem}.c:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let opt = Command::new("opt")
        .args(["-passes=mem2reg", "-S"])
        .arg(&raw_ll)
        .arg("-o")
        .arg(&ssa_ll)
        .output()
        .expect("opt spawn failed");
    assert!(
        opt.status.success(),
        "opt -passes=mem2reg failed on {stem}:\n{}",
        String::from_utf8_lossy(&opt.stderr)
    );

    let ir = fs::read_to_string(&ssa_ll).expect("read ssa .ll failed");
    let _ = fs::remove_file(&raw_ll);
    let _ = fs::remove_file(&ssa_ll);
    ir
}

fn count_child_solver_processes() -> Vec<(u32, String)> {
    let my_pid = std::process::id();
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        let name = comm.trim();
        if !matches!(name, "z3" | "cvc5" | "bitwuzla") {
            continue;
        }
        let Ok(status) = fs::read_to_string(entry.path().join("status")) else {
            continue;
        };
        let is_zombie = status
            .lines()
            .any(|l| l.starts_with("State:") && l.contains('Z'));
        let ppid = status
            .lines()
            .find_map(|l| l.strip_prefix("PPid:"))
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        if ppid == my_pid || is_zombie {
            found.push((pid, format!("{name} (ppid={ppid}, zombie={is_zombie})")));
        }
    }
    found
}

fn list_files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                out.push(p);
            }
        }
    }
    out
}

fn copy_xnu_subsystem_slice(xnu_dir: &Path, dst_root: &Path) -> usize {
    let subdirs = [
        ("osfmk/ipc", 20usize),
        ("bsd/net", 16usize),
        ("bsd/skywalk", 16usize),
        ("libkern", 24usize),
    ];
    let mut copied = 0usize;
    for (rel, limit) in subdirs {
        let src_base = xnu_dir.join(rel);
        assert!(src_base.is_dir(), "expected XNU subsystem '{}'", src_base.display());
        let mut candidates = Vec::new();
        let mut stack = vec![src_base.clone()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = fs::read_dir(&d) else { continue };
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    stack.push(p);
                } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    if matches!(ext, "c" | "cpp" | "h") {
                        candidates.push(p);
                    }
                }
            }
        }
        candidates.sort();
        // Ensure .h, .cpp, and .c files are all represented in the slice.
        let mut selected = Vec::new();
        for (want_ext, ext_cap) in [("h", 4usize), ("cpp", 6usize), ("c", limit)] {
            let mut ext_taken = 0usize;
            for p in &candidates {
                if selected.len() >= limit || ext_taken >= ext_cap {
                    break;
                }
                if p.extension().and_then(|e| e.to_str()) == Some(want_ext)
                    && !selected.contains(p)
                {
                    selected.push(p.clone());
                    ext_taken += 1;
                }
            }
        }
        for p in selected {
            let rel_path = p.strip_prefix(xnu_dir).expect("strip xnu_dir");
            let dest = dst_root.join(rel_path);
            if let Some(par) = dest.parent() {
                let _ = fs::create_dir_all(par);
            }
            if fs::copy(&p, &dest).is_ok() {
                copied += 1;
            }
        }
    }
    copied
}

// ============================================================================
// SUITE 1: Latest XNU Streaming Ingestion, Darwin Flag Normalization,
//          Disk Call Graph, Low-RAM Sweep & Crash/Resume Determinism
// ============================================================================

#[test]
fn suite1_xnu_streaming_darwin_flags_callgraph_and_resume() {
    let root = workspace_root();
    let probare_bin = locate_or_build_bin(&root, "probare-cli", "probare");
    let (xnu_dir, xnu_tag, xnu_sha) = ensure_latest_xnu_checkout();
    println!("[Suite 1] XNU checkout: tag={xnu_tag} sha={xnu_sha}");

    let work_dir =
        std::env::temp_dir().join(format!("probare_xnu_gauntlet_s1_{}", std::process::id()));
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir).expect("create s1 work_dir");

    // 1A. Verify DarwinClang flag normalization (`-arch arm64e` -> `--target=aarch64-apple-darwin`,
    //     `-gline-tables-only`, `-O0 -Xclang -disable-O0-optnone`).
    let darwin_args: Vec<String> = [
        "clang",
        "-arch",
        "arm64e",
        "-O2",
        "-mmacosx-version-min=15.0",
        "-isysroot",
        "/Library/Developer/SDKs/MacOSX.sdk",
        "-iframework",
        "/System/Library/Frameworks",
        "-I/tmp/xnu-latest/osfmk",
        "-DKERNEL=1",
        "-Werror",
        "-c",
        "osfmk/ipc/ipc_entry.c",
        "-o",
        "ipc_entry.o",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();

    let norm = normalize_flags_for_llvm(&darwin_args, FlagProfile::DarwinClang);
    println!("[Suite 1] DarwinClang normalized flags: {norm:?}");
    assert!(
        norm.contains(&"--target=aarch64-apple-darwin".to_string()),
        "DarwinClang must translate `-arch arm64e` to `--target=aarch64-apple-darwin`, got: {norm:?}"
    );
    assert!(
        norm.contains(&"-gline-tables-only".to_string()),
        "DarwinClang must emit `-gline-tables-only`, got: {norm:?}"
    );
    assert!(
        norm.contains(&"-O0".to_string())
            && norm.contains(&"-Xclang".to_string())
            && norm.contains(&"-disable-O0-optnone".to_string()),
        "DarwinClang must emit `-O0 -Xclang -disable-O0-optnone`, got: {norm:?}"
    );
    assert!(
        !norm.iter().any(|f| f == "-arch" || f == "arm64e" || f.starts_with("-mmacosx-version-min")),
        "DarwinClang must strip raw Apple-only `-arch` and version-min flags, got: {norm:?}"
    );

    // 1B. Verify `ingest_c_or_ll` runs `mem2reg` promotion so local scalars are SSA registers!
    let ssa_probe_c = work_dir.join("darwin_ssa_probe.c");
    fs::write(
        &ssa_probe_c,
        "int darwin_add(int a, int b) {\n    int acc = a + b;\n    acc = acc + 1;\n    return acc;\n}\n",
    )
    .expect("write ssa probe");
    let probe_ll = work_dir.join("darwin_ssa_probe.ll");
    let ingest_res = ingest_c_or_ll(
        &ssa_probe_c,
        None,
        FlagProfile::DarwinClang,
        &probe_ll,
        &RssLimits::from_max_ram_mb(768),
    )
    .expect("ingest_c_or_ll failed");
    let IngestOutcome::LlvmIrReady { ll_path, direct } = ingest_res else {
        panic!("expected LlvmIrReady for standalone C file, got {ingest_res:?}");
    };
    assert!(!direct);
    let emitted_ll = fs::read_to_string(&ll_path).expect("read emitted ll");
    let _ = fs::remove_file(&ll_path);
    assert!(
        !emitted_ll.contains("= alloca i32"),
        "ingest_c_or_ll must run `mem2reg` so local scalar allocas are promoted to SSA:\n{emitted_ll}"
    );

    // 1C. Discover real XNU `.c`, `.cpp`, and `.h` files across all 4 target subsystems.
    let xnu_slice = work_dir.join("xnu_slice");
    let copied = copy_xnu_subsystem_slice(&xnu_dir, &xnu_slice);
    assert!(copied >= 40, "expected >= 40 XNU files staged, got {copied}");

    let disc_cfg = DiscoverConfig {
        include_headers: true,
        ..DiscoverConfig::default()
    };
    let all_descs = discover_files(&xnu_slice, &disc_cfg).expect("discover_files failed");
    let has_c = all_descs.iter().any(|d| d.path.extension().and_then(|e| e.to_str()) == Some("c"));
    let has_cpp = all_descs
        .iter()
        .any(|d| d.path.extension().and_then(|e| e.to_str()) == Some("cpp"));
    let has_h = all_descs.iter().any(|d| d.lang == Lang::Header);
    println!(
        "[Suite 1] Discovered {} files in XNU slice (has_c={has_c}, has_cpp={has_cpp}, has_h={has_h})",
        all_descs.len()
    );
    assert!(has_c, "expected .c files discovered in XNU slice");
    assert!(
        has_cpp,
        "expected .cpp files discovered in XNU libkern/ slice (probare-scan must support C++)"
    );
    assert!(has_h, "expected .h files discovered when include_headers=true");

    // 1D. Full streaming `probare verify --profile darwin-clang --max-ram-mb 768` sweep on XNU slice.
    let out_clean = work_dir.join("out_clean");
    let t_clean = Command::new("/usr/bin/time")
        .arg("-v")
        .arg(&probare_bin)
        .arg("verify")
        .arg(&xnu_slice)
        .arg("--profile")
        .arg("darwin-clang")
        .arg("--max-ram-mb")
        .arg("768")
        .arg("--report-format")
        .arg("sarif")
        .arg("--output")
        .arg(&out_clean)
        .output()
        .expect("run /usr/bin/time -v probare verify failed");
    let stdout_clean = String::from_utf8_lossy(&t_clean.stdout);
    let stderr_clean = String::from_utf8_lossy(&t_clean.stderr);
    assert!(
        t_clean.status.success(),
        "probare verify failed on XNU slice:\nstdout:\n{stdout_clean}\nstderr:\n{stderr_clean}"
    );
    assert!(
        !stderr_clean.contains("panicked at"),
        "0 panics invariant violated:\n{stderr_clean}"
    );
    let rss_kb = parse_time_v_max_rss_kb(&stderr_clean)
        .expect("failed parsing peak RSS from /usr/bin/time -v");
    println!(
        "[Suite 1] XNU clean sweep peak RSS: {rss_kb} KiB ({:.2} MiB) < 768 MiB",
        rss_kb as f64 / 1024.0
    );
    assert!(
        rss_kb < 768 * 1024,
        "peak RSS {rss_kb} KiB exceeded 768 MiB ceiling"
    );

    // Assert zero leftover temporary `.ll` files in `tmp_ll/`.
    let tmp_ll_leftovers = list_files_with_ext(&out_clean.join("tmp_ll"), "ll");
    assert!(
        tmp_ll_leftovers.is_empty(),
        "temporary .ll files were not cleaned up: {tmp_ll_leftovers:?}"
    );

    // Assert clean `skipped(missing_headers)` classification on Apple-only XNU headers.
    let clean_ledger = Ledger::open(&out_clean.join("ledger.jsonl")).expect("open clean ledger");
    let skipped_hdrs = clean_ledger
        .entries()
        .values()
        .filter(|e| e.status == FileStatus::SkippedMissingHeaders)
        .count();
    let total_clean_entries = clean_ledger.entries().len();
    println!(
        "[Suite 1] Clean ledger entries={total_clean_entries}, skipped(missing_headers)={skipped_hdrs}"
    );
    assert!(
        total_clean_entries > 0,
        "expected non-empty ledger from XNU sweep"
    );
    assert!(
        skipped_hdrs > 0,
        "expected Apple-only XNU headers to classify cleanly as skipped(missing_headers)"
    );

    // Assert disk-backed call graph built and ranks entry-reachable functions deterministically.
    let cg = probare_graph::DiskCallGraph::open(&out_clean.join("callgraph"))
        .expect("open disk call graph");
    assert!(
        cg.symbol_count() >= 50,
        "expected rich disk call graph (>=50 symbols) on XNU slice, got {}",
        cg.symbol_count()
    );
    assert!(
        !cg.trust_sinks().is_empty(),
        "expected Darwin/C trust-boundary sinks detected in XNU call graph"
    );
    let rank1 = cg
        .prioritize_entry_reachable()
        .expect("prioritize_entry_reachable #1");
    let rank2 = cg
        .prioritize_entry_reachable()
        .expect("prioritize_entry_reachable #2");
    assert_eq!(rank1, rank2, "call-graph prioritization must be deterministic");
    println!(
        "[Suite 1] DiskCallGraph symbols={}, entry_points={}, trust_sinks={}",
        cg.symbol_count(),
        cg.entry_points().len(),
        cg.trust_sinks().len()
    );

    // 1E. Crash/Resume determinism: copy half of ledger.jsonl + truncated crash line, then `--resume`.
    let out_resume = work_dir.join("out_resume");
    fs::create_dir_all(&out_resume).expect("create out_resume");
    let clean_lines: Vec<String> = fs::read_to_string(out_clean.join("ledger.jsonl"))
        .expect("read clean ledger")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    let half = (clean_lines.len() / 2).max(1);
    let mut crashed_ledger = clean_lines[..half].join("\n");
    crashed_ledger.push_str("\n{\"file_path\":\"/tmp/xnu_mid_crash_truncated\",\"sha256\":\"dead");
    fs::write(out_resume.join("ledger.jsonl"), crashed_ledger).expect("write crashed ledger");

    let t_resume = Command::new("/usr/bin/time")
        .arg("-v")
        .arg(&probare_bin)
        .arg("verify")
        .arg(&xnu_slice)
        .arg("--profile")
        .arg("darwin-clang")
        .arg("--max-ram-mb")
        .arg("768")
        .arg("--report-format")
        .arg("sarif")
        .arg("--output")
        .arg(&out_resume)
        .arg("--resume")
        .output()
        .expect("run --resume failed");
    let stdout_resume = String::from_utf8_lossy(&t_resume.stdout);
    let stderr_resume = String::from_utf8_lossy(&t_resume.stderr);
    assert!(
        t_resume.status.success(),
        "--resume failed:\nstdout:\n{stdout_resume}\nstderr:\n{stderr_resume}"
    );
    assert!(
        stdout_resume.contains(&format!("Cached     : {half} files (--resume)")),
        "expected --resume to skip {half} already-hashed XNU files:\n{stdout_resume}"
    );

    let resumed_ledger =
        Ledger::open(&out_resume.join("ledger.jsonl")).expect("open resumed ledger");
    assert_eq!(
        resumed_ledger.entries().len(),
        clean_ledger.entries().len(),
        "resumed ledger entry count must match clean run identically"
    );
    for (path, clean_e) in clean_ledger.entries() {
        let Some(res_e) = resumed_ledger.entries().get(path) else {
            panic!("missing file '{path}' in resumed ledger");
        };
        assert_eq!(
            res_e.status, clean_e.status,
            "status mismatch after --resume for '{path}'"
        );
        assert_eq!(
            res_e.sha256, clean_e.sha256,
            "sha256 mismatch after --resume for '{path}'"
        );
    }

    assert!(
        count_child_solver_processes().is_empty(),
        "orphan solver processes left after Suite 1"
    );
    let _ = fs::remove_dir_all(&work_dir);
}

// ============================================================================
// SUITE 2: Soundness, LLVM 22 Torture, Math & Logic Invariants
// ============================================================================

#[test]
fn suite2_soundness_llvm22_torture_math_and_logic() {
    let dir = std::env::temp_dir().join(format!("probare_xnu_gauntlet_s2_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create s2 dir");

    let math_cfg = MathConfig::default();
    let logic_cfg = LogicConfig::default();

    // --- 2.1 Bitvector & modular-wrap corner cases (Safe vs Buggy twins) ---

    // (a) INT32_MIN / -1
    let sdiv_safe_ll = compile_c_to_mem2reg_ll(
        &dir,
        "sdiv_safe",
        r#"#include <stdint.h>
int32_t safe_sdiv(int32_t a, int32_t b) {
    if (b == 0 || (a == (-2147483647 - 1) && b == -1)) return 0;
    return a / b;
}"#,
    );
    let sdiv_buggy_ll = compile_c_to_mem2reg_ll(
        &dir,
        "sdiv_buggy",
        r#"#include <stdint.h>
int32_t buggy_sdiv(int32_t a, int32_t b) {
    if (b == 0) return 0;
    return a / b;
}"#,
    );
    let rep_sdiv_safe = verify_ll(&sdiv_safe_ll);
    let rep_sdiv_buggy = verify_ll(&sdiv_buggy_ll);
    println!(
        "[Suite 2.1a] INT32_MIN/-1: safe={:?}, buggy={:?}",
        rep_sdiv_safe.outcome, rep_sdiv_buggy.outcome
    );
    assert!(
        rep_sdiv_safe.outcome.is_proved(),
        "safe INT32_MIN/-1 guard must prove Proved, got {:?}",
        rep_sdiv_safe.outcome
    );
    assert!(
        matches!(
            rep_sdiv_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "unguarded INT32_MIN/-1 must be Refuted, got {:?}",
        rep_sdiv_buggy.outcome
    );

    // (b) INT64_MIN negation
    let neg64_safe_ll = compile_c_to_mem2reg_ll(
        &dir,
        "neg64_safe",
        r#"#include <stdint.h>
int64_t safe_neg64(int64_t x) {
    if (x == (-9223372036854775807LL - 1LL)) return 0;
    return -x;
}"#,
    );
    let neg64_buggy_ll = compile_c_to_mem2reg_ll(
        &dir,
        "neg64_buggy",
        r#"#include <stdint.h>
int64_t buggy_neg64(int64_t x) {
    return -x;
}"#,
    );
    let rep_neg_safe = verify_ll(&neg64_safe_ll);
    let rep_neg_buggy = verify_ll(&neg64_buggy_ll);
    println!(
        "[Suite 2.1b] INT64_MIN neg: safe={:?}, buggy={:?}",
        rep_neg_safe.outcome, rep_neg_buggy.outcome
    );
    assert!(
        rep_neg_safe.outcome.is_proved(),
        "guarded INT64_MIN negation must prove Proved, got {:?}",
        rep_neg_safe.outcome
    );
    assert!(
        matches!(
            rep_neg_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "unguarded INT64_MIN negation must be Refuted, got {:?}",
        rep_neg_buggy.outcome
    );

    // (c) Shift-by-bitwidth (s == 32 for 32-bit shift)
    let shl_safe_ll = compile_c_to_mem2reg_ll(
        &dir,
        "shl_safe",
        r#"#include <stdint.h>
uint32_t safe_shl(uint32_t x, uint32_t s) {
    if (s >= 32U) return 0U;
    return x << s;
}"#,
    );
    let shl_buggy_ll = compile_c_to_mem2reg_ll(
        &dir,
        "shl_buggy",
        r#"#include <stdint.h>
uint32_t buggy_shl(uint32_t x, uint32_t s) {
    if (s > 32U) return 0U;
    return x << s;
}"#,
    );
    let rep_shl_safe = verify_ll(&shl_safe_ll);
    let rep_shl_buggy = verify_ll(&shl_buggy_ll);
    println!(
        "[Suite 2.1c] Shift-by-bitwidth: safe={:?}, buggy={:?}",
        rep_shl_safe.outcome, rep_shl_buggy.outcome
    );
    assert!(
        rep_shl_safe.outcome.is_proved(),
        "safe shift (<32) must prove Proved, got {:?}",
        rep_shl_safe.outcome
    );
    assert!(
        matches!(
            rep_shl_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "shift-by-32 off-by-one must be Refuted, got {:?}",
        rep_shl_buggy.outcome
    );

    // (d) Signed-to-unsigned promotion (Safe vs Buggy)
    let promo_safe = check_signed_unsigned_promotion(
        &SignedPromoSpec {
            func_name: "ipc_kmsg_len_safe".to_string(),
            src_bits: 32,
            dst_bits: 64,
            signed_upper_bound: 4096,
            extra_precond_smt: Some("(bvsge x (_ bv0 32))".to_string()),
        },
        &math_cfg,
    )
    .expect("promo_safe failed");
    assert!(promo_safe.is_none(), "guarded signed->unsigned must be safe");
    let promo_buggy = check_signed_unsigned_promotion(
        &SignedPromoSpec {
            func_name: "ipc_kmsg_len_buggy".to_string(),
            src_bits: 32,
            dst_bits: 64,
            signed_upper_bound: 4096,
            extra_precond_smt: None,
        },
        &math_cfg,
    )
    .expect("promo_buggy failed");
    assert!(matches!(
        promo_buggy,
        Some(ref f) if f.kind == MathDefectKind::SignedUnsignedPromotion
    ));

    // (e) Allocator size truncation (Safe vs Buggy)
    let alloc_safe = check_alloc_size_truncation(
        &AllocTruncationSpec {
            func_name: "kalloc_safe".to_string(),
            wide_bits: 64,
            narrow_bits: 32,
            elem_size: 16,
            header_bytes: 64,
            count_precond_smt: Some("(bvule count (_ bv65535 64))".to_string()),
        },
        &math_cfg,
    )
    .expect("alloc_safe failed");
    assert!(alloc_safe.is_none(), "bounded allocation must be safe");
    let alloc_buggy = check_alloc_size_truncation(
        &AllocTruncationSpec {
            func_name: "kalloc_buggy".to_string(),
            wide_bits: 64,
            narrow_bits: 32,
            elem_size: 16,
            header_bytes: 64,
            count_precond_smt: None,
        },
        &math_cfg,
    )
    .expect("alloc_buggy failed");
    assert!(matches!(
        alloc_buggy,
        Some(ref f) if f.kind == MathDefectKind::AllocSizeTruncation
    ));

    // (f) Modular-cancellation bounds error `a + (b - a) == b mod 2^W` (Safe vs Buggy)
    let cancel_safe = check_modular_cancellation(
        &ModularCancelSpec {
            func_name: "skywalk_ring_safe".to_string(),
            width: 32,
            capacity: 4096,
            extra_precond_smt: Some("(bvuge b a)".to_string()),
        },
        &math_cfg,
    )
    .expect("cancel_safe failed");
    assert!(cancel_safe.is_none(), "guarded modular cancel must be safe");
    let cancel_buggy = check_modular_cancellation(
        &ModularCancelSpec {
            func_name: "skywalk_ring_buggy".to_string(),
            width: 32,
            capacity: 4096,
            extra_precond_smt: None,
        },
        &math_cfg,
    )
    .expect("cancel_buggy failed");
    assert!(matches!(
        cancel_buggy,
        Some(ref f) if f.kind == MathDefectKind::ModularCancellation
    ));

    // --- 2.2 LLVM 22 & Darwin IR torture constructs (Safe vs Buggy twins) ---

    // (a) `__attribute__((packed))` struct access compiled live with clang
    let packed_safe_ll = compile_c_to_mem2reg_ll(
        &dir,
        "packed_safe",
        r#"#include <stdint.h>
struct __attribute__((packed)) XnuHdr {
    uint8_t tag;
    uint32_t len;
    uint16_t flags;
};
int32_t safe_packed(int32_t v) {
    struct XnuHdr h;
    h.tag = 1;
    h.len = 100;
    h.flags = 2;
    if (v < 0 || v > 1000) return 0;
    return (int32_t)h.len + v;
}"#,
    );
    let packed_buggy_ll = compile_c_to_mem2reg_ll(
        &dir,
        "packed_buggy",
        r#"#include <stdint.h>
struct __attribute__((packed)) XnuHdr {
    uint8_t tag;
    uint32_t len;
    uint16_t flags;
};
int32_t buggy_packed(int32_t v) {
    struct XnuHdr h;
    h.tag = 1;
    h.len = 2147483640;
    h.flags = 2;
    return (int32_t)h.len + v;
}"#,
    );
    let rep_packed_safe = verify_ll(&packed_safe_ll);
    let rep_packed_buggy = verify_ll(&packed_buggy_ll);
    println!(
        "[Suite 2.2a] __attribute__((packed)): safe={:?}, buggy={:?}",
        rep_packed_safe.outcome, rep_packed_buggy.outcome
    );
    assert!(
        rep_packed_safe.outcome.is_proved(),
        "packed struct safe twin must prove Proved, got {:?}",
        rep_packed_safe.outcome
    );
    assert!(
        matches!(
            rep_packed_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "packed struct buggy twin must be Refuted, got {:?}",
        rep_packed_buggy.outcome
    );

    // (b) Non-power-of-two bitfields (`i1`, `i3`, `i24`)
    let bitfield_safe_ll = r#"
define i24 @safe_bitfields(i1 %flag, i3 %mode, i24 %val) {
entry:
  %m_ext = zext i3 %mode to i24
  %f_ext = zext i1 %flag to i24
  %in_range = icmp ult i24 %val, 1000
  br i1 %in_range, label %ok, label %ret_zero
ok:
  %s1 = add nuw i24 %val, %m_ext
  %s2 = add nuw i24 %s1, %f_ext
  ret i24 %s2
ret_zero:
  ret i24 0
}
"#;
    let bitfield_buggy_ll = r#"
define i24 @buggy_bitfields(i1 %flag, i3 %mode, i24 %val) {
entry:
  %m_ext = zext i3 %mode to i24
  %f_ext = zext i1 %flag to i24
  %s1 = add nuw i24 %val, %m_ext
  %s2 = add nuw i24 %s1, %f_ext
  ret i24 %s2
}
"#;
    let rep_bf_safe = verify_ll(bitfield_safe_ll);
    let rep_bf_buggy = verify_ll(bitfield_buggy_ll);
    println!(
        "[Suite 2.2b] Non-pow2 bitfields (i1/i3/i24): safe={:?}, buggy={:?}",
        rep_bf_safe.outcome, rep_bf_buggy.outcome
    );
    assert!(
        rep_bf_safe.outcome.is_proved(),
        "i1/i3/i24 safe twin must prove Proved, got {:?}",
        rep_bf_safe.outcome
    );
    assert!(
        matches!(
            rep_bf_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "i1/i3/i24 buggy twin must be Refuted, got {:?}",
        rep_bf_buggy.outcome
    );

    // (c) Multi-index negative/symbolic `getelementptr`
    let gep_safe_ll = r#"
define i32 @safe_multi_gep(i64 %row, i64 %col) {
entry:
  %arr = alloca [4 x [4 x i32]], align 16
  %r_ok = icmp ult i64 %row, 4
  %c_ok = icmp ult i64 %col, 4
  %ok = and i1 %r_ok, %c_ok
  br i1 %ok, label %access, label %done
access:
  %p = getelementptr inbounds [4 x [4 x i32]], ptr %arr, i64 0, i64 %row, i64 %col
  store i32 7, ptr %p, align 4
  %v = load i32, ptr %p, align 4
  ret i32 %v
done:
  ret i32 0
}
"#;
    let gep_buggy_ll = r#"
define i32 @buggy_neg_gep(i64 %off) {
entry:
  %arr = alloca [4 x [4 x i32]], align 16
  %p = getelementptr inbounds [4 x [4 x i32]], ptr %arr, i64 0, i64 0, i64 -1
  store i32 9, ptr %p, align 4
  ret i32 1
}
"#;
    let rep_gep_safe = verify_ll(gep_safe_ll);
    let rep_gep_buggy = verify_ll(gep_buggy_ll);
    println!(
        "[Suite 2.2c] Multi-index/negative GEP: safe={:?}, buggy={:?}",
        rep_gep_safe.outcome, rep_gep_buggy.outcome
    );
    assert!(
        rep_gep_safe.outcome.is_proved(),
        "bounds-checked multi-index GEP must prove Proved, got {:?}",
        rep_gep_safe.outcome
    );
    assert!(
        matches!(
            rep_gep_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "negative-index GEP OOB store must be Refuted, got {:?}",
        rep_gep_buggy.outcome
    );

    // (d) LLVM 22 `ptrtoaddr` instruction (Safe vs Buggy)
    let ptrtoaddr_safe_ll = r#"
define i64 @safe_ptrtoaddr(i64 %off) {
entry:
  %buf = alloca [16 x i8], align 8
  %a = ptrtoaddr ptr %buf to i64
  %ok = icmp ult i64 %off, 16
  br i1 %ok, label %good, label %exit
good:
  %p = getelementptr inbounds [16 x i8], ptr %buf, i64 0, i64 %off
  store i8 42, ptr %p, align 1
  %b = ptrtoaddr ptr %p to i64
  %diff = sub i64 %b, %a
  ret i64 %diff
exit:
  ret i64 0
}
"#;
    let ptrtoaddr_buggy_ll = r#"
define i64 @buggy_ptrtoaddr(i64 %off) {
entry:
  %buf = alloca [16 x i8], align 8
  %a = ptrtoaddr ptr %buf to i64
  %sum = add nsw i64 %a, %off
  ret i64 %sum
}
"#;
    let rep_pta_safe = verify_ll(ptrtoaddr_safe_ll);
    let rep_pta_buggy = verify_ll(ptrtoaddr_buggy_ll);
    println!(
        "[Suite 2.2d] LLVM 22 ptrtoaddr: safe={:?}, buggy={:?}",
        rep_pta_safe.outcome, rep_pta_buggy.outcome
    );
    assert!(
        rep_pta_safe.outcome.is_proved(),
        "LLVM 22 `ptrtoaddr` safe twin must prove Proved, got {:?}",
        rep_pta_safe.outcome
    );
    assert!(
        matches!(
            rep_pta_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "LLVM 22 `ptrtoaddr` buggy twin must be Refuted, got {:?}",
        rep_pta_buggy.outcome
    );

    // (e) Inline asm memory barriers (`asm volatile("" ::: "memory")`) compiled live with clang!
    let asm_safe_ll = compile_c_to_mem2reg_ll(
        &dir,
        "asm_barrier_safe",
        r#"#include <stdint.h>
int32_t safe_asm_barrier(int32_t x) {
    if (x < 0 || x > 1000) return 0;
    __asm__ volatile("" ::: "memory");
    return x + 10;
}"#,
    );
    let asm_buggy_ll = compile_c_to_mem2reg_ll(
        &dir,
        "asm_barrier_buggy",
        r#"#include <stdint.h>
int32_t buggy_asm_barrier(int32_t x) {
    __asm__ volatile("" ::: "memory");
    return x + 10;
}"#,
    );
    let rep_asm_safe = verify_ll(&asm_safe_ll);
    let rep_asm_buggy = verify_ll(&asm_buggy_ll);
    println!(
        "[Suite 2.2e] Inline asm barrier: safe={:?}, buggy={:?}",
        rep_asm_safe.outcome, rep_asm_buggy.outcome
    );
    assert!(
        rep_asm_safe.outcome.is_proved(),
        "inline asm memory barrier safe twin must prove Proved, got {:?}\nIR:\n{asm_safe_ll}",
        rep_asm_safe.outcome
    );
    assert!(
        matches!(
            rep_asm_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "inline asm memory barrier buggy twin must be Refuted, got {:?}",
        rep_asm_buggy.outcome
    );

    // (f) `nsw` / `nuw` / `freeze` in strict parser mode
    let freeze_safe_ll = r#"
define i32 @safe_freeze(i32 %x) {
entry:
  %fx = freeze i32 %x
  %ok = icmp ult i32 %fx, 100
  br i1 %ok, label %do_add, label %exit
do_add:
  %s = add nuw nsw i32 %fx, 10
  ret i32 %s
exit:
  ret i32 0
}
"#;
    let freeze_buggy_ll = r#"
define i32 @buggy_freeze(i32 %x) {
entry:
  %fx = freeze i32 %x
  %s = add nuw nsw i32 %fx, 10
  ret i32 %s
}
"#;
    assert!(
        parse_module(freeze_safe_ll).is_ok(),
        "strict parse_module must accept `freeze`"
    );
    let rep_frz_safe = verify_ll(freeze_safe_ll);
    let rep_frz_buggy = verify_ll(freeze_buggy_ll);
    println!(
        "[Suite 2.2f] nsw/nuw/freeze: safe={:?}, buggy={:?}",
        rep_frz_safe.outcome, rep_frz_buggy.outcome
    );
    assert!(
        rep_frz_safe.outcome.is_proved(),
        "freeze + nsw/nuw safe twin must prove Proved, got {:?}",
        rep_frz_safe.outcome
    );
    assert!(
        matches!(
            rep_frz_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "freeze + nsw/nuw buggy twin must be Refuted, got {:?}",
        rep_frz_buggy.outcome
    );

    // (g) `@llvm.uadd.with.overflow.*` (Rust/Swift/Clang checked-add idiom)
    let uadd_ovf_safe_ll = r#"
declare { i32, i1 } @llvm.uadd.with.overflow.i32(i32, i32)

define i32 @safe_uadd_ovf(i32 %a, i32 %b) {
entry:
  %pair = call { i32, i1 } @llvm.uadd.with.overflow.i32(i32 %a, i32 %b)
  %sum = extractvalue { i32, i1 } %pair, 0
  %ovf = extractvalue { i32, i1 } %pair, 1
  br i1 %ovf, label %overflow, label %ok
ok:
  %chk = add nuw i32 %a, %b
  ret i32 %chk
overflow:
  ret i32 0
}
"#;
    let uadd_ovf_buggy_ll = r#"
declare { i32, i1 } @llvm.uadd.with.overflow.i32(i32, i32)

define i32 @buggy_uadd_ovf(i32 %a, i32 %b) {
entry:
  %pair = call { i32, i1 } @llvm.uadd.with.overflow.i32(i32 %a, i32 %b)
  %sum = extractvalue { i32, i1 } %pair, 0
  %ovf = extractvalue { i32, i1 } %pair, 1
  br i1 %ovf, label %trap, label %ok
trap:
  unreachable
ok:
  ret i32 %sum
}
"#;
    let rep_uovf_safe = verify_ll(uadd_ovf_safe_ll);
    let rep_uovf_buggy = verify_ll(uadd_ovf_buggy_ll);
    println!(
        "[Suite 2.2g] @llvm.uadd.with.overflow.i32: safe={:?}, buggy={:?}",
        rep_uovf_safe.outcome, rep_uovf_buggy.outcome
    );
    assert!(
        rep_uovf_safe.outcome.is_proved(),
        "@llvm.uadd.with.overflow checked safe twin must prove Proved, got {:?}",
        rep_uovf_safe.outcome
    );
    assert!(
        matches!(
            rep_uovf_buggy.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "@llvm.uadd.with.overflow reachable trap twin must be Refuted, got {:?}",
        rep_uovf_buggy.outcome
    );

    // --- 2.3 2-Safety non-interference (constant-time select vs branch & mem-index leaks) ---
    let mut pub_p = BTreeMap::new();
    pub_p.insert("pub_idx".to_string(), 32);
    pub_p.insert("pub_mask".to_string(), 32);
    let mut sec_p = BTreeMap::new();
    sec_p.insert("secret_key".to_string(), 32);

    // Constant-time bitwise select: observable branch & memory index depend ONLY on public inputs.
    let ct_select_fn = TwoSafetyFunction {
        name: "ct_bitwise_select".to_string(),
        public_params: pub_p.clone(),
        secret_params: sec_p.clone(),
        stmts: vec![
            TwoSafetyStmt::Assign {
                name: "selected".to_string(),
                bits: 32,
                expr: TwoSafetyExpr::Or(
                    Box::new(TwoSafetyExpr::And(
                        Box::new(TwoSafetyExpr::Var("secret_key".to_string())),
                        Box::new(TwoSafetyExpr::Var("pub_mask".to_string())),
                    )),
                    Box::new(TwoSafetyExpr::And(
                        Box::new(TwoSafetyExpr::Var("pub_idx".to_string())),
                        Box::new(TwoSafetyExpr::Xor(
                            Box::new(TwoSafetyExpr::Var("pub_mask".to_string())),
                            Box::new(TwoSafetyExpr::Const(0xffff_ffff, 32)),
                        )),
                    )),
                ),
            },
            TwoSafetyStmt::Branch {
                label: "pub_only_branch".to_string(),
                cond: TwoSafetyExpr::Eq(
                    Box::new(TwoSafetyExpr::Var("pub_mask".to_string())),
                    Box::new(TwoSafetyExpr::Const(0, 32)),
                ),
            },
            TwoSafetyStmt::MemoryIndex {
                label: "pub_only_lookup".to_string(),
                index_expr: TwoSafetyExpr::And(
                    Box::new(TwoSafetyExpr::Var("pub_idx".to_string())),
                    Box::new(TwoSafetyExpr::Const(0xff, 32)),
                ),
                bits: 32,
            },
        ],
    };
    let ct_findings = verify_two_safety(&ct_select_fn, &math_cfg).expect("ct_select 2-safety");
    assert!(
        ct_findings.is_empty(),
        "constant-time select must prove UNSAT (0 findings), got {ct_findings:?}"
    );

    // Secret-dependent branch AND secret-dependent memory index must BOTH be refuted!
    let leaky_fn = TwoSafetyFunction {
        name: "xnu_crypto_leaky".to_string(),
        public_params: pub_p,
        secret_params: sec_p,
        stmts: vec![
            TwoSafetyStmt::Branch {
                label: "secret_lsb_branch".to_string(),
                cond: TwoSafetyExpr::Eq(
                    Box::new(TwoSafetyExpr::And(
                        Box::new(TwoSafetyExpr::Var("secret_key".to_string())),
                        Box::new(TwoSafetyExpr::Const(1, 32)),
                    )),
                    Box::new(TwoSafetyExpr::Const(1, 32)),
                ),
            },
            TwoSafetyStmt::MemoryIndex {
                label: "secret_sbox_lookup".to_string(),
                index_expr: TwoSafetyExpr::And(
                    Box::new(TwoSafetyExpr::Xor(
                        Box::new(TwoSafetyExpr::Var("secret_key".to_string())),
                        Box::new(TwoSafetyExpr::Var("pub_idx".to_string())),
                    )),
                    Box::new(TwoSafetyExpr::Const(0xff, 32)),
                ),
                bits: 32,
            },
        ],
    };
    let leak_findings = verify_two_safety(&leaky_fn, &math_cfg).expect("leaky 2-safety");
    assert!(
        leak_findings
            .iter()
            .any(|f| f.kind == MathDefectKind::SecretDependentBranch),
        "expected SecretDependentBranch violation"
    );
    assert!(
        leak_findings
            .iter()
            .any(|f| f.kind == MathDefectKind::SecretDependentMemoryIndex),
        "expected SecretDependentMemoryIndex violation"
    );

    // --- 2.4 Cross-caller Houdini invariant mining (9 valid + 1 outlier) ---
    let mut sites = Vec::new();
    for idx in 0..9 {
        let mut checks = BTreeSet::new();
        checks.insert(PreconditionKind::LockHeld("ipc_port_lock".to_string()));
        checks.insert(PreconditionKind::NonNull(0));
        checks.insert(PreconditionKind::BoundsChecked {
            arg_index: 1,
            upper_bound: 65536,
        });
        sites.push(CallSiteEvidence {
            caller: format!("xnu_ipc_caller_{idx}"),
            sink: "ipc_kmsg_copyin_body".to_string(),
            satisfied_checks: checks,
            caller_path_constraints_smt: Vec::new(),
            smt_var_decls: BTreeMap::new(),
        });
    }
    let mut outlier_checks = BTreeSet::new();
    outlier_checks.insert(PreconditionKind::NonNull(0));
    outlier_checks.insert(PreconditionKind::BoundsChecked {
        arg_index: 1,
        upper_bound: 65536,
    });
    sites.push(CallSiteEvidence {
        caller: "xnu_ipc_unlocked_outlier".to_string(),
        sink: "ipc_kmsg_copyin_body".to_string(),
        satisfied_checks: outlier_checks,
        caller_path_constraints_smt: Vec::new(),
        smt_var_decls: BTreeMap::new(),
    });
    let (mined, missing) =
        mine_invariants_from_callsites(&sites, DEFAULT_MIN_SUPPORT_PCT, &logic_cfg)
            .expect("invariant mining failed");
    assert_eq!(mined.len(), 3);
    assert_eq!(
        missing.len(),
        1,
        "must flag ONLY the 1 outlier with 0 FPs on the 9 valid callers"
    );
    assert_eq!(missing[0].outlier_caller, "xnu_ipc_unlocked_outlier");
    assert_eq!(
        missing[0].violated_invariant.precondition,
        PreconditionKind::LockHeld("ipc_port_lock".to_string())
    );

    // --- 2.5 CHC lifecycle verification (Safe INIT->ACTIVE->FREED vs FREED->ACTIVE & double-free) ---
    assert!(matches!(
        verify_state_machine_chc(&object_lifecycle_machine(false, false), &logic_cfg),
        Ok(ChcVerificationResult::Safe { .. })
    ));
    assert!(matches!(
        verify_state_machine_chc(&refcount_machine(false), &logic_cfg),
        Ok(ChcVerificationResult::Safe { .. })
    ));
    assert!(matches!(
        verify_state_machine_chc(&object_lifecycle_machine(false, true), &logic_cfg),
        Ok(ChcVerificationResult::Unsafe { .. })
    ));
    // Explicit FREED -> ACTIVE reactivation bug
    let mut t_act = BTreeMap::new();
    t_act.insert("state".to_string(), "1".to_string());
    let mut t_free = BTreeMap::new();
    t_free.insert("state".to_string(), "2".to_string());
    let mut t_revive = BTreeMap::new();
    t_revive.insert("state".to_string(), "1".to_string());
    t_revive.insert("revived_after_free".to_string(), "1".to_string());
    let freed_to_active_spec = StateMachineSpec {
        name: "xnu_port_freed_to_active".to_string(),
        vars: vec![
            ChcVar {
                name: "state".to_string(),
                sort: ChcSort::Int,
            },
            ChcVar {
                name: "revived_after_free".to_string(),
                sort: ChcSort::Int,
            },
        ],
        init_smt: "(and (= state 0) (= revived_after_free 0))".to_string(),
        transitions: vec![
            ChcTransition {
                name: "init_to_active".to_string(),
                guard_smt: "(= state 0)".to_string(),
                updates: t_act,
            },
            ChcTransition {
                name: "active_to_freed".to_string(),
                guard_smt: "(= state 1)".to_string(),
                updates: t_free,
            },
            ChcTransition {
                name: "illegal_freed_to_active".to_string(),
                guard_smt: "(= state 2)".to_string(),
                updates: t_revive,
            },
        ],
        bad_smt: "(= revived_after_free 1)".to_string(),
    };
    assert!(matches!(
        verify_state_machine_chc(&freed_to_active_spec, &logic_cfg),
        Ok(ChcVerificationResult::Unsafe { .. })
    ));

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// SUITE 3: Full-Stack Fuzzing, Solver Consensus & Zero-Zombie Torture
// ============================================================================

#[test]
fn suite3_fuzzing_solver_consensus_and_zero_zombie() {
    let root = workspace_root();
    let fuzz_bin = locate_or_build_bin(&root, "probare-fuzz", "probare-fuzz");
    let dir = std::env::temp_dir().join(format!("probare_xnu_gauntlet_s3_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create s3 dir");

    // --- 3.1 Live `probare-fuzz` integration on XNU-style IPC message parser target ---
    // Two distinct reachable bugs (OOB write + signed overflow) + safe guard branches so
    // `probare-fuzz audit` exercises mapping, seed synthesis, corpus mutation, crash discovery,
    // delta minimization, exploit.c + .pch v2 emission, and deterministic handoff to probare-repro!
    let target_c = dir.join("xnu_ipc_fuzz_target.c");
    let target_src = r#"#include <stdint.h>
#include <stddef.h>

static uint8_t ipc_ring_buf[16];

int xnu_ipc_parse_msg(uint32_t magic, uint32_t idx, int32_t delta) {
    if (magic == 0x49504331U) {
        if (idx < 8U) {
            ipc_ring_buf[idx] = 0x5AU;
            return (int)ipc_ring_buf[idx];
        }
        /* Bug 1: Missing upper bound allows OOB write into ipc_ring_buf */
        ipc_ring_buf[idx] = 0xEEU;
        return 1;
    }
    if (magic == 0x49504332U) {
        /* Bug 2: Unchecked signed addition overflow */
        if (delta > 0) {
            return delta + 2147483640;
        }
    }
    return 0;
}
"#;
    fs::write(&target_c, target_src).expect("write fuzz target");

    let fuzz_out = dir.join("fuzz_out");
    let fuzz_run = Command::new(&fuzz_bin)
        .args(["--k", "4", "--time", "60", "audit", "--target"])
        .arg(&target_c)
        .args(["--func", "xnu_ipc_parse_msg", "--out"])
        .arg(&fuzz_out)
        .output()
        .expect("spawn probare-fuzz audit failed");
    let fuzz_stdout = String::from_utf8_lossy(&fuzz_run.stdout);
    let fuzz_stderr = String::from_utf8_lossy(&fuzz_run.stderr);
    println!(
        "[Suite 3.1] probare-fuzz audit exit={:?}\nstdout:\n{fuzz_stdout}\nstderr:\n{fuzz_stderr}",
        fuzz_run.status.code()
    );
    assert_eq!(
        fuzz_run.status.code(),
        Some(10),
        "expected probare-fuzz audit to return EXIT_REFUTED (10), got {:?}",
        fuzz_run.status.code()
    );
    assert!(
        fuzz_out.join("probare_map.json").is_file(),
        "probare-fuzz must emit probare_map.json"
    );
    assert!(
        fuzz_out.join("triage/probare_fuzz.sarif").is_file(),
        "probare-fuzz must emit triage/probare_fuzz.sarif"
    );
    assert!(
        fuzz_out.join("summary.md").is_file(),
        "probare-fuzz must emit summary.md"
    );

    // Verify at least one crash was discovered, minimized, and sealed with a valid `.pch` v2!
    let triage_dir = fuzz_out.join("triage");
    let pch_files = list_files_with_ext(&triage_dir, "pch");
    assert!(
        !pch_files.is_empty(),
        "probare-fuzz triage must emit at least one .pch v2 certificate"
    );
    let verify_pch_out = Command::new(&fuzz_bin)
        .args(["verify-pch"])
        .arg(&pch_files[0])
        .output()
        .expect("probare-fuzz verify-pch failed");
    assert_eq!(
        verify_pch_out.status.code(),
        Some(10),
        "verify-pch on REFUTED .pch v2 must return 10, stdout={}",
        String::from_utf8_lossy(&verify_pch_out.stdout)
    );

    // Handoff fuzz-discovered crash input into `probare-llvm` & `probare-repro` live ASan oracle!
    let crashes_dir = fuzz_out.join("afl_out/crashes");
    let crash_inputs: Vec<PathBuf> = fs::read_dir(&crashes_dir)
        .expect("read crashes dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("bin"))
        .collect();
    assert!(
        !crash_inputs.is_empty(),
        "expected fuzz-discovered crash inputs in '{}'",
        crashes_dir.display()
    );
    let crash_bytes = fs::read(&crash_inputs[0]).expect("read fuzz crash bytes");
    assert!(crash_bytes.len() >= 12 || !crash_bytes.is_empty());

    // Confirm `probare-llvm` independently refutes the exact same XNU-style C target, then
    // hand the discovered witness into `probare-repro` for live ASan/UBSan confirmation.
    let target_ll = compile_c_to_mem2reg_ll(&dir, "xnu_ipc_handoff", target_src);
    let llvm_rep = verify_ll(&target_ll);
    assert!(
        matches!(
            llvm_rep.outcome,
            Outcome::RefutedConfirmed { .. } | Outcome::Refuted
        ),
        "probare-llvm handoff must refute xnu_ipc_parse_msg, got {:?}",
        llvm_rep.outcome
    );

    // Extract concrete (magic, idx, delta) from fuzz crash bytes (or fallback to OOB witness if
    // the first crash was Bug 2) and run `probare-repro` live sanitizer confirmation.
    let read_u32 = |off: usize| -> u32 {
        let mut b = [0u8; 4];
        for (i, slot) in b.iter_mut().enumerate() {
            *slot = *crash_bytes.get(off + i).unwrap_or(&0);
        }
        u32::from_le_bytes(b)
    };
    let f_magic = read_u32(0);
    let f_idx = read_u32(4);
    let f_delta = read_u32(8);
    let mut handoff_model = NormalizedModel::default();
    handoff_model.bindings.insert(
        "xnu_ipc_parse_msg.magic".to_string(),
        NormalizedValue::BitVec {
            width: 32,
            value: u128::from(f_magic),
        },
    );
    handoff_model.bindings.insert(
        "xnu_ipc_parse_msg.idx".to_string(),
        NormalizedValue::BitVec {
            width: 32,
            value: u128::from(f_idx),
        },
    );
    handoff_model.bindings.insert(
        "xnu_ipc_parse_msg.delta".to_string(),
        NormalizedValue::BitVec {
            width: 32,
            value: u128::from(f_delta),
        },
    );
    let handoff_kind = if f_magic == 0x4950_4332 {
        ObligationKind::SignedOverflow
    } else {
        ObligationKind::Oob
    };
    let handoff_req = ReproRequest::from_normalized_model(
        CTargetSpec {
            func_name: "xnu_ipc_parse_msg".to_string(),
            obligation_label: "xnu_ipc_parse_msg:fuzz_handoff".to_string(),
            obligation_kind: handoff_kind,
            source_path: target_c.clone(),
            source_contents: None,
            extra_headers: Vec::new(),
            include_dirs: Vec::new(),
            defines: Vec::new(),
            params: vec![
                ParamSpec::new(0, "magic", "xnu_ipc_parse_msg.magic", ParamType::UInt { bits: 32 }),
                ParamSpec::new(1, "idx", "xnu_ipc_parse_msg.idx", ParamType::UInt { bits: 32 }),
                ParamSpec::new(2, "delta", "xnu_ipc_parse_msg.delta", ParamType::Int { bits: 32 }),
            ],
            returns_void: false,
        },
        handoff_model,
    );
    let handoff_verdict =
        synthesize_and_validate(&handoff_req, &dir.join("fuzz_repro_handoff"))
            .expect("probare-repro handoff failed");
    println!("[Suite 3.1] Fuzz -> probare-repro handoff verdict: {handoff_verdict:?}");
    assert!(
        handoff_verdict.is_confirmed(),
        "fuzz-discovered crash witness must confirm live in probare-repro, got {handoff_verdict:?}"
    );

    // --- 3.2 All 4 solver array-model formats in `probare-driver` + live solvers ---
    // Format 1: `((as const (Array ...)) val)`
    let fmt1 = "sat\n((mem ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00)))\n";
    let ans1 = parse_answer(fmt1, "", Some(0), false);
    assert!(
        matches!(ans1, SolverAnswer::Sat(ref m) if matches!(m.get("mem"), Some(ModelValue::MapArray { .. }))),
        "Format 1 (as const) failed: {ans1:?}"
    );

    // Format 2: `(store ...)`
    let fmt2 = "sat\n((mem (store ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00) #x0000000000000004 #x2a)))\n";
    let ans2 = parse_answer(fmt2, "", Some(0), false);
    match ans2 {
        SolverAnswer::Sat(ref m) => match m.get("mem") {
            Some(ModelValue::MapArray { stores, .. }) => {
                assert_eq!(
                    stores.get(&4),
                    Some(&ModelValue::BitVec { width: 8, value: 0x2a })
                );
            }
            other => panic!("Format 2 expected MapArray, got {other:?}"),
        },
        other => panic!("Format 2 (store) failed: {other:?}"),
    }

    // Format 3: `(lambda ((x ...)) ...)`
    let fmt3 = "sat\n((mem (lambda ((x (_ BitVec 64))) (ite (= x #x0000000000000008) #x7f #x00))))\n";
    let ans3 = parse_answer(fmt3, "", Some(0), false);
    match ans3 {
        SolverAnswer::Sat(ref m) => match m.get("mem") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(default.as_i128(), Some(0));
                assert_eq!(
                    stores.get(&8),
                    Some(&ModelValue::BitVec { width: 8, value: 0x7f })
                );
            }
            other => panic!("Format 3 expected MapArray, got {other:?}"),
        },
        other => panic!("Format 3 (lambda) failed: {other:?}"),
    }

    // Format 4: `(_ as-array k!N)` + `(define-fun k!N ...)`
    let fmt4 = r#"sat
(
  (define-fun k!0 ((x!0 (_ BitVec 64))) (_ BitVec 8)
    (ite (= x!0 #x0000000000000010) #xab #x00))
  (define-fun mem () (Array (_ BitVec 64) (_ BitVec 8))
    (_ as-array k!0))
)
"#;
    let ans4 = parse_answer(fmt4, "", Some(0), false);
    match ans4 {
        SolverAnswer::Sat(ref m) => match m.get("mem") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(default.as_i128(), Some(0));
                assert_eq!(
                    stores.get(&0x10),
                    Some(&ModelValue::BitVec { width: 8, value: 0xab })
                );
            }
            other => panic!("Format 4 expected MapArray, got {other:?}"),
        },
        other => panic!("Format 4 (as-array + define-fun) failed: {other:?}"),
    }

    // Live array query across ALL 3 real solvers: bitwuzla, z3, cvc5!
    let live_arr_smt = r#"(set-logic QF_ABV)
(set-option :produce-models true)
(declare-const mem (Array (_ BitVec 64) (_ BitVec 8)))
(assert (= (select mem #x0000000000000004) #x42))
(assert (= (select mem #x0000000000000008) #x99))
(check-sat)
(get-value (mem))
"#;
    for (name, cfg) in [
        ("bitwuzla", SolverConfig::bitwuzla(Duration::from_secs(10))),
        ("z3", SolverConfig::z3(Duration::from_secs(10))),
        ("cvc5", SolverConfig::cvc5(Duration::from_secs(10))),
    ] {
        let ans = run_solver(&cfg, live_arr_smt).expect("live array run_solver io error");
        println!("[Suite 3.2] Live {name} array answer: {ans:?}");
        assert!(
            matches!(ans, SolverAnswer::Sat(ref m) if matches!(m.get("mem"), Some(ModelValue::MapArray { .. }))),
            "live solver '{name}' must return Sat(MapArray) with 0 Malformed errors, got {ans:?}"
        );
    }

    // --- 3.3 Query-size budget & zero-zombie timeout ---
    // (a) Oversized SMT query -> must return `skipped(query_budget)` WITHOUT spawning solver!
    let mut oversized_smt = String::with_capacity(5 * 1024 * 1024);
    oversized_smt.push_str("(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n");
    while oversized_smt.len() < 4 * 1024 * 1024 + 65_536 {
        oversized_smt.push_str("(assert (= (bvadd x (_ bv0 32)) x))\n");
    }
    oversized_smt.push_str("(check-sat)\n");

    let sentinel_cfg = SolverConfig::custom(
        "/nonexistent/probare_must_not_spawn_on_oversized_query",
        Duration::from_secs(5),
        Vec::new(),
    );
    let t0 = Instant::now();
    let budget_res = run_solver(&sentinel_cfg, &oversized_smt);
    let budget_elapsed = t0.elapsed();
    println!(
        "[Suite 3.3a] Oversized query ({} bytes) returned {budget_res:?} in {:?}",
        oversized_smt.len(),
        budget_elapsed
    );
    let budget_ans = match budget_res {
        Ok(a) => a,
        Err(e) => panic!(
            "oversized SMT query spawned solver instead of returning skipped(query_budget): {e}"
        ),
    };
    let dbg_budget = format!("{budget_ans:?}").to_ascii_lowercase();
    assert!(
        dbg_budget.contains("querybudget") || dbg_budget.contains("query_budget"),
        "expected skipped(query_budget) variant for oversized SMT query, got {budget_ans:?}"
    );
    assert!(
        budget_elapsed < Duration::from_millis(250),
        "query-budget short-circuit must not spawn subprocess (took {budget_elapsed:?})"
    );

    // (b) Deliberately hard 64-bit nonlinear semiprime factoring query with 1s timeout
    //     across z3, cvc5, and bitwuzla -> must terminate within 2.5s and leave 0 orphan processes!
    // Product of two large 32-bit primes: 4294967291 * 4294967279 = 18446744004990074889 = 0xffffffd600000059
    // Combined with a second 64-bit multiplication constraint so bit-blasting saturates >1s.
    let hard_nl_smt = r#"(set-logic QF_BV)
(declare-const p (_ BitVec 64))
(declare-const q (_ BitVec 64))
(declare-const r (_ BitVec 64))
(declare-const s (_ BitVec 64))
(assert (bvugt p #x0000000080000000))
(assert (bvugt q #x0000000080000000))
(assert (bvule p q))
(assert (= (bvmul p q) #xffffffd600000059))
(assert (bvugt r #x0000000080000000))
(assert (bvugt s #x0000000080000000))
(assert (bvule r s))
(assert (= (bvmul r s) #xffffffae000002d1))
(assert (distinct p r))
(check-sat)
"#;
    for (name, cfg) in [
        ("z3", SolverConfig::z3(Duration::from_secs(1))),
        ("cvc5", SolverConfig::cvc5(Duration::from_secs(1))),
        ("bitwuzla", SolverConfig::bitwuzla(Duration::from_secs(1))),
    ] {
        let start = Instant::now();
        let ans = run_solver(&cfg, hard_nl_smt).expect("timeout torture io error");
        let elapsed = start.elapsed();
        println!("[Suite 3.3b] Hard 64-bit nonlinear ({name}): ans={ans:?}, elapsed={elapsed:?}");
        assert!(
            elapsed <= Duration::from_millis(2500),
            "solver '{name}' exceeded 2.5s wall-clock timeout bound: {elapsed:?}"
        );
        assert!(
            matches!(ans, SolverAnswer::Timeout | SolverAnswer::Sat(_)),
            "expected Timeout (or lucky Sat) from '{name}', got {ans:?}"
        );
    }

    // Small settle check + strict 0 orphan/zombie solver process assertion.
    std::thread::sleep(Duration::from_millis(50));
    let orphans = count_child_solver_processes();
    assert!(
        orphans.is_empty(),
        "detected orphan/zombie solver processes after timeout torture: {orphans:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// SUITE 4: Compositional Reachability & Live Sanitizer Witness Oracle Matrix
// ============================================================================

#[test]
fn suite4_compositional_reachability_and_sanitizer_oracle_matrix() {
    let dir = std::env::temp_dir().join(format!("probare_xnu_gauntlet_s4_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create s4 dir");

    // 4.1(a) Heap OOB write
    let oob_c = dir.join("m1_oob_write.c");
    fs::write(
        &oob_c,
        "#include <stdint.h>\nvoid heap_oob_write(uint8_t *buf, uint32_t idx) {\n    buf[idx] = 0xAAU;\n}\n",
    )
    .expect("write oob_c");
    let mut oob_model = NormalizedModel::default();
    oob_model.bindings.insert(
        "heap_oob_write.buf".to_string(),
        NormalizedValue::BitVec {
            width: 64,
            value: u128::from(DEFAULT_HEAP_BASE),
        },
    );
    oob_model.bindings.insert(
        "heap_oob_write.buf.size".to_string(),
        NormalizedValue::BitVec { width: 64, value: 16 },
    );
    oob_model.bindings.insert(
        "heap_oob_write.idx".to_string(),
        NormalizedValue::BitVec { width: 32, value: 24 },
    );
    let oob_dir = dir.join("out_oob");
    let oob_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "heap_oob_write".to_string(),
                obligation_label: "heap_oob_write:store:Oob".to_string(),
                obligation_kind: ObligationKind::Oob,
                source_path: oob_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(
                        0,
                        "buf",
                        "heap_oob_write.buf",
                        ParamType::Ptr {
                            pointee: Box::new(ParamType::UInt { bits: 8 }),
                            c_type: "uint8_t *".to_string(),
                        },
                    ),
                    ParamSpec::new(1, "idx", "heap_oob_write.idx", ParamType::UInt { bits: 32 }),
                ],
                returns_void: true,
            },
            oob_model,
        ),
        &oob_dir,
    )
    .expect("oob repro failed");
    assert!(
        matches!(
            oob_v,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::AddressSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("heap_oob_write")
        ),
        "4.1(a) Heap OOB write failed: {oob_v:?}"
    );
    assert!(list_files_with_ext(&oob_dir, "bin").is_empty());

    // 4.1(b) Pointer aliasing (two pointers `p` and `q` merged into ONE `calloc` block!)
    // Bug only triggers when `p` and `q` alias the same underlying allocation: writing `*p = 64`
    // mutates `q[1]` (since `p == q + 1`), causing `q[q[1]]` to write out of bounds!
    let alias_c = dir.join("m2_alias.c");
    fs::write(
        &alias_c,
        r#"#include <stdint.h>
void aliased_oob_write(uint32_t *p, uint32_t *q) {
    q[1] = 2U;
    *p = 40U;
    uint32_t idx = q[1];
    q[idx] = 0xDEADBEEFU;
}
"#,
    )
    .expect("write alias_c");
    let mut alias_model = NormalizedModel::default();
    // Deliberately put `p = base + 4` BEFORE `q = base` to stress out-of-order pointer merging!
    alias_model.bindings.insert(
        "aliased_oob_write.p".to_string(),
        NormalizedValue::BitVec {
            width: 64,
            value: u128::from(DEFAULT_HEAP_BASE + 4),
        },
    );
    alias_model.bindings.insert(
        "aliased_oob_write.q".to_string(),
        NormalizedValue::BitVec {
            width: 64,
            value: u128::from(DEFAULT_HEAP_BASE),
        },
    );
    alias_model.bindings.insert(
        "aliased_oob_write.q.size".to_string(),
        NormalizedValue::BitVec { width: 64, value: 16 },
    );
    let alias_dir = dir.join("out_alias");
    let alias_art = probare_repro::synthesize_and_validate_detailed(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "aliased_oob_write".to_string(),
                obligation_label: "aliased_oob_write:store:Oob".to_string(),
                obligation_kind: ObligationKind::Oob,
                source_path: alias_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(
                        0,
                        "p",
                        "aliased_oob_write.p",
                        ParamType::Ptr {
                            pointee: Box::new(ParamType::UInt { bits: 32 }),
                            c_type: "uint32_t *".to_string(),
                        },
                    ),
                    ParamSpec::new(
                        1,
                        "q",
                        "aliased_oob_write.q",
                        ParamType::Ptr {
                            pointee: Box::new(ParamType::UInt { bits: 32 }),
                            c_type: "uint32_t *".to_string(),
                        },
                    ),
                ],
                returns_void: true,
            },
            alias_model,
        ),
        &alias_dir,
    )
    .expect("alias repro failed");
    println!(
        "[Suite 4.1b] Pointer aliasing objects={}, verdict={:?}",
        alias_art.heap.objects.len(),
        alias_art.verdict
    );
    assert_eq!(
        alias_art.heap.objects.len(),
        1,
        "aliased pointers p and q must merge into ONE calloc block, got {:?}",
        alias_art.heap.objects
    );
    assert!(
        matches!(
            alias_art.verdict,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::AddressSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("aliased_oob_write")
        ),
        "4.1(b) Pointer aliasing OOB write failed: {:?}",
        alias_art.verdict
    );
    assert!(list_files_with_ext(&alias_dir, "bin").is_empty());

    // 4.1(c) NULL pointer dereference
    let null_c = dir.join("m3_null_deref.c");
    fs::write(
        &null_c,
        "#include <stdint.h>\nuint32_t null_deref_target(uint32_t *ptr) {\n    return *ptr;\n}\n",
    )
    .expect("write null_c");
    let mut null_model = NormalizedModel::default();
    null_model.bindings.insert(
        "null_deref_target.ptr".to_string(),
        NormalizedValue::BitVec { width: 64, value: 0 },
    );
    let null_dir = dir.join("out_null");
    let null_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "null_deref_target".to_string(),
                obligation_label: "null_deref_target:load:NullDeref".to_string(),
                obligation_kind: ObligationKind::NullDeref,
                source_path: null_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![ParamSpec::new(
                    0,
                    "ptr",
                    "null_deref_target.ptr",
                    ParamType::Ptr {
                        pointee: Box::new(ParamType::UInt { bits: 32 }),
                        c_type: "uint32_t *".to_string(),
                    },
                )],
                returns_void: false,
            },
            null_model,
        ),
        &null_dir,
    )
    .expect("null repro failed");
    assert!(
        matches!(
            null_v,
            ReproVerdict::ConfirmedBug { ref crash_log, .. }
                if crash_log.contains("null_deref_target")
        ),
        "4.1(c) NULL pointer deref failed: {null_v:?}"
    );
    assert!(list_files_with_ext(&null_dir, "bin").is_empty());

    // 4.1(d) Use-after-free AND double-free
    let uaf_c = dir.join("m4_uaf.c");
    fs::write(
        &uaf_c,
        "#include <stdint.h>\nuint8_t uaf_read_target(uint8_t *p) {\n    return p[0];\n}\n",
    )
    .expect("write uaf_c");
    let mut uaf_model = NormalizedModel::default();
    uaf_model.bindings.insert(
        "uaf_read_target.p".to_string(),
        NormalizedValue::BitVec {
            width: 64,
            value: u128::from(DEFAULT_HEAP_BASE),
        },
    );
    uaf_model.bindings.insert(
        "obj_0.size".to_string(),
        NormalizedValue::BitVec { width: 64, value: 32 },
    );
    uaf_model.bindings.insert("freed.0".to_string(), NormalizedValue::Bool(true));
    let uaf_dir = dir.join("out_uaf");
    let uaf_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "uaf_read_target".to_string(),
                obligation_label: "uaf_read_target:load:UseAfterFree".to_string(),
                obligation_kind: ObligationKind::UseAfterFree,
                source_path: uaf_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![ParamSpec::new(
                    0,
                    "p",
                    "uaf_read_target.p",
                    ParamType::Ptr {
                        pointee: Box::new(ParamType::UInt { bits: 8 }),
                        c_type: "uint8_t *".to_string(),
                    },
                )],
                returns_void: false,
            },
            uaf_model,
        ),
        &uaf_dir,
    )
    .expect("uaf repro failed");
    assert!(
        matches!(
            uaf_v,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::AddressSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("heap-use-after-free") && crash_log.contains("uaf_read_target")
        ),
        "4.1(d1) Use-after-free failed: {uaf_v:?}"
    );
    assert!(list_files_with_ext(&uaf_dir, "bin").is_empty());

    let df_c = dir.join("m4_double_free.c");
    fs::write(
        &df_c,
        "#include <stdlib.h>\n#include <stdint.h>\nvoid double_free_target(uint8_t *p) {\n    free(p);\n}\n",
    )
    .expect("write df_c");
    let mut df_model = NormalizedModel::default();
    df_model.bindings.insert(
        "double_free_target.p".to_string(),
        NormalizedValue::BitVec {
            width: 64,
            value: u128::from(DEFAULT_HEAP_BASE),
        },
    );
    df_model.bindings.insert(
        "obj_0.size".to_string(),
        NormalizedValue::BitVec { width: 64, value: 32 },
    );
    df_model.bindings.insert("freed.0".to_string(), NormalizedValue::Bool(true));
    let df_dir = dir.join("out_df");
    let df_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "double_free_target".to_string(),
                obligation_label: "double_free_target:call:free:DoubleFree".to_string(),
                obligation_kind: ObligationKind::DoubleFree,
                source_path: df_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![ParamSpec::new(
                    0,
                    "p",
                    "double_free_target.p",
                    ParamType::Ptr {
                        pointee: Box::new(ParamType::UInt { bits: 8 }),
                        c_type: "uint8_t *".to_string(),
                    },
                )],
                returns_void: true,
            },
            df_model,
        ),
        &df_dir,
    )
    .expect("double-free repro failed");
    assert!(
        matches!(
            df_v,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::AddressSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("double-free") && crash_log.contains("double_free_target")
        ),
        "4.1(d2) Double-free failed: {df_v:?}"
    );
    assert!(list_files_with_ext(&df_dir, "bin").is_empty());

    // 4.1(e) Signed integer overflow (`-fsanitize=undefined`)
    let sovf_c = dir.join("m5_signed_ovf.c");
    fs::write(
        &sovf_c,
        "#include <stdint.h>\nint32_t signed_ovf_target(int32_t a, int32_t b) {\n    return a + b;\n}\n",
    )
    .expect("write sovf_c");
    let mut sovf_model = NormalizedModel::default();
    sovf_model.bindings.insert(
        "signed_ovf_target.a".to_string(),
        NormalizedValue::BitVec {
            width: 32,
            value: 0x7fff_ffff,
        },
    );
    sovf_model.bindings.insert(
        "signed_ovf_target.b".to_string(),
        NormalizedValue::BitVec { width: 32, value: 1 },
    );
    let sovf_dir = dir.join("out_sovf");
    let sovf_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "signed_ovf_target".to_string(),
                obligation_label: "signed_ovf_target:add:AddNsw".to_string(),
                obligation_kind: ObligationKind::SignedOverflow,
                source_path: sovf_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(0, "a", "signed_ovf_target.a", ParamType::Int { bits: 32 }),
                    ParamSpec::new(1, "b", "signed_ovf_target.b", ParamType::Int { bits: 32 }),
                ],
                returns_void: false,
            },
            sovf_model,
        ),
        &sovf_dir,
    )
    .expect("signed overflow repro failed");
    assert!(
        matches!(
            sovf_v,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::UndefinedBehaviorSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("signed integer overflow") && crash_log.contains("signed_ovf_target")
        ),
        "4.1(e) Signed integer overflow failed: {sovf_v:?}"
    );
    assert!(list_files_with_ext(&sovf_dir, "bin").is_empty());

    // 4.1(f) Unsigned integer underflow (`-fsanitize=unsigned-integer-overflow`)
    let uund_c = dir.join("m6_unsigned_underflow.c");
    fs::write(
        &uund_c,
        "#include <stdint.h>\nuint32_t unsigned_underflow_target(uint32_t b, uint32_t a) {\n    return b - a;\n}\n",
    )
    .expect("write uund_c");
    let mut uund_model = NormalizedModel::default();
    uund_model.bindings.insert(
        "unsigned_underflow_target.b".to_string(),
        NormalizedValue::BitVec { width: 32, value: 4 },
    );
    uund_model.bindings.insert(
        "unsigned_underflow_target.a".to_string(),
        NormalizedValue::BitVec { width: 32, value: 12 },
    );
    let uund_dir = dir.join("out_uund");
    let uund_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "unsigned_underflow_target".to_string(),
                obligation_label: "unsigned_underflow_target:sub:SubNuw".to_string(),
                obligation_kind: ObligationKind::UnsignedOverflow,
                source_path: uund_c,
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(
                        0,
                        "b",
                        "unsigned_underflow_target.b",
                        ParamType::UInt { bits: 32 },
                    ),
                    ParamSpec::new(
                        1,
                        "a",
                        "unsigned_underflow_target.a",
                        ParamType::UInt { bits: 32 },
                    ),
                ],
                returns_void: false,
            },
            uund_model,
        ),
        &uund_dir,
    )
    .expect("unsigned underflow repro failed");
    assert!(
        matches!(
            uund_v,
            ReproVerdict::ConfirmedBug {
                sanitizer_kind: SanitizerKind::UndefinedBehaviorSanitizer,
                ref crash_log,
                ..
            } if crash_log.contains("unsigned integer overflow")
                && crash_log.contains("unsigned_underflow_target")
        ),
        "4.1(f) Unsigned integer underflow failed: {uund_v:?}"
    );
    assert!(list_files_with_ext(&uund_dir, "bin").is_empty());

    // 4.1(g) 2-step ComposedTrace from `probare-compose` -> `probare-repro` live ASan
    let comp_c = dir.join("m7_xnu_kmsg_chain.c");
    fs::write(
        &comp_c,
        r#"#include <stdint.h>
#include <stdlib.h>

uint8_t *kmsg_alloc_body(uint32_t desc_cnt) {
    uint32_t bytes = desc_cnt * 16U;
    if (bytes == 0U) bytes = 16U;
    return (uint8_t *)calloc(1, bytes);
}

void kmsg_write_trailer(uint8_t *buf, uint32_t off) {
    buf[off] = 0x7FU;
}
"#,
    )
    .expect("write comp_c");
    let mut v1 = BTreeMap::new();
    v1.insert("desc_cnt".to_string(), "(_ BitVec 32)".to_string());
    v1.insert("bytes".to_string(), "(_ BitVec 32)".to_string());
    let d1 = DefectSummary {
        id: "XNU-D1-wrap".to_string(),
        func_name: "kmsg_alloc_body".to_string(),
        source_file: comp_c.to_string_lossy().into_owned(),
        obligation_label: "kmsg_alloc_body:mul:UnsignedOverflow".to_string(),
        obligation_kind: "UnsignedOverflow".to_string(),
        class: DefectClass::MemoryBounds,
        scope: Scope::SharedObject("kmsg_body".to_string()),
        state_vars: v1,
        precondition_smt: "(bvuge desc_cnt (_ bv268435457 32))".to_string(),
        postcondition_effect_smt:
            "(and (= bytes (bvmul desc_cnt (_ bv16 32))) (bvugt bytes (_ bv0 32)) (bvule bytes (_ bv32 32)))"
                .to_string(),
        is_entry_triggerable: true,
        is_critical_sink: false,
        witness_values: BTreeMap::new(),
    };
    let mut v2 = BTreeMap::new();
    v2.insert("bytes".to_string(), "(_ BitVec 32)".to_string());
    v2.insert("off".to_string(), "(_ BitVec 32)".to_string());
    let d2 = DefectSummary {
        id: "XNU-D2-oob".to_string(),
        func_name: "kmsg_write_trailer".to_string(),
        source_file: comp_c.to_string_lossy().into_owned(),
        obligation_label: "kmsg_write_trailer:store:Oob".to_string(),
        obligation_kind: "Oob".to_string(),
        class: DefectClass::MemoryBounds,
        scope: Scope::SharedObject("kmsg_body".to_string()),
        state_vars: v2,
        precondition_smt:
            "(and (bvule bytes (_ bv32 32)) (= off (_ bv48 32)) (bvuge off bytes))".to_string(),
        postcondition_effect_smt: "(bvuge off bytes)".to_string(),
        is_entry_triggerable: false,
        is_critical_sink: true,
        witness_values: BTreeMap::new(),
    };
    let traces = search_composed_traces(&[d1, d2], &ComposeConfig::default())
        .expect("search_composed_traces failed");
    assert_eq!(traces.len(), 1);
    let mut comp_spec = ComposedTargetSpec::new("xnu_kmsg_chain", vec![comp_c]);
    comp_spec.step_targets = vec![
        ComposedStepTarget {
            func_name: "kmsg_alloc_body".to_string(),
            obligation_kind: ObligationKind::Oob,
            return_c_type: Some("uint8_t *".to_string()),
            args: vec![ComposedArgWiring::FromJointModel {
                var_name: "desc_cnt".to_string(),
                c_type: "uint32_t".to_string(),
                unsigned: true,
                fallback: 0x1000_0001,
            }],
        },
        ComposedStepTarget {
            func_name: "kmsg_write_trailer".to_string(),
            obligation_kind: ObligationKind::Oob,
            return_c_type: None,
            args: vec![
                ComposedArgWiring::FromStepReturn {
                    step_index: 0,
                    c_type: "uint8_t *".to_string(),
                },
                ComposedArgWiring::FromJointModel {
                    var_name: "off".to_string(),
                    c_type: "uint32_t".to_string(),
                    unsigned: true,
                    fallback: 48,
                },
            ],
        },
    ];
    let comp_dir = dir.join("out_comp");
    let comp_art = synthesize_and_validate_composed(&traces[0], &comp_spec, &comp_dir)
        .expect("composed repro failed");
    assert!(
        matches!(
            comp_art.status,
            DefectPromotion::ConfirmedDefect {
                sanitizer_kind: SanitizerKind::AddressSanitizer,
                ref sanitizer_log,
                ..
            } if sanitizer_log.contains("kmsg_write_trailer")
                && sanitizer_log.contains("heap-buffer-overflow")
        ),
        "4.1(g) Composed trace ASan confirmation failed: {:?}",
        comp_art.status
    );
    assert!(list_files_with_ext(&comp_dir, "bin").is_empty());

    // 4.2 Anti-false-positive oracle checks
    let safe_c = dir.join("m8_safe_and_mismatched.c");
    fs::write(
        &safe_c,
        r#"#include <stdint.h>
int32_t safe_clamped_add(int32_t a, int32_t b) {
    if (a > 1000 || a < -1000 || b > 1000 || b < -1000) return 0;
    return a + b;
}
"#,
    )
    .expect("write safe_c");
    let mut mismatch_model = NormalizedModel::default();
    mismatch_model.bindings.insert(
        "safe_clamped_add.a".to_string(),
        NormalizedValue::BitVec {
            width: 32,
            value: 0x7fff_ffff,
        },
    );
    mismatch_model.bindings.insert(
        "safe_clamped_add.b".to_string(),
        NormalizedValue::BitVec { width: 32, value: 1 },
    );
    let safe_v = synthesize_and_validate(
        &ReproRequest::from_normalized_model(
            CTargetSpec {
                func_name: "safe_clamped_add".to_string(),
                obligation_label: "safe_clamped_add:add:AddNsw".to_string(),
                obligation_kind: ObligationKind::SignedOverflow,
                source_path: safe_c.clone(),
                source_contents: None,
                extra_headers: Vec::new(),
                include_dirs: Vec::new(),
                defines: Vec::new(),
                params: vec![
                    ParamSpec::new(0, "a", "safe_clamped_add.a", ParamType::Int { bits: 32 }),
                    ParamSpec::new(1, "b", "safe_clamped_add.b", ParamType::Int { bits: 32 }),
                ],
                returns_void: false,
            },
            mismatch_model,
        ),
        &dir.join("out_safe_fp"),
    )
    .expect("safe anti-FP run failed");
    assert!(
        matches!(safe_v, ReproVerdict::SpuriousOrUnmodeledEnv { .. }),
        "safe function with mismatched overflow model MUST return SpuriousOrUnmodeledEnv, got {safe_v:?}"
    );
    // Stack-match invariant rejects crash in an unrelated function.
    let unrelated_crash = "==999==ERROR: AddressSanitizer: heap-buffer-overflow\n    #0 0x401000 in unrelated_helper other.c:10\n";
    assert!(!crash_matches_target(
        unrelated_crash,
        "safe_clamped_add",
        &safe_c
    ));

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// SUITE 5: Deterministic Audit Report, Upstream Dedup & TCB Tamper Check
// ============================================================================

#[test]
fn suite5_audit_report_upstream_dedup_and_tcb_tamper() {
    let root = workspace_root();
    let (xnu_dir, xnu_tag, xnu_sha) = ensure_latest_xnu_checkout();
    let verifier_bin = root.join("target/release/probare-verify");
    assert!(
        verifier_bin.is_file(),
        "untouched TCB verifier missing at '{}'",
        verifier_bin.display()
    );

    let dir = std::env::temp_dir().join(format!("probare_xnu_gauntlet_s5_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create s5 dir");

    // 5.1 Upstream git dedup (offline against cloned XNU tag) + intra-run dedup
    let dcfg = DedupConfig::offline(&xnu_dir);
    let active = check_upstream_dedup("osfmk/ipc/ipc_entry.c", "ipc_entry_alloc", None, &dcfg);
    assert!(
        matches!(active, DedupStatus::ActiveAtHead { ref head_sha } if head_sha == &xnu_sha),
        "expected ActiveAtHead for real XNU file+symbol, got {active:?}"
    );
    let absent = check_upstream_dedup("osfmk/ipc/nonexistent_deleted_file.c", "foo", None, &dcfg);
    assert!(
        matches!(absent, DedupStatus::ResolvedUpstream { .. }),
        "expected ResolvedUpstream for absent file, got {absent:?}"
    );

    let f_unconfirmed = AuditFinding {
        id: "XNU-0001-raw".to_string(),
        file_path: "osfmk/ipc/ipc_entry.c".to_string(),
        line: 42,
        commit_sha: xnu_sha.clone(),
        function_name: "ipc_entry_alloc".to_string(),
        obligation_label: "ipc_entry_alloc:store:Oob".to_string(),
        obligation_kind: "Oob".to_string(),
        severity: "high".to_string(),
        confirmed_defect: false,
        root_cause: "Candidate OOB".to_string(),
        composed_trace: None,
        regression_test_path: None,
        regression_test_source: None,
        sanitizer_log: None,
        pch_v3_path: None,
        pch_v3_sha256: None,
    };
    let mut f_confirmed = f_unconfirmed.clone();
    f_confirmed.id = "XNU-0001".to_string();
    f_confirmed.severity = "critical".to_string();
    f_confirmed.confirmed_defect = true;
    f_confirmed.root_cause = format!("Confirmed defect on {xnu_tag} ({xnu_sha})");
    f_confirmed.sanitizer_log =
        Some("ERROR: AddressSanitizer: heap-buffer-overflow in ipc_entry_alloc".to_string());

    let deduped = deduplicate_findings(vec![f_unconfirmed, f_confirmed]);
    assert_eq!(deduped.len(), 1);
    assert!(deduped[0].confirmed_defect);

    // Emit SARIF 2.1.0, Markdown, plain-text, and Ed25519-signed `.pch` v3 proof bundle.
    let mut packet = AuditPacket {
        target_root: xnu_dir.to_string_lossy().into_owned(),
        commit_sha: xnu_sha.clone(),
        profile: "darwin-clang".to_string(),
        files_scanned: 76,
        files_skipped_missing_headers: 70,
        findings: deduped,
        pch_v3_bytes: Vec::new(),
    };
    let bundle =
        emit_audit_bundle(&mut packet, &dir, ReportFormat::Sarif).expect("emit_audit_bundle");
    assert_eq!(packet.pch_v3_bytes.len(), 512);

    let sarif = fs::read_to_string(&bundle.sarif_path).expect("read sarif");
    let md = fs::read_to_string(&bundle.markdown_path).expect("read md");
    let txt = fs::read_to_string(&bundle.text_path).expect("read txt");
    assert!(sarif.contains("\"version\": \"2.1.0\""));
    assert!(sarif.contains(&xnu_sha));
    assert!(sarif.contains(&bundle.pch_v3_sha256));
    assert!(md.contains("XNU-0001") && md.contains(&xnu_sha));
    assert!(txt.contains("XNU-0001") && txt.contains(&xnu_sha));

    // 5.2 Offline TCB verification (< 10 ms) & 1-byte payload/signature tamper rejection!
    // Warm up binary into page cache once, then measure live verification latency.
    let warm = Command::new(&verifier_bin)
        .arg(&bundle.pch_v3_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("warm probare-verify failed");
    assert!(
        warm.status.success(),
        "valid .pch v3 failed probare-verify:\n{}",
        String::from_utf8_lossy(&warm.stderr)
    );

    let t0 = Instant::now();
    let v_ok = Command::new(&verifier_bin)
        .arg(&bundle.pch_v3_path)
        .output()
        .expect("timed probare-verify failed");
    let v_elapsed = t0.elapsed();
    let v_stdout = String::from_utf8_lossy(&v_ok.stdout);
    println!("[Suite 5.2] Valid .pch v3 verified in {v_elapsed:?}: {}", v_stdout.trim());
    assert!(v_ok.status.success());
    assert!(v_stdout.contains("VERIFIED (.pch v3)"));
    assert!(v_stdout.contains("Ed25519 VALID"));
    assert!(
        v_elapsed < Duration::from_millis(10),
        "offline TCB verification exceeded 10 ms budget: {v_elapsed:?}"
    );

    // Tamper test 1: flip 1 byte inside signed payload (byte 20 in refinement_chain_hash).
    let mut tampered_payload = packet.pch_v3_bytes.clone();
    tampered_payload[20] ^= 0x01;
    let payload_tamper_path = dir.join("tampered_payload.pch");
    fs::write(&payload_tamper_path, &tampered_payload).expect("write tampered payload");
    let v_bad_payload = Command::new(&verifier_bin)
        .arg(&payload_tamper_path)
        .output()
        .expect("probare-verify tampered payload");
    println!(
        "[Suite 5.2] Tampered payload exit={:?}, stderr={}",
        v_bad_payload.status.code(),
        String::from_utf8_lossy(&v_bad_payload.stderr).trim()
    );
    assert!(
        !v_bad_payload.status.success(),
        "TCB probare-verify MUST reject 1-byte payload tamper"
    );

    // Tamper test 2: flip 1 byte inside trailing 64-byte Ed25519 signature (byte 480).
    let mut tampered_sig = packet.pch_v3_bytes.clone();
    tampered_sig[480] ^= 0x80;
    let sig_tamper_path = dir.join("tampered_sig.pch");
    fs::write(&sig_tamper_path, &tampered_sig).expect("write tampered sig");
    let v_bad_sig = Command::new(&verifier_bin)
        .arg(&sig_tamper_path)
        .output()
        .expect("probare-verify tampered sig");
    println!(
        "[Suite 5.2] Tampered signature exit={:?}, stderr={}",
        v_bad_sig.status.code(),
        String::from_utf8_lossy(&v_bad_sig.stderr).trim()
    );
    assert!(
        !v_bad_sig.status.success(),
        "TCB probare-verify MUST reject 1-byte signature tamper"
    );

    let _ = fs::remove_dir_all(&dir);
}
