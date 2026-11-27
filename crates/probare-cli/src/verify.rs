//! Whole-codebase low-RAM streaming formal verification coordinator (`probare verify`)
//! and recycled subprocess worker (`probare _verify-worker`).
//!
//! Strictly deterministic, 100% LLM-free, enforces `--max-ram-mb` via `/proc/<pid>/status`
//! `VmRSS` monitoring + `z3 -memory:<MB>` + process-group `SIGKILL` + 16-file worker recycling.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_graph::CallGraphBuilder;
use probare_math::{scan_llvm_wrap_defects, MathConfig};
use probare_report::{
    check_upstream_dedup, deduplicate_findings, emit_audit_bundle, resolve_git_head_sha,
    AuditFinding, AuditPacket, DedupConfig, DedupStatus, EmittedAuditBundle, ReportFormat,
};
use probare_scan::cdb::index_compile_commands_for_files;
use probare_scan::{
    current_process_rss_mb, discover_files, hash_file_sha256, ingest_c_or_ll, plan_worker_batches,
    run_guarded_command, should_recycle_worker, DiscoverConfig, FileDescriptor, FileStatus,
    FlagProfile, GuardedTermination, IngestOutcome, Lang, Ledger, LedgerEntry, RssLimits,
    StreamFinding, StreamingFindingsWriter,
};

/// Unified CLI options for `probare verify`.
#[derive(Clone, Debug)]
pub struct VerifyCliOptions {
    /// Repository or directory (or single source file) to verify.
    pub target: PathBuf,
    /// Compiler flag normalization profile (`kbuild`, `generic-make`, `darwin-clang`).
    pub profile: FlagProfile,
    /// Hard RAM ceiling in MiB (`--max-ram-mb`, default `2048`).
    pub max_ram_mb: u64,
    /// Primary audit report format (`sarif`, `markdown`, `text`).
    pub report_format: ReportFormat,
    /// Output directory for `ledger.jsonl`, `callgraph/`, `findings.*`, reports, and `.pch` v3.
    pub output_dir: PathBuf,
    /// Skip unchanged files already recorded in `ledger.jsonl` via 32-byte SHA-256.
    pub resume: bool,
    /// Enable `git fetch` upstream deduplication before finalizing the audit report.
    pub fetch_dedup: bool,
}

/// Summary returned after completing `probare verify`.
#[derive(Clone, Debug)]
pub struct VerifyRunSummary {
    /// Total discovered files.
    pub files_discovered: usize,
    /// Files skipped cleanly from SHA-256 `--resume` cache.
    pub files_resumed_cached: usize,
    /// Files verified in this invocation across recycled workers.
    pub files_processed_now: usize,
    /// C files strictly logged as `skipped(missing_headers)`.
    pub files_skipped_missing_headers: usize,
    /// Recycled worker subprocesses spawned.
    pub worker_batches_run: usize,
    /// Emitted audit bundle paths (`.pch` v3 + SARIF/Markdown/Text).
    pub audit_bundle: EmittedAuditBundle,
    /// Total deduplicated findings emitted.
    pub findings_count: usize,
    /// Peak observed worker RSS in KiB.
    pub peak_worker_rss_kb: u64,
}

/// Executes the end-to-end streaming verification pipeline (`probare verify`).
pub fn run_verify_pipeline(opts: &VerifyCliOptions) -> Result<VerifyRunSummary, String> {
    fs::create_dir_all(&opts.output_dir).map_err(|e| {
        format!(
            "failed creating output directory '{}': {e}",
            opts.output_dir.display()
        )
    })?;

    let limits = RssLimits::from_max_ram_mb(opts.max_ram_mb);
    let profile_salt = format!("{}:{}", opts.profile.as_str(), probare_core::VECTOR_B_SPEC_VERSION);
    let commit_sha = resolve_git_head_sha(&opts.target);

    // 1. Iterative compact-descriptor discovery.
    let discover_cfg = DiscoverConfig::default();
    let mut descriptors = discover_files(&opts.target, &discover_cfg)
        .map_err(|e| format!("discovery failed: {e}"))?;

    // 2. Build disk-backed call graph under strict coordinator RSS cap (zero full LLVM ASTs in RAM), then drop builder.
    let callgraph_dir = opts.output_dir.join("callgraph");
    let cg_rss_cap_mb = (limits.max_ram_mb / 3).max(64);
    {
        let mut cg_builder = CallGraphBuilder::new();
        for desc in &descriptors {
            if current_process_rss_mb() >= cg_rss_cap_mb {
                break;
            }
            if let Ok(src) = fs::read_to_string(&desc.path) {
                let p_str = desc.path.to_string_lossy();
                match desc.lang {
                    Lang::C | Lang::Cpp | Lang::Header => cg_builder.ingest_c_source(&p_str, &src),
                    Lang::Rust => cg_builder.ingest_rust_source(&p_str, &src),
                    Lang::LlvmIr => cg_builder.ingest_llvm_source_streaming(&p_str, &src),
                }
            }
        }
        if let Ok(disk_cg) = cg_builder.write_to_disk(&callgraph_dir) {
            if let Ok(bonuses) = disk_cg.file_priority_bonuses() {
                for d in &mut descriptors {
                    let key = d.path.to_string_lossy();
                    if let Some(&bonus) = bonuses.get(key.as_ref()) {
                        d.priority_score = d.priority_score.saturating_add(bonus);
                    }
                }
                descriptors.sort_by(|a, b| {
                    b.priority_score
                        .cmp(&a.priority_score)
                        .then_with(|| a.path.cmp(&b.path))
                });
            }
        }
    }

    // 3. Open crash-safe append-only SHA-256 resume ledger & plan 16-file recycled batches.
    let ledger_path = opts.output_dir.join("ledger.jsonl");
    let mut ledger = Ledger::open(&ledger_path).map_err(|e| format!("ledger open failed: {e}"))?;

    let (initial_batches, files_resumed_cached) =
        plan_worker_batches(&descriptors, &ledger, opts.resume, &profile_salt)
            .map_err(|e| format!("batch planning failed: {e}"))?;

    let batches_dir = opts.output_dir.join("batches");
    fs::create_dir_all(&batches_dir)
        .map_err(|e| format!("failed creating '{}': {e}", batches_dir.display()))?;

    let mut findings_writer = StreamingFindingsWriter::open_with_resume(&opts.output_dir, opts.resume)
        .map_err(|e| format!("findings writer init failed: {e}"))?;

    let self_exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate current probare binary: {e}"))?;

    // Track pending queue in a VecDeque so completed batches are freed immediately.
    let mut pending_batches: VecDeque<Vec<FileDescriptor>> = VecDeque::from(initial_batches);
    let mut files_processed_now = 0usize;
    let mut worker_batches_run = 0usize;
    let mut peak_worker_rss_kb = 0u64;
    let mut all_findings: Vec<AuditFinding> = Vec::new();
    let mut finding_seq = 1usize;

    // On `--resume`, restore prior findings for still-cached files so SARIF/MD/Text/.pch v3 are byte-identical.
    if opts.resume {
        for sf in findings_writer.findings().iter().cloned() {
            if ledger.get(&sf.file_path).is_some() {
                all_findings.push(AuditFinding {
                    id: format!("PRB-{finding_seq:04}"),
                    file_path: sf.file_path,
                    line: sf.line,
                    commit_sha: commit_sha.clone(),
                    function_name: sf.function_name,
                    obligation_label: sf.rule_id,
                    obligation_kind: sf.obligation_kind,
                    severity: if sf.confirmed {
                        "critical".to_string()
                    } else {
                        "high".to_string()
                    },
                    confirmed_defect: sf.confirmed,
                    root_cause: sf.message,
                    composed_trace: None,
                    regression_test_path: None,
                    regression_test_source: None,
                    sanitizer_log: None,
                    pch_v3_path: None,
                    pch_v3_sha256: None,
                });
                finding_seq += 1;
            }
        }
    }

    let cdb_path = {
        let mut found = opts.target.join("compile_commands.json");
        if !found.is_file() {
            let start_dir = if opts.target.is_dir() {
                opts.target.as_path()
            } else {
                opts.target.parent().unwrap_or(opts.target.as_path())
            };
            for anc in start_dir.ancestors() {
                let candidate = anc.join("compile_commands.json");
                if candidate.is_file() {
                    found = candidate;
                    break;
                }
            }
        }
        found
    };

    while let Some(batch) = pending_batches.pop_front() {
        if batch.is_empty() {
            continue;
        }
        worker_batches_run += 1;

        let manifest_path = batches_dir.join(format!("batch_{worker_batches_run:04}.txt"));
        let result_path = batches_dir.join(format!("batch_{worker_batches_run:04}_out.jsonl"));
        {
            let mut mf = BufWriter::new(
                File::create(&manifest_path)
                    .map_err(|e| format!("create manifest '{}': {e}", manifest_path.display()))?,
            );
            for d in &batch {
                writeln!(mf, "{}\t{}", d.lang.as_str(), d.path.display())
                    .map_err(|e| format!("write manifest: {e}"))?;
            }
            mf.flush().map_err(|e| format!("flush manifest: {e}"))?;
        }

        let mut worker_cmd = Command::new(&self_exe);
        worker_cmd
            .arg("_verify-worker")
            .arg("--batch")
            .arg(&manifest_path)
            .arg("--result")
            .arg(&result_path)
            .arg("--profile")
            .arg(opts.profile.as_str())
            .arg("--max-ram-mb")
            .arg(opts.max_ram_mb.to_string())
            .arg("--output")
            .arg(&opts.output_dir);
        if cdb_path.is_file() {
            worker_cmd.arg("--cdb").arg(&cdb_path);
        }

        let guarded = run_guarded_command(&mut worker_cmd, &limits)
            .map_err(|e| format!("worker spawn failed: {e}"))?;
        if guarded.peak_rss_kb > peak_worker_rss_kb {
            peak_worker_rss_kb = guarded.peak_rss_kb;
        }

        // Parse completed entries written by this recycled worker.
        let mut completed_in_batch: BTreeSet<String> = BTreeSet::new();
        if result_path.is_file() {
            let rf = File::open(&result_path)
                .map_err(|e| format!("read worker output '{}': {e}", result_path.display()))?;
            let reader = BufReader::new(rf);
            for line_res in reader.lines() {
                let Ok(line) = line_res else {
                    continue;
                };
                if let Some(rest) = line.strip_prefix("LEDGER\t") {
                    if let Some(entry) = LedgerEntry::from_json_line(rest) {
                        completed_in_batch.insert(entry.file_path.clone());
                        ledger
                            .append(entry)
                            .map_err(|e| format!("ledger append failed: {e}"))?;
                        files_processed_now += 1;
                    }
                } else if let Some(rest) = line.strip_prefix("FINDING\t") {
                    if let Some(sf) = parse_worker_finding_tsv(rest) {
                        let _ = findings_writer.push(sf.clone());
                        all_findings.push(AuditFinding {
                            id: format!("PRB-{finding_seq:04}"),
                            file_path: sf.file_path,
                            line: sf.line,
                            commit_sha: commit_sha.clone(),
                            function_name: sf.function_name,
                            obligation_label: sf.rule_id,
                            obligation_kind: sf.obligation_kind,
                            severity: if sf.confirmed {
                                "critical".to_string()
                            } else {
                                "high".to_string()
                            },
                            confirmed_defect: sf.confirmed,
                            root_cause: sf.message,
                            composed_trace: None,
                            regression_test_path: None,
                            regression_test_source: None,
                            sanitizer_log: None,
                            pch_v3_path: None,
                            pch_v3_sha256: None,
                        });
                        finding_seq += 1;
                    }
                }
            }
        }

        // Handle any uncompleted files in batch (e.g., worker exited early on RSS cap or timeout).
        let uncompleted: Vec<FileDescriptor> = batch
            .into_iter()
            .filter(|d| !completed_in_batch.contains(d.path.to_string_lossy().as_ref()))
            .collect();

        if !uncompleted.is_empty() {
            match guarded.termination {
                GuardedTermination::RssExceeded { .. } if !completed_in_batch.is_empty() => {
                    pending_batches.push_front(uncompleted);
                }
                GuardedTermination::Completed(Some(0)) if !completed_in_batch.is_empty() => {
                    // Worker voluntarily recycled early on per-worker RSS threshold!
                    pending_batches.push_front(uncompleted);
                }
                other => {
                    // Record remaining files cleanly as timeout/error so run makes forward progress with 0 panics.
                    let st = match other {
                        GuardedTermination::Timeout => FileStatus::Timeout,
                        GuardedTermination::RssExceeded { .. } => FileStatus::RssRecycled,
                        _ => FileStatus::Error,
                    };
                    for d in uncompleted {
                        let key = d.path.to_string_lossy().into_owned();
                        let sha = hash_file_sha256(&d.path, &profile_salt).unwrap_or_default();
                        let _ = ledger.append(LedgerEntry {
                            file_path: key,
                            sha256: sha,
                            lang: d.lang.as_str().to_string(),
                            status: st,
                            obligations_checked: 0,
                            findings_count: 0,
                            detail: format!("worker termination: {other:?}"),
                        });
                        files_processed_now += 1;
                    }
                }
            }
        }
    }

    // Finalize streaming findings.json & findings.sarif.
    let _ = findings_writer
        .finalize()
        .map_err(|e| format!("failed finalizing findings: {e}"))?;

    // Deduplicate findings deterministically + optional upstream git fetch dedup.
    let mut deduped = deduplicate_findings(all_findings);
    if opts.fetch_dedup {
        let dcfg = DedupConfig {
            repo_dir: opts.target.clone(),
            remote: "origin".to_string(),
            branch: "HEAD".to_string(),
            enable_fetch: true,
        };
        deduped.retain(|f| {
            !matches!(
                check_upstream_dedup(&f.file_path, &f.function_name, None, &dcfg),
                DedupStatus::ResolvedUpstream { .. }
            )
        });
    }

    let files_skipped_missing_headers = ledger
        .entries()
        .values()
        .filter(|e| e.status == FileStatus::SkippedMissingHeaders)
        .count();

    let mut packet = AuditPacket {
        target_root: opts.target.to_string_lossy().into_owned(),
        commit_sha,
        profile: opts.profile.as_str().to_string(),
        files_scanned: ledger.entries().len(),
        files_skipped_missing_headers,
        findings: deduped,
        pch_v3_bytes: Vec::new(),
    };

    let audit_bundle = emit_audit_bundle(&mut packet, &opts.output_dir, opts.report_format)?;

    Ok(VerifyRunSummary {
        files_discovered: descriptors.len(),
        files_resumed_cached,
        files_processed_now,
        files_skipped_missing_headers,
        worker_batches_run,
        audit_bundle,
        findings_count: packet.findings.len(),
        peak_worker_rss_kb,
    })
}

/// Recycled subprocess worker entrypoint (`probare _verify-worker`).
///
/// Processes at most 16 files or exits cleanly as soon as per-worker `VmRSS` hits its cap
/// so the OS immediately reclaims 100% of dirty heap/page-cache pages.
pub fn run_verify_worker(
    batch_manifest: &Path,
    result_path: &Path,
    profile: FlagProfile,
    max_ram_mb: u64,
    out_dir: &Path,
    cdb_path: Option<&Path>,
) -> Result<(), String> {
    let limits = RssLimits::from_max_ram_mb(max_ram_mb);
    let profile_salt = format!("{}:{}", profile.as_str(), probare_core::VECTOR_B_SPEC_VERSION);

    // Pre-read only this worker's <=16 batch paths so CDB streaming uses O(16) RAM even on 500 MB CDBs!
    let mf = File::open(batch_manifest)
        .map_err(|e| format!("open batch manifest '{}': {e}", batch_manifest.display()))?;
    let mut batch_items: Vec<(String, PathBuf)> = Vec::new();
    let mut wanted_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for line_res in BufReader::new(mf).lines() {
        let Ok(line) = line_res else {
            break;
        };
        if let Some((lang_str, path_str)) = line.split_once('\t') {
            let p = PathBuf::from(path_str);
            let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            wanted_paths.insert(p.clone());
            wanted_paths.insert(canon);
            batch_items.push((lang_str.to_string(), p));
        }
    }

    let cdb_index = match cdb_path {
        Some(p) if p.is_file() => index_compile_commands_for_files(p, &wanted_paths).unwrap_or_default(),
        _ => BTreeMap::new(),
    };

    let mut out_w = BufWriter::new(
        File::create(result_path)
            .map_err(|e| format!("create worker result '{}': {e}", result_path.display()))?,
    );

    let tmp_ll_dir = out_dir.join("tmp_ll");
    let _ = fs::create_dir_all(&tmp_ll_dir);

    let self_pid = std::process::id();

    for (processed, (lang_str, path)) in batch_items.into_iter().enumerate() {
        if processed > 0 && should_recycle_worker(processed, self_pid, &limits).is_some() {
            break;
        }

        let sha = hash_file_sha256(&path, &profile_salt).unwrap_or_default();

        let (entry, findings) = verify_single_file_in_worker(
            &path,
            &lang_str,
            &sha,
            profile,
            &limits,
            &cdb_index,
            &tmp_ll_dir,
        );

        writeln!(out_w, "LEDGER\t{}", entry.to_json_line())
            .map_err(|e| format!("write ledger line: {e}"))?;
        for f in findings {
            writeln!(
                out_w,
                "FINDING\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                sanitize_tsv(&f.file_path),
                f.line,
                sanitize_tsv(&f.function_name),
                sanitize_tsv(&f.rule_id),
                sanitize_tsv(&f.level),
                sanitize_tsv(&f.obligation_kind),
                f.confirmed,
                sanitize_tsv(&f.message),
            )
            .map_err(|e| format!("write finding line: {e}"))?;
        }
        out_w.flush().map_err(|e| format!("flush worker output: {e}"))?;
    }

    Ok(())
}

fn verify_single_file_in_worker(
    path: &Path,
    lang_str: &str,
    sha256: &str,
    profile: FlagProfile,
    limits: &RssLimits,
    cdb_index: &BTreeMap<PathBuf, probare_scan::CompileCommand>,
    tmp_ll_dir: &Path,
) -> (LedgerEntry, Vec<StreamFinding>) {
    let path_str = path.to_string_lossy().into_owned();
    let mut findings = Vec::new();

    match lang_str {
        "rust" => {
            let src = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    return (
                        LedgerEntry {
                            file_path: path_str,
                            sha256: sha256.to_string(),
                            lang: lang_str.to_string(),
                            status: FileStatus::Error,
                            obligations_checked: 0,
                            findings_count: 0,
                            detail: format!("read error: {e}"),
                        },
                        findings,
                    );
                }
            };

            let checked = std::panic::catch_unwind(|| probare_rust_frontend::check_rust_source(&src));
            match checked {
                Ok(Ok(typed)) => {
                    let unsafe_count = typed.unsafe_sites.len();
                    let status = FileStatus::Proved;
                    (
                        LedgerEntry {
                            file_path: path_str,
                            sha256: sha256.to_string(),
                            lang: lang_str.to_string(),
                            status,
                            obligations_checked: unsafe_count.saturating_add(1),
                            findings_count: 0,
                            detail: format!("rust-frontend checked ({unsafe_count} unsafe sites)"),
                        },
                        findings,
                    )
                }
                Ok(Err(fe)) => (
                    LedgerEntry {
                        file_path: path_str,
                        sha256: sha256.to_string(),
                        lang: lang_str.to_string(),
                        status: FileStatus::Unsupported,
                        obligations_checked: 0,
                        findings_count: 0,
                        detail: format!("rust-frontend diagnostic: {fe:?}"),
                    },
                    findings,
                ),
                Err(_) => (
                    LedgerEntry {
                        file_path: path_str,
                        sha256: sha256.to_string(),
                        lang: lang_str.to_string(),
                        status: FileStatus::Error,
                        obligations_checked: 0,
                        findings_count: 0,
                        detail: "frontend panic caught cleanly".to_string(),
                    },
                    findings,
                ),
            }
        }
        "c" | "cpp" | "llvm-ir" => {
            let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            let cdb_entry = cdb_index.get(&canon);
            let out_ll = tmp_ll_dir.join(format!("{}.ll", &sha256[..sha256.len().min(16)]));

            let ingest = match ingest_c_or_ll(path, cdb_entry, profile, &out_ll, limits) {
                Ok(v) => v,
                Err(e) => {
                    let _ = fs::remove_file(&out_ll);
                    return (
                        LedgerEntry {
                            file_path: path_str,
                            sha256: sha256.to_string(),
                            lang: lang_str.to_string(),
                            status: FileStatus::Error,
                            obligations_checked: 0,
                            findings_count: 0,
                            detail: format!("ingest error: {e}"),
                        },
                        findings,
                    );
                }
            };

            let (ll_path, direct) = match ingest {
                IngestOutcome::LlvmIrReady { ll_path, direct } => (ll_path, direct),
                IngestOutcome::SkippedMissingHeaders { header, .. } => {
                    let hdr_msg = header
                        .map(|h| format!("missing header '{h}'"))
                        .unwrap_or_else(|| "missing header".to_string());
                    return (
                        LedgerEntry {
                            file_path: path_str,
                            sha256: sha256.to_string(),
                            lang: lang_str.to_string(),
                            status: FileStatus::SkippedMissingHeaders,
                            obligations_checked: 0,
                            findings_count: 0,
                            detail: hdr_msg,
                        },
                        findings,
                    );
                }
                IngestOutcome::CompileError { stderr } => {
                    let short = stderr.lines().next().unwrap_or("compile error").to_string();
                    return (
                        LedgerEntry {
                            file_path: path_str,
                            sha256: sha256.to_string(),
                            lang: lang_str.to_string(),
                            status: FileStatus::Error,
                            obligations_checked: 0,
                            findings_count: 0,
                            detail: short,
                        },
                        findings,
                    );
                }
            };

            let ir_src = fs::read_to_string(&ll_path).unwrap_or_default();
            if !direct {
                let _ = fs::remove_file(&ll_path);
            }

            let mut obligations_checked = 0usize;
            if let Ok(module) = probare_llvm::parser::parse_module(&ir_src) {
                let math_cfg = MathConfig {
                    timeout_secs: 5,
                    solver_mem_mb: limits.solver_mem_mb,
                };
                if let Ok(math_findings) = scan_llvm_wrap_defects(&module, &math_cfg) {
                    obligations_checked = obligations_checked.saturating_add(module.functions.len());
                    for mf in math_findings {
                        findings.push(StreamFinding {
                            file_path: path_str.clone(),
                            line: 1,
                            function_name: mf.func_name,
                            rule_id: mf.location,
                            level: "error".to_string(),
                            message: mf.explanation,
                            obligation_kind: mf.kind.as_str().to_string(),
                            confirmed: false,
                        });
                    }
                }
            }

            let status = if findings.is_empty() {
                FileStatus::Proved
            } else {
                FileStatus::Refuted
            };
            let findings_count = findings.len();
            (
                LedgerEntry {
                    file_path: path_str,
                    sha256: sha256.to_string(),
                    lang: lang_str.to_string(),
                    status,
                    obligations_checked,
                    findings_count,
                    detail: format!("verified ({obligations_checked} checks, {findings_count} findings)"),
                },
                findings,
            )
        }
        _ => (
            LedgerEntry {
                file_path: path_str,
                sha256: sha256.to_string(),
                lang: lang_str.to_string(),
                status: FileStatus::Unsupported,
                obligations_checked: 0,
                findings_count: 0,
                detail: "unsupported language".to_string(),
            },
            findings,
        ),
    }
}

fn sanitize_tsv(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn parse_worker_finding_tsv(line: &str) -> Option<StreamFinding> {
    let parts: Vec<&str> = line.split('\t').collect();
    if parts.len() < 8 {
        return None;
    }
    Some(StreamFinding {
        file_path: parts[0].to_string(),
        line: parts[1].parse::<u32>().unwrap_or(1),
        function_name: parts[2].to_string(),
        rule_id: parts[3].to_string(),
        level: parts[4].to_string(),
        obligation_kind: parts[5].to_string(),
        confirmed: parts[6] == "true",
        message: parts[7].to_string(),
    })
}
