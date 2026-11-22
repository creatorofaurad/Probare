//! AFL++ and native SMT-directed fuzzing orchestrator (`probare-fuzz run` & `probare-fuzz audit`).
//!
//! Executes the complete 9-phase hybrid verification & directed fuzzing pipeline:
//! 1. `map::build_map_with_includes` (dual-solver block partitioning)
//! 2. `seeds::synthesize_seeds_mut` (Z3 path-constraint cracking)
//! 3. `daemon::spawn_fuzz_daemon` (Unix-domain socket server; graceful no-daemon fallback)
//! 4. Spawn `AFL++` (parallel `-M`/`-S` when `fuzz_cores > 1`) or native SMT-directed engine
//! 5. Monitor `fuzzer_stats` every 30s
//! 6. Await campaign completion / timeout (catching crashes or OOM exit signals cleanly)
//! 7. Collect raw crashes from `afl_out/`
//! 8. `triage::triage_crashes_with_harness` (confirm, minimize, `exploit.c`, `.pch` v2, SARIF)
//! 9. Emit `summary.md` and return canonical exit code (`0`, `10`, `11`, `20`).

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use probare_core::pch::PchVerdict;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::config::{FuzzConfig, EXIT_PROVED, EXIT_REFUTED, EXIT_UNKNOWN};
use crate::daemon::spawn_fuzz_daemon;
use crate::harness_gen::{compile_c_harness, generate_c_harness};
use crate::map::{build_map_with_includes, ensure_ll_file, ProbareMap, VerdictStatus};
use crate::pch_fuzz::{emit_verdict_pch, FuzzPchRequest};
use crate::seeds::{solve_smt_to_seed, synthesize_seeds_mut, FuzzSeed};
use crate::triage::{emit_triage_sarif, triage_crashes_with_harness, TriageResult};

/// Summary of a completed `probare-fuzz run` campaign.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuzzSessionReport {
    /// Execution engine used (`afl++` or `probare-native-directed`).
    pub engine: String,
    /// Total basic blocks mapped.
    pub total_blocks: usize,
    /// Number of `PROVED` (pruned) blocks.
    pub pruned_blocks: usize,
    /// Number of `UNKNOWN` blocks targeted.
    pub unknown_blocks: usize,
    /// Number of `REFUTED` blocks statically caught.
    pub refuted_blocks: usize,
    /// Number of initial Z3 seeds synthesized.
    pub seeds_count: usize,
    /// Directory where crash inputs were written.
    pub crashes_dir: String,
    /// Number of raw crash files discovered.
    pub crashes_found: usize,
    /// Number of replay-confirmed crashes after triage.
    pub confirmed_crashes: usize,
    /// Canonical Probare exit code (`0` PROVED, `10` REFUTED, `11` UNKNOWN).
    pub exit_code: u8,
}

/// Complete report returned by one-command `probare-fuzz audit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditOutcome {
    /// Session report.
    pub session: FuzzSessionReport,
    /// Triage findings.
    pub triage: Vec<TriageResult>,
    /// Emitted `.pch` v2 certificate paths.
    pub pch_files: Vec<String>,
    /// Path to the SARIF 2.1.0 report.
    pub sarif_path: String,
    /// Path to `summary.md`.
    pub summary_path: String,
}

/// Compiles multiple `.c` translation units to LLVM bitcode (`.bc`) and links them
/// into a single whole-subsystem module (`output`) via `llvm-link` (`Primitive 4`).
pub fn link_subsystem(source_files: &[PathBuf], output: &Path) -> Result<PathBuf> {
    if source_files.is_empty() {
        bail!("link_subsystem requires at least one C source file");
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let work_dir = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut bc_files: Vec<PathBuf> = Vec::with_capacity(source_files.len());
    for (idx, src) in source_files.iter().enumerate() {
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("unit");
        let bc = work_dir.join(format!("{stem}_{idx}.bc"));
        let status = std::process::Command::new("clang")
            .args(["-O0", "-emit-llvm", "-c", "-g", "-fno-discard-value-names"])
            .arg(src)
            .arg("-o")
            .arg(&bc)
            .status()
            .with_context(|| format!("failed invoking clang on '{}'", src.display()))?;
        if !status.success() {
            bail!("clang failed compiling '{}' to bitcode", src.display());
        }
        bc_files.push(bc);
    }

    let mut link_cmd = std::process::Command::new("llvm-link");
    link_cmd.arg("-S").arg("-o").arg(output);
    for bc in &bc_files {
        link_cmd.arg(bc);
    }
    let link_status = link_cmd.status().context("failed invoking llvm-link")?;
    if !link_status.success() {
        bail!("llvm-link failed producing '{}'", output.display());
    }
    Ok(output.to_path_buf())
}

/// Verifies that a harness binary exists and has executable permissions.
pub fn verify_harness_executable(harness_path: &Path) -> Result<()> {
    if !harness_path.exists() {
        bail!(
            "harness binary '{}' not found (compile target with clang or use `probare-fuzz audit`)",
            harness_path.display()
        );
    }
    let meta = fs::metadata(harness_path)
        .with_context(|| format!("failed stating harness '{}'", harness_path.display()))?;
    if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
        bail!(
            "harness '{}' is not an executable file (run `chmod +x {}`)",
            harness_path.display(),
            harness_path.display()
        );
    }
    Ok(())
}

/// Checks whether `afl_bin` exists on disk or in `PATH`, returning actionable install
/// instructions when `strict` is `true` and the binary is missing.
pub fn resolve_afl_binary(afl_bin: &str, strict: bool) -> Result<Option<PathBuf>> {
    let direct = Path::new(afl_bin);
    if direct.is_file() {
        return Ok(Some(direct.to_path_buf()));
    }
    if !afl_bin.contains('/') {
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let cand = dir.join(afl_bin);
                if cand.is_file() {
                    return Ok(Some(cand));
                }
            }
        }
    }
    if strict {
        bail!(
            "AFL++ binary '{afl_bin}' not found. Install AFL++ via:\n  \
             Ubuntu/Debian: sudo apt-get install -y afl++\n  \
             Fedora/RHEL:   sudo dnf install -y aflplusplus\n  \
             From source:   git clone https://github.com/AFLplusplus/AFLplusplus && make -C AFLplusplus distrib"
        );
    }
    Ok(None)
}

fn count_crash_files(root: &Path) -> usize {
    let mut count = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let dname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if dname != "queue" && dname != "native_inputs" {
                    stack.push(p);
                }
            } else if p
                .parent()
                .and_then(|par| par.file_name())
                .and_then(|n| n.to_str())
                == Some("crashes")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n != "README.txt" && !n.ends_with(".txt") && !n.ends_with(".json"))
                    .unwrap_or(false)
            {
                count += 1;
            }
        }
    }
    count
}

async fn run_afl_parallel_campaign(
    afl_bin: &Path,
    config: &FuzzConfig,
    seeds_dir: &Path,
    afl_out: &Path,
    sock_path: Option<&Path>,
) -> Result<()> {
    let cores = config.fuzz_cores.max(1);
    let mut children = Vec::with_capacity(cores);

    for idx in 0..cores {
        let mut cmd = Command::new(afl_bin);
        cmd.arg("-i")
            .arg(seeds_dir)
            .arg("-o")
            .arg(afl_out)
            .arg("-m")
            .arg("none")
            .arg("-V")
            .arg(config.fuzz_time_secs.to_string());
        if cores > 1 {
            if idx == 0 {
                cmd.arg("-M").arg("probare_main");
            } else {
                cmd.arg("-S").arg(format!("probare_sub_{idx}"));
            }
        }
        cmd.arg("--").arg(&config.harness_binary).arg("@@");

        if Path::new(&config.mutator_path).is_file() {
            cmd.env("AFL_CUSTOM_MUTATOR_LIBRARY", &config.mutator_path);
        }
        if let Some(sp) = sock_path {
            cmd.env("PROBARE_FUZZ_SOCKET", sp);
        }
        cmd.env("AFL_CUSTOM_MUTATOR_ONLY", "0")
            .env("AFL_NO_UI", "1")
            .env("AFL_SKIP_CPUFREQ", "1")
            .env("AFL_I_DONT_CARE_ABOUT_MISSING_CRASHES", "1")
            .env(
                "ASAN_OPTIONS",
                "abort_on_error=1:disable_coredump=1:detect_leaks=0:symbolize=0",
            )
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let child = cmd.spawn().context("failed spawning afl-fuzz process")?;
        children.push(child);
    }

    let stats_path = if cores > 1 {
        afl_out.join("probare_main").join("fuzzer_stats")
    } else {
        afl_out.join("default").join("fuzzer_stats")
    };

    let deadline = Instant::now() + Duration::from_secs(config.fuzz_time_secs.saturating_add(10));
    let mut monitor = tokio::time::interval(Duration::from_secs(30));
    monitor.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        if Instant::now() >= deadline {
            break;
        }
        let mut all_done = true;
        for child in &mut children {
            if let Ok(None) = child.try_wait() {
                all_done = false;
            }
        }
        if all_done {
            break;
        }

        tokio::select! {
            _ = monitor.tick() => {
                if let Ok(stats) = fs::read_to_string(&stats_path) {
                    let execs = stats
                        .lines()
                        .find(|l| l.starts_with("execs_done"))
                        .unwrap_or("execs_done: ?");
                    let saved = stats
                        .lines()
                        .find(|l| l.starts_with("saved_crashes"))
                        .unwrap_or("saved_crashes: 0");
                    tracing::info!(%execs, %saved, "AFL++ fuzzer_stats progress");
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
    }

    for mut child in children {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                tracing::warn!(
                    ?status,
                    "afl-fuzz exited non-zero; continuing with collected crashes"
                );
            }
        } else {
            let _ = child.kill().await;
        }
    }

    Ok(())
}

async fn run_native_directed_campaign(
    harness_binary: &Path,
    seeds: &[FuzzSeed],
    map: &ProbareMap,
    crashes_dir: &Path,
    budget_secs: u64,
) -> Result<usize> {
    fs::create_dir_all(crashes_dir)?;
    let scratch_dir = crashes_dir
        .parent()
        .unwrap_or(crashes_dir)
        .join("native_inputs");
    fs::create_dir_all(&scratch_dir)?;

    let mut corpus: Vec<Vec<u8>> = seeds
        .iter()
        .filter_map(|s| hex::decode(&s.input_hex).ok())
        .collect();

    // Synthesize extra SMT witnesses for refuted & unknown blocks
    for (i, blk) in map
        .blocks
        .iter()
        .filter(|b| matches!(b.verdict, VerdictStatus::Refuted | VerdictStatus::Unknown))
        .enumerate()
    {
        if let Some(ref smt) = blk.path_constraint {
            for salt in 0..=3u32 {
                if let Ok(Some((b, _))) =
                    solve_smt_to_seed(smt, map, (i as u32) * 4 + salt, Duration::from_secs(3)).await
                {
                    corpus.push(b);
                }
            }
        }
    }

    if corpus.is_empty() {
        corpus.push(vec![0x01; 32]);
    }

    let deadline = Instant::now() + Duration::from_secs(budget_secs.max(1));
    let mut last_log = Instant::now();
    let mut rng: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut crash_count = 0usize;
    let mut seen_crash_sigs = std::collections::HashSet::new();
    let mut iter: usize = 0;

    while Instant::now() < deadline {
        if last_log.elapsed() >= Duration::from_secs(30) {
            tracing::info!(iter, crash_count, "native SMT-directed fuzzer progress");
            last_log = Instant::now();
        }

        let candidate = if iter < corpus.len() {
            corpus[iter].clone()
        } else {
            let base = &corpus[iter % corpus.len()];
            let mut mutated = base.clone();
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let edits = 1 + ((rng >> 56) as usize % 4);
            for _ in 0..edits {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                let pos = (rng as usize) % mutated.len().max(1);
                let mode = (rng >> 32) & 0x7;
                if pos < mutated.len() {
                    mutated[pos] = match mode {
                        0 => 0x00,
                        1 => 0xFF,
                        2 => 0x08,
                        3 => 0x04,
                        4 => mutated[pos].wrapping_add(1),
                        5 => mutated[pos].wrapping_sub(1),
                        _ => (rng >> 40) as u8,
                    };
                }
            }
            mutated
        };
        iter += 1;

        let input_file = scratch_dir.join("cur_input.bin");
        fs::write(&input_file, &candidate)?;

        let mut cmd = Command::new(harness_binary);
        cmd.arg(&input_file)
            .env(
                "ASAN_OPTIONS",
                "abort_on_error=0:disable_coredump=1:detect_leaks=0:allocator_may_return_null=1",
            )
            .env("UBSAN_OPTIONS", "halt_on_error=1:abort_on_error=0")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let run_res = tokio::time::timeout(Duration::from_secs(2), cmd.output()).await;

        if let Ok(Ok(out)) = run_res {
            if !out.status.success() {
                if out.status.code() == Some(137) {
                    tracing::warn!(
                        "child harness terminated with SIGKILL/OOM; throttling iteration"
                    );
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
                let stderr_s = String::from_utf8_lossy(&out.stderr);
                let sig_line = stderr_s
                    .lines()
                    .find(|l| l.contains("SUMMARY:") || l.contains("PROBARE_INVARIANT_VIOLATION"))
                    .or_else(|| stderr_s.lines().find(|l| l.contains("runtime error:")))
                    .unwrap_or("sanitizer_or_signal_crash")
                    .to_string();
                if seen_crash_sigs.insert(sig_line) {
                    let crash_path =
                        crashes_dir.join(format!("id_{crash_count:06}_iter_{iter}.bin"));
                    fs::write(&crash_path, &candidate)?;
                    crash_count += 1;
                }
            }
        }

        if crash_count >= 8 || (iter >= corpus.len() + 256 && crash_count >= 2) {
            break;
        }
    }

    let _ = fs::remove_dir_all(&scratch_dir);
    Ok(crash_count)
}

fn write_run_summary_md(
    config: &FuzzConfig,
    report: &FuzzSessionReport,
    triaged: &[TriageResult],
    out_dir: &Path,
) -> Result<PathBuf> {
    let verdict_label = match report.exit_code {
        EXIT_PROVED => "PROVED",
        EXIT_REFUTED => "REFUTED",
        _ => "UNKNOWN",
    };
    let mut md = String::new();
    let _ = writeln!(md, "# Probare-Fuzz Session Summary\n");
    let _ = writeln!(md, "- **Target:** `{}`", config.target_ll);
    let _ = writeln!(md, "- **Function:** `{}()`", config.func_name);
    let _ = writeln!(
        md,
        "- **Verdict:** **`{verdict_label}`** (exit `{}`)",
        report.exit_code
    );
    let _ = writeln!(md, "- **Engine:** `{}`", report.engine);
    let _ = writeln!(
        md,
        "- **CFG Blocks:** `{}` total (`{}` PROVED/pruned, `{}` UNKNOWN, `{}` REFUTED)",
        report.total_blocks, report.pruned_blocks, report.unknown_blocks, report.refuted_blocks
    );
    let _ = writeln!(md, "- **Seeds Synthesized:** `{}`", report.seeds_count);
    let _ = writeln!(
        md,
        "- **Confirmed Crashes:** `{}` / `{}` raw\n",
        report.confirmed_crashes, report.crashes_found
    );

    if !triaged.is_empty() {
        md.push_str("## Triaged Findings\n\n");
        md.push_str("| Crash | Confirmed | Bug | Line | Exploit PoC | `.pch` Certificate |\n");
        md.push_str("|---|---|---|---|---|---|\n");
        for t in triaged {
            let _ = writeln!(
                md,
                "| `{}` | `{}` | `{}` | `{}` | `{}` | `{}` |",
                t.crash_file,
                t.confirmed,
                t.bug_type.as_deref().unwrap_or("-"),
                t.line.map(|l| l.to_string()).unwrap_or_else(|| "-".into()),
                t.exploit_c.as_deref().unwrap_or("-"),
                t.pch_path.as_deref().unwrap_or("-"),
            );
        }
    }

    let summary_path = out_dir.join("summary.md");
    fs::write(&summary_path, md)?;
    Ok(summary_path)
}

/// Runs the full 9-phase directed hybrid fuzzing session (`map` -> `seeds` -> `daemon` -> `fuzzer` -> `triage`).
pub async fn run_fuzz_session(config: &FuzzConfig) -> Result<FuzzSessionReport> {
    let (report, _) = run_fuzz_session_internal(config).await?;
    Ok(report)
}

async fn run_fuzz_session_internal(
    config: &FuzzConfig,
) -> Result<(FuzzSessionReport, Vec<TriageResult>)> {
    let harness_path = Path::new(&config.harness_binary);
    verify_harness_executable(harness_path)?;

    let out_dir = Path::new(&config.output_dir);
    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create '{}'", out_dir.display()))?;

    // Phase 1: Dual-solver basic-block map
    let mut map = build_map_with_includes(
        &config.target_ll,
        &config.func_name,
        config.k,
        &config.include_dirs,
        Some(out_dir),
    )
    .await?;

    // Short-circuit if 100% of blocks are already dual-solver PROVED!
    let triage_dir = out_dir.join("triage");
    fs::create_dir_all(&triage_dir)?;
    let seeds_dir = out_dir.join("seeds");

    if map.unknown_block_ids.is_empty() && map.refuted_block_ids.is_empty() {
        fs::create_dir_all(&seeds_dir)?;
        fs::write(seeds_dir.join("seeds_manifest.json"), "[]\n")?;
        let ir_source = fs::read_to_string(&map.resolved_ll_path).unwrap_or_default();
        let results_json = serde_json::json!({
            "schema_version": "2.0",
            "target": config.target_ll,
            "function": config.func_name,
            "verdict": "PROVED",
            "k_bound": map.k_bound,
        })
        .to_string();
        let pch_path = triage_dir.join(format!("pch_proved_{}.pch", config.func_name));
        let pch_req = FuzzPchRequest {
            target_name: &config.target_ll,
            func_name: &config.func_name,
            verdict: PchVerdict::Proved,
            bug_label: "NONE",
            line: None,
            k_bound: map.k_bound,
            ir_source: &ir_source,
            smt_trace: "; all basic blocks proved safe via dual-solver consensus\n",
            results_json: &results_json,
            exploit_c_source: None,
            signing_key_hint: config.signing_key.as_deref(),
        };
        emit_verdict_pch(&pch_req, &pch_path)?;
        let sarif = emit_triage_sarif(&config.target_ll, &config.func_name, &[]);
        fs::write(triage_dir.join("probare_fuzz.sarif"), sarif)?;

        let report = FuzzSessionReport {
            engine: "dual-solver-static-complete".to_string(),
            total_blocks: map.total_blocks,
            pruned_blocks: map.pruned_block_ids.len(),
            unknown_blocks: 0,
            refuted_blocks: 0,
            seeds_count: 0,
            crashes_dir: out_dir.join("afl_out/crashes").display().to_string(),
            crashes_found: 0,
            confirmed_crashes: 0,
            exit_code: EXIT_PROVED,
        };
        write_run_summary_md(config, &report, &[], out_dir)?;
        return Ok((report, Vec::new()));
    }

    // Phase 2: Synthesize concrete Z3 seeds for UNKNOWN blocks
    let seeds = synthesize_seeds_mut(&mut map, &seeds_dir).await?;
    fs::write(
        out_dir.join("probare_map.json"),
        serde_json::to_string_pretty(&map)?,
    )?;

    // Also pre-seed any statically REFUTED block witnesses directly into crashes/ so static
    // counterexamples are always replayed, minimized, and weaponized alongside fuzz crashes!
    let afl_out = out_dir.join("afl_out");
    let crashes_dir = afl_out.join("crashes");
    fs::create_dir_all(&crashes_dir)?;

    for blk in &map.blocks {
        if blk.verdict == VerdictStatus::Refuted {
            if let Some(ref smt) = blk.path_constraint {
                if let Ok(Some((witness, _))) =
                    solve_smt_to_seed(smt, &map, blk.block_id, Duration::from_secs(5)).await
                {
                    let static_crash =
                        crashes_dir.join(format!("static_refuted_blk_{:04}.bin", blk.block_id));
                    fs::write(static_crash, witness)?;
                }
            }
        }
    }

    // Phase 3: Start Unix-socket Probare IPC daemon (graceful fallback if bind fails)
    let sock_path = std::env::temp_dir().join(format!(
        "pf_{}_{}.sock",
        std::process::id(),
        config.func_name
    ));
    let daemon_opt = match spawn_fuzz_daemon(&sock_path, map.clone(), seeds.clone()) {
        Ok(d) => Some(d),
        Err(e) => {
            tracing::warn!(error = %e, "Unix socket bind failed; continuing in no-daemon seed-only mode");
            None
        }
    };

    // Phase 4-7: Spawn AFL++ (or fall back to native directed engine when default afl-fuzz is absent)
    let afl_resolved = resolve_afl_binary(&config.afl_path, config.explicit_afl)?;
    let (engine, crashes_found) = if let Some(afl_bin) = afl_resolved {
        run_afl_parallel_campaign(
            &afl_bin,
            config,
            &seeds_dir,
            &afl_out,
            daemon_opt.as_ref().map(|_| sock_path.as_path()),
        )
        .await?;
        let c = count_crash_files(&afl_out);
        ("afl++".to_string(), c)
    } else {
        tracing::warn!(
            "afl-fuzz not found in PATH (install via `apt install afl++` or `dnf install aflplusplus`); running Probare native SMT-directed campaign"
        );
        let c = run_native_directed_campaign(
            harness_path,
            &seeds,
            &map,
            &crashes_dir,
            config.fuzz_time_secs,
        )
        .await?;
        (
            "probare-native-directed".to_string(),
            count_crash_files(&afl_out).max(c),
        )
    };

    if let Some(daemon) = daemon_opt {
        daemon.stop().await;
    }

    // Phase 8: Triage collected crashes
    let triaged = triage_crashes_with_harness(
        &afl_out,
        &config.target_ll,
        &config.func_name,
        config.k,
        Some(harness_path),
        &config.include_dirs,
        &triage_dir,
    )
    .await?;
    let confirmed_crashes = triaged.iter().filter(|r| r.confirmed).count();

    let exit_code = if confirmed_crashes > 0 {
        EXIT_REFUTED
    } else if map.unknown_block_ids.is_empty() && map.refuted_block_ids.is_empty() {
        EXIT_PROVED
    } else {
        // Emit an UNKNOWN .pch certificate recording bounded exploration status
        let ir_source = fs::read_to_string(&map.resolved_ll_path).unwrap_or_default();
        let results_json = serde_json::json!({
            "schema_version": "2.0",
            "target": config.target_ll,
            "function": config.func_name,
            "verdict": "UNKNOWN",
            "k_bound": map.k_bound,
            "unknown_blocks": map.unknown_block_ids.len(),
        })
        .to_string();
        let pch_path = triage_dir.join(format!("pch_unknown_{}.pch", config.func_name));
        let pch_req = FuzzPchRequest {
            target_name: &config.target_ll,
            func_name: &config.func_name,
            verdict: PchVerdict::Unknown,
            bug_label: "NONE",
            line: None,
            k_bound: map.k_bound,
            ir_source: &ir_source,
            smt_trace: "; unknown blocks explored without confirmed crash\n",
            results_json: &results_json,
            exploit_c_source: None,
            signing_key_hint: config.signing_key.as_deref(),
        };
        emit_verdict_pch(&pch_req, &pch_path)?;
        EXIT_UNKNOWN
    };

    let report = FuzzSessionReport {
        engine,
        total_blocks: map.total_blocks,
        pruned_blocks: map.pruned_block_ids.len(),
        unknown_blocks: map.unknown_block_ids.len(),
        refuted_blocks: map.refuted_block_ids.len(),
        seeds_count: seeds.len(),
        crashes_dir: crashes_dir.display().to_string(),
        crashes_found,
        confirmed_crashes,
        exit_code,
    };

    // Phase 9: Write human-readable summary.md
    write_run_summary_md(config, &report, &triaged, out_dir)?;

    Ok((report, triaged))
}

fn detect_zephyr_virtio_layout(target_c: &Path) -> Option<(PathBuf, Vec<PathBuf>, Vec<PathBuf>)> {
    let path_str = target_c.to_string_lossy();
    if !path_str.ends_with("drivers/virtio/virtio_common.c") {
        return None;
    }
    let virtio_dir = target_c.parent()?;
    let zephyr_root = virtio_dir.parent()?.parent()?;
    let repo_root = zephyr_root.parent()?.parent()?;

    let custom_harness = repo_root.join("targets/virtio/fuzz_harness.c");
    let virtqueue_c = virtio_dir.join("virtqueue.c");
    let shim_inc = repo_root.join("targets/virtio/shim_include");
    let zephyr_inc = zephyr_root.join("include");

    if custom_harness.is_file() && virtqueue_c.is_file() && shim_inc.is_dir() {
        return Some((
            custom_harness,
            vec![virtqueue_c],
            vec![shim_inc, zephyr_inc, virtio_dir.to_path_buf()],
        ));
    }
    None
}

/// Executes one-command `probare-fuzz audit`: compiles C target to LLVM IR, auto-generates
/// and compiles the sanitizer harness, runs dual-solver mapping + seed synthesis + directed
/// fuzzing + crash triage + `exploit.c` + `.pch` v2 + SARIF 2.1.0.
pub async fn audit_target_c(base_cfg: &FuzzConfig, target_c: &Path) -> Result<AuditOutcome> {
    if !target_c.is_file() {
        bail!("audit C target '{}' does not exist", target_c.display());
    }
    let out_dir = PathBuf::from(&base_cfg.output_dir);
    fs::create_dir_all(&out_dir)?;

    let mut cfg = base_cfg.clone();
    cfg.target_ll = target_c.display().to_string();

    let harness_bin = out_dir.join(format!("fuzz_harness_{}", cfg.func_name));

    if let Some((zephyr_harness, extra_srcs, auto_incs)) = detect_zephyr_virtio_layout(target_c) {
        for inc in auto_incs {
            if !cfg.include_dirs.contains(&inc) {
                cfg.include_dirs.push(inc);
            }
        }
        compile_c_harness(
            target_c,
            &zephyr_harness,
            &extra_srcs,
            &cfg.include_dirs,
            cfg.asan,
            &harness_bin,
        )?;
    } else {
        let ll_path = ensure_ll_file(target_c, &cfg.include_dirs, Some(&out_dir))?;
        let gen = generate_c_harness(&ll_path, &cfg.func_name, 4096, Some(&out_dir))?;
        compile_c_harness(
            target_c,
            &gen.harness_c_path,
            &[],
            &cfg.include_dirs,
            cfg.asan,
            &harness_bin,
        )?;
    }

    cfg.harness_binary = harness_bin.display().to_string();

    let (session, triage) = run_fuzz_session_internal(&cfg).await?;
    let triage_dir = out_dir.join("triage");
    let mut pch_files = Vec::new();
    if let Ok(entries) = fs::read_dir(&triage_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("pch") {
                pch_files.push(p.display().to_string());
            }
        }
    }
    pch_files.sort();

    Ok(AuditOutcome {
        session,
        triage,
        pch_files,
        sarif_path: triage_dir.join("probare_fuzz.sarif").display().to_string(),
        summary_path: out_dir.join("summary.md").display().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_link_subsystem_merges_cross_file_bitcode() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let a_c = dir.path().join("mod_a.c");
        let b_c = dir.path().join("mod_b.c");
        let out_ll = dir.path().join("linked.ll");
        fs::write(&a_c, "int helper_fn(int x) { return x + 1; }\n")?;
        fs::write(
            &b_c,
            "extern int helper_fn(int x);\nint caller_fn(int y) { return helper_fn(y); }\n",
        )?;
        let res = link_subsystem(&[a_c, b_c], &out_ll)?;
        assert!(res.is_file());
        let ir = fs::read_to_string(&res)?;
        assert!(ir.contains("@helper_fn"));
        assert!(ir.contains("@caller_fn"));
        Ok(())
    }
}
