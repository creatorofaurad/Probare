//! The `probare` command-line tool.

#![forbid(unsafe_code)]

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

mod emit;
mod ui;

use emit::{
    collect_smt_queries, llvm_report_json, llvm_report_json_with_meta, llvm_report_to_data,
};

use probare_cli::exit;
use probare_cli::pch::{seal_pch_v2, PchSealOptions};
use probare_core::pch::{PchBugType, PchVerdict};
use probare_verdict::{ErrorReason, Outcome, UnknownReason};

const USAGE: &str = "\
usage: probare <command> [options]

commands:
  verify-ll <file.ll> [--format text|json|sarif] [--unwind-bound <1..=64>]
      Verify an LLVM IR file via bounded dual-solver consensus (Z3 + cvc5)
  audit <file.c> [--output <dir>] [--pch <out.pch>] [--signing-key <file|hex>] [--frontend clang|probare] [--unwind-bound <1..=64>] [-I <dir>] [-D <def>]
      Compile C to LLVM IR, verify via Z3 + cvc5, validate crash reproducers, and optionally seal a .pch v2 certificate

options:
  -h, --help       Print this help message
  -V, --version    Print version information";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
    Sarif,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CFrontend {
    Clang,
    Probare,
}

/// Main entrypoint for the command-line application.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(exit::USAGE);
    }

    match args[0].as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "-V" | "--version" => {
            println!(
                "probare {} (spec {})",
                env!("CARGO_PKG_VERSION"),
                probare_core::SPEC_VERSION
            );
            ExitCode::SUCCESS
        }
        "verify-ll" => run_verify_ll(&args[1..]),
        "audit" => run_audit(&args[1..]),
        other => {
            eprintln!("error: unknown command '{other}'\n{USAGE}");
            ExitCode::from(exit::USAGE)
        }
    }
}

/// Extracts the value for `--flag value` or `--flag=value`, advancing `idx`.
fn take_opt<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str, ExitCode> {
    let cur = args[*idx].as_str();
    if let Some((_, val)) = cur.split_once('=') {
        *idx += 1;
        return Ok(val);
    }
    if *idx + 1 >= args.len() {
        eprintln!("error: missing argument for {flag}");
        return Err(ExitCode::from(exit::USAGE));
    }
    let val = args[*idx + 1].as_str();
    *idx += 2;
    Ok(val)
}

fn parse_output_format(raw: &str) -> Result<OutputFormat, ExitCode> {
    match raw {
        "text" => Ok(OutputFormat::Text),
        "json" => Ok(OutputFormat::Json),
        "sarif" => Ok(OutputFormat::Sarif),
        other => {
            eprintln!("error: unsupported format '{other}'. Choose text, json, or sarif.");
            Err(ExitCode::from(exit::USAGE))
        }
    }
}

fn parse_unwind_bound(raw: &str) -> Result<u64, ExitCode> {
    match raw.parse::<u64>() {
        Ok(k) if (1..=probare_llvm::MAX_UNWIND_BOUND).contains(&k) => Ok(k),
        _ => {
            eprintln!(
                "error: --unwind-bound must be an integer in 1..={}",
                probare_llvm::MAX_UNWIND_BOUND
            );
            Err(ExitCode::from(exit::USAGE))
        }
    }
}

fn parse_frontend(raw: &str) -> Result<CFrontend, ExitCode> {
    match raw {
        "clang" => Ok(CFrontend::Clang),
        "probare" => Ok(CFrontend::Probare),
        other => {
            eprintln!("error: unsupported frontend '{other}'. Choose clang or probare.");
            Err(ExitCode::from(exit::USAGE))
        }
    }
}

/// Returns `true` iff both consensus solvers (`z3` and `cvc5`) are available and approved.
fn dual_solvers_approved() -> bool {
    let (_, z3_ok) = probare_driver::get_solver_version_info(Path::new("z3"));
    let (_, cvc5_ok) = probare_driver::get_solver_version_info(Path::new("cvc5"));
    z3_ok && cvc5_ok
}

/// Formats a compact `<=16`-byte solver tag (e.g. `"z3-5.1.0"`, `"cvc5-1.4.2"`).
fn format_solver_tag(name: &str, version_line: Option<&str>) -> String {
    if let Some(line) = version_line {
        for tok in line.split_whitespace() {
            let cleaned = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
            if cleaned.starts_with(|c: char| c.is_ascii_digit()) && cleaned.contains('.') {
                let candidate = format!("{name}-{cleaned}");
                if candidate.len() <= 16 {
                    return candidate;
                }
            }
        }
    }
    name.to_string()
}

fn detect_solver_tag(name: &str) -> String {
    let (ver, _) = probare_driver::get_solver_version_info(Path::new(name));
    format_solver_tag(name, ver.as_deref())
}

fn run_verify_ll(args: &[String]) -> ExitCode {
    let mut file_path: Option<String> = None;
    let mut format = OutputFormat::Text;
    let mut unwind_bound = probare_llvm::DEFAULT_UNWIND_BOUND;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let key = arg.split_once('=').map_or(arg, |(k, _)| k);
        match key {
            "-h" | "--help" if arg == key => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--format" => match take_opt(args, &mut i, "--format").and_then(parse_output_format) {
                Ok(f) => format = f,
                Err(c) => return c,
            },
            "--unwind-bound" => {
                match take_opt(args, &mut i, "--unwind-bound").and_then(parse_unwind_bound) {
                    Ok(k) => unwind_bound = k,
                    Err(c) => return c,
                }
            }
            _ if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            _ => {
                if file_path.is_some() {
                    eprintln!("error: multiple input files specified");
                    return ExitCode::from(exit::USAGE);
                }
                file_path = Some(arg.to_string());
                i += 1;
            }
        }
    }

    let Some(path_str) = file_path else {
        eprintln!("error: missing file argument for verify-ll\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };

    let source = match fs::read_to_string(&path_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{path_str}': {e}");
            return ExitCode::from(exit::ERROR);
        }
    };

    let start_time = std::time::Instant::now();
    let sp = (format == OutputFormat::Text).then(|| {
        ui::print_banner();
        let s = ui::create_spinner(&format!("Analyzing {path_str}..."));
        s.set_message("Verifying obligations via dual-solver consensus (Z3 + cvc5)...");
        s
    });

    let mut report = probare_llvm::verify_module_with_bound(&source, unwind_bound);
    if matches!(
        report.outcome,
        Outcome::Unknown(UnknownReason::NoObligations)
    ) && !dual_solvers_approved()
    {
        report.outcome = Outcome::Error(ErrorReason::SolverUnavailable);
    }
    let elapsed_ms = start_time.elapsed().as_millis() as u64;
    if let Some(s) = sp {
        s.finish_and_clear();
    }

    match format {
        OutputFormat::Json => println!("{}", llvm_report_json(&report)),
        OutputFormat::Sarif => {
            let data = llvm_report_to_data(&report);
            println!("{}", probare_report::emit_sarif(&data, &path_str));
        }
        OutputFormat::Text => {
            let mut first_ce: Option<String> = None;
            for f in &report.functions {
                let mut rows = Vec::with_capacity(f.obligations.len());
                for ob in &f.obligations {
                    rows.push(ui::ObligationView {
                        label: ob.label.clone(),
                        kind: ob.kind.clone(),
                        outcome_code: ob.outcome.code().to_string(),
                        consensus: format!(
                            "{} | {} | replay({})",
                            ob.z3_answer, ob.cvc5_answer, ob.replay_result
                        ),
                    });
                    if first_ce.is_none() {
                        if let Some(m) = &ob.model {
                            let parts: Vec<String> = m
                                .bindings
                                .iter()
                                .map(|(k, v)| match v {
                                    probare_driver::ModelValue::BitVec { value, .. } => {
                                        format!("{k} = {value}")
                                    }
                                    probare_driver::ModelValue::Bool(b) => format!("{k} = {b}"),
                                    _ => format!("{k} = {v:?}"),
                                })
                                .collect();
                            first_ce = Some(parts.join(", "));
                        }
                    }
                }
                ui::print_results_table(&f.name, &rows);
            }
            ui::print_verdict(report.outcome.code(), elapsed_ms, first_ce.as_deref());
        }
    }

    ExitCode::from(exit::exit_code_for(&report.outcome))
}

fn effective_include_dirs(input_path: &Path, user_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = user_dirs.to_vec();
    if let Some(parent) = input_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        dirs.push(parent.to_path_buf());
        if let Some(grand) = parent.parent().filter(|p| !p.as_os_str().is_empty()) {
            dirs.push(grand.to_path_buf());
        }
    }
    dirs
}

fn compile_c_with_clang(
    input_path: &Path,
    include_dirs: &[PathBuf],
    defines: &[String],
) -> Result<String, String> {
    let mut cmd = Command::new("clang");
    cmd.args([
        "-O0",
        "-Xclang",
        "-disable-O0-optnone",
        "-fno-builtin",
        "-S",
        "-emit-llvm",
        "-fno-discard-value-names",
        "-g",
    ]);
    for inc in effective_include_dirs(input_path, include_dirs) {
        cmd.arg(format!("-I{}", inc.display()));
    }
    for def in defines {
        cmd.arg(format!("-D{def}"));
    }
    cmd.arg(input_path).args(["-o", "-"]);

    let out = cmd
        .output()
        .map_err(|e| format!("failed to execute clang: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "clang compilation failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let raw_ir = String::from_utf8(out.stdout)
        .map_err(|e| format!("clang produced non-UTF-8 LLVM IR: {e}"))?;

    // Run `opt -passes=mem2reg -S` when available so local allocas promote cleanly to SSA.
    let spawned = Command::new("opt")
        .args(["-passes=mem2reg", "-S", "-o", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    match spawned {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(raw_ir),
        Err(e) => Err(format!("failed to execute opt: {e}")),
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(raw_ir.as_bytes());
            }
            let opt_out = child
                .wait_with_output()
                .map_err(|e| format!("failed waiting on opt: {e}"))?;
            if !opt_out.status.success() {
                return Err(format!(
                    "opt -passes=mem2reg failed ({}): {}",
                    opt_out.status,
                    String::from_utf8_lossy(&opt_out.stderr).trim()
                ));
            }
            String::from_utf8(opt_out.stdout)
                .map_err(|e| format!("opt produced non-UTF-8 LLVM IR: {e}"))
        }
    }
}

fn compile_c_with_probare_frontend(
    input_path: &Path,
    c_source: &str,
    include_dirs: &[PathBuf],
    defines: &[String],
) -> Result<String, String> {
    let mut cfg = probare_c_frontend::PreprocConfig::linux_x86_64();
    cfg.include_dirs = effective_include_dirs(input_path, include_dirs);
    for def in defines {
        let (k, v) = def.split_once('=').unwrap_or((def.as_str(), "1"));
        cfg.defines.insert(k.to_string(), v.to_string());
    }
    let fname = input_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("input.c");
    probare_c_frontend::compile_c_to_llvm_ir(c_source, fname, &cfg)
        .map(|m| m.llvm_ir)
        .map_err(|e| format!("probare C frontend failed: {e}"))
}

fn run_audit(args: &[String]) -> ExitCode {
    let mut input_file: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut pch_out: Option<PathBuf> = None;
    let mut signing_key: Option<String> = None;
    let mut frontend = CFrontend::Clang;
    let mut include_dirs: Vec<PathBuf> = Vec::new();
    let mut defines: Vec<String> = Vec::new();
    let mut unwind_bound = probare_llvm::DEFAULT_UNWIND_BOUND;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        if arg == "-I" {
            match take_opt(args, &mut i, "-I") {
                Ok(v) => include_dirs.push(PathBuf::from(v)),
                Err(c) => return c,
            }
            continue;
        }
        if let Some(inc) = arg.strip_prefix("-I") {
            include_dirs.push(PathBuf::from(inc));
            i += 1;
            continue;
        }
        if arg == "-D" {
            match take_opt(args, &mut i, "-D") {
                Ok(v) => defines.push(v.to_string()),
                Err(c) => return c,
            }
            continue;
        }
        if let Some(def) = arg.strip_prefix("-D") {
            defines.push(def.to_string());
            i += 1;
            continue;
        }
        let key = arg.split_once('=').map_or(arg, |(k, _)| k);
        match key {
            "--output" | "-o" => match take_opt(args, &mut i, "--output") {
                Ok(v) => out_dir = Some(PathBuf::from(v)),
                Err(c) => return c,
            },
            "--pch" => match take_opt(args, &mut i, "--pch") {
                Ok(v) => pch_out = Some(PathBuf::from(v)),
                Err(c) => return c,
            },
            "--signing-key" => match take_opt(args, &mut i, "--signing-key") {
                Ok(v) => signing_key = Some(v.to_string()),
                Err(c) => return c,
            },
            "--frontend" => match take_opt(args, &mut i, "--frontend").and_then(parse_frontend) {
                Ok(fe) => frontend = fe,
                Err(c) => return c,
            },
            "--unwind-bound" => {
                match take_opt(args, &mut i, "--unwind-bound").and_then(parse_unwind_bound) {
                    Ok(k) => unwind_bound = k,
                    Err(c) => return c,
                }
            }
            _ if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            _ => {
                if input_file.is_some() {
                    eprintln!("error: multiple input files specified");
                    return ExitCode::from(exit::USAGE);
                }
                input_file = Some(PathBuf::from(arg));
                i += 1;
            }
        }
    }

    let Some(input_path) = input_file else {
        eprintln!("error: missing C input file for audit\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };
    let c_source_code = match fs::read_to_string(&input_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{}': {e}", input_path.display());
            return ExitCode::from(exit::ERROR);
        }
    };

    let target_dir = out_dir.unwrap_or_else(|| PathBuf::from("probare_evidence"));
    if let Err(e) = fs::create_dir_all(&target_dir) {
        eprintln!(
            "error creating output directory '{}': {e}",
            target_dir.display()
        );
        return ExitCode::from(exit::ERROR);
    }

    // 1. Compile C to LLVM IR
    let ll_file = target_dir.join("target.ll");
    let compiled = match frontend {
        CFrontend::Clang => {
            println!(
                "[Probare] Compiling {} to LLVM IR (clang)...",
                input_path.display()
            );
            compile_c_with_clang(&input_path, &include_dirs, &defines)
        }
        CFrontend::Probare => {
            println!(
                "[Probare] Compiling {} to LLVM IR (native C frontend)...",
                input_path.display()
            );
            compile_c_with_probare_frontend(&input_path, &c_source_code, &include_dirs, &defines)
        }
    };
    let ir_source = match compiled {
        Ok(ir) => ir,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(exit::ERROR);
        }
    };
    if let Err(e) = fs::write(&ll_file, &ir_source) {
        eprintln!("error writing compiled IR '{}': {e}", ll_file.display());
        return ExitCode::from(exit::ERROR);
    }
    let parsed_mod = match probare_llvm::parse_module(&ir_source) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: compiled LLVM IR failed validation: {e}");
            return ExitCode::from(exit::ERROR);
        }
    };

    // 2. Run Formal Verification backed by Dual-Solver Consensus (Z3 + cvc5)
    println!(
        "[Probare] Running formal verification (K={unwind_bound}, Engine=Dual-Solver Consensus Z3+cvc5)..."
    );
    let mut report = probare_llvm::verify_module_with_bound(&ir_source, unwind_bound);
    if matches!(
        report.outcome,
        Outcome::Unknown(UnknownReason::NoObligations)
    ) && !dual_solvers_approved()
    {
        report.outcome = Outcome::Error(ErrorReason::SolverUnavailable);
    }

    // 3. Emit SMT-LIB2 Trace for Lowered Obligations
    let (smt_trace, smt_records) = collect_smt_queries(&parsed_mod, unwind_bound, &report);
    if let Err(e) = fs::write(target_dir.join("smt_trace.smt2"), &smt_trace) {
        eprintln!("error writing smt_trace.smt2: {e}");
        return ExitCode::from(exit::ERROR);
    }

    // 4. Auto-Synthesize & Empirically Validate Reproducers for Every SAT Obligation
    let repro_dir = target_dir.join("reproducers");
    let mut repro_include_dirs = include_dirs.clone();
    if let Some(parent) = input_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        repro_include_dirs.push(parent.to_path_buf());
    }

    let mut results_items = Vec::new();
    let mut confirmed_repros: Vec<probare_evidence::ReproRecord> = Vec::new();
    let mut any_confirmed_bug = false;
    let mut copied_exploit = false;
    let mut primary_bug_fn: Option<String> = None;
    let mut primary_bug_kind: Option<String> = None;
    let mut primary_bug_line: u32 = 0;

    for f in &report.functions {
        let llvm_fn = parsed_mod.functions.iter().find(|lf| lf.name == f.name);
        let param_specs = llvm_fn
            .map(|lf| probare_cli::repro::infer_param_specs(lf, &c_source_code))
            .unwrap_or_default();
        let returns_void = llvm_fn.is_some_and(|lf| lf.ret_ty == probare_llvm::ir::Type::Void);

        for ob in &f.obligations {
            if matches!(
                ob.outcome,
                Outcome::RefutedConfirmed { .. } | Outcome::Refuted
            ) && primary_bug_kind.is_none()
            {
                primary_bug_fn = Some(f.name.clone());
                primary_bug_kind = Some(ob.kind.clone());
                primary_bug_line = ob.source_line.unwrap_or(0);
            }

            let is_sat = ob.kind != "Unwind"
                && (ob.model.is_some()
                    || ob.z3_answer.starts_with("sat")
                    || ob.cvc5_answer.starts_with("sat"));
            let mut final_verdict = ob.outcome.code().to_string();

            if is_sat {
                if let Some(ref driver_model) = ob.model {
                    let norm_model = probare_cli::repro::driver_model_to_normalized(driver_model);
                    let target_spec = probare_repro::CTargetSpec {
                        func_name: f.name.clone(),
                        obligation_label: ob.label.clone(),
                        obligation_kind: probare_repro::ObligationKind::from_llvm(
                            &ob.kind, &ob.label,
                        ),
                        source_path: input_path.clone(),
                        source_contents: Some(c_source_code.clone()),
                        extra_headers: Vec::new(),
                        include_dirs: repro_include_dirs.clone(),
                        defines: defines.clone(),
                        params: param_specs.clone(),
                        returns_void,
                    };
                    let req =
                        probare_repro::ReproRequest::from_normalized_model(target_spec, norm_model);

                    match probare_repro::synthesize_and_validate(&req, &repro_dir) {
                        Ok(
                            ref verdict @ probare_repro::ReproVerdict::ConfirmedBug {
                                ref repro_path,
                                sanitizer_kind,
                                ..
                            },
                        ) => {
                            if !any_confirmed_bug {
                                primary_bug_fn = Some(f.name.clone());
                                primary_bug_kind = Some(ob.kind.clone());
                                primary_bug_line = ob.source_line.unwrap_or(0);
                            }
                            any_confirmed_bug = true;
                            if !copied_exploit {
                                match fs::copy(repro_path, target_dir.join("exploit.c")) {
                                    Ok(_) => copied_exploit = true,
                                    Err(e) => eprintln!("warning: failed copying exploit.c: {e}"),
                                }
                            }
                            final_verdict =
                                probare_repro::verdict_label_with_repro(&ob.outcome, verdict)
                                    .to_string();
                            let safe_fn = probare_repro::emit_c::sanitize_ident(&f.name);
                            confirmed_repros.push(probare_evidence::ReproRecord {
                                function: f.name.clone(),
                                label: ob.label.clone(),
                                repro_rel_path: format!("reproducers/repro_{safe_fn}.c"),
                                run_script_rel_path: "reproducers/run_repro.sh".to_string(),
                                crash_log_rel_path: "reproducers/crash.log".to_string(),
                                sanitizer_kind: sanitizer_kind.as_str().to_string(),
                            });
                            println!(
                                "[Repro] confirmed_bug ({}) for {} [{}] -> {}",
                                sanitizer_kind.as_str(),
                                f.name,
                                ob.label,
                                repro_path.display()
                            );
                        }
                        Ok(
                            ref verdict @ probare_repro::ReproVerdict::SpuriousOrUnmodeledEnv {
                                ref reason,
                                ref stderr,
                            },
                        ) => {
                            final_verdict =
                                probare_repro::verdict_label_with_repro(&ob.outcome, verdict)
                                    .to_string();
                            let snippet: String = stderr.chars().take(240).collect();
                            eprintln!(
                                "[Repro] downgraded {} [{}] to {}: {} (stderr: {})",
                                f.name, ob.label, final_verdict, reason, snippet
                            );
                        }
                        Err(e) => {
                            final_verdict = "possible_violation".to_string();
                            eprintln!(
                                "[Repro] synthesis rejected for {} [{}] (kept downgraded): {e}",
                                f.name, ob.label
                            );
                        }
                    }
                } else {
                    final_verdict = "possible_violation".to_string();
                    eprintln!(
                        "[Repro] SAT obligation {} [{}] had no counterexample model; kept downgraded",
                        f.name, ob.label
                    );
                }
            }

            results_items.push(probare_evidence::ResultItem {
                function: f.name.clone(),
                label: ob.label.clone(),
                verdict: final_verdict,
                solver_outcome: ob.outcome.code().to_string(),
            });
        }
    }

    if !copied_exploit {
        let stale_exploit = target_dir.join("exploit.c");
        if stale_exploit.exists() {
            let _ = fs::remove_file(stale_exploit);
        }
    }

    // 5. Generate Cryptographic Evidence Manifest, Reproducer Index, & Enriched results.json
    println!("[Probare] Generating cryptographic evidence manifest...");
    let agg_verdict = if any_confirmed_bug {
        "confirmed_bug"
    } else {
        report.outcome.code()
    };
    let target_name = input_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("target.c");
    let primary_fn = primary_bug_fn
        .as_deref()
        .or_else(|| report.functions.first().map(|f| f.name.as_str()))
        .unwrap_or("verified_module");

    if let Err(e) = probare_evidence::export_evidence(
        &target_dir,
        &ll_file,
        &ir_source,
        &smt_records,
        &results_items,
        agg_verdict,
    ) {
        eprintln!("warning: evidence export failed: {e:?}");
    }
    if let Err(e) = probare_evidence::record_confirmed_reproducers(&target_dir, &confirmed_repros) {
        eprintln!("warning: reproducer manifest export failed: {e:?}");
    }

    let results_json = llvm_report_json_with_meta(
        &report,
        Some(target_name),
        Some(primary_fn),
        Some(agg_verdict),
    );
    if let Err(e) = fs::write(target_dir.join("results.json"), &results_json) {
        eprintln!("error writing results.json: {e}");
        return ExitCode::from(exit::ERROR);
    }

    // 6. Optional .pch v2 Cryptographic Bundle Sealing
    if let Some(pch_path) = pch_out {
        let pch_verdict = if any_confirmed_bug
            || matches!(
                report.outcome,
                Outcome::RefutedConfirmed { .. } | Outcome::Refuted
            ) {
            PchVerdict::Refuted
        } else if report.outcome.is_proved() {
            PchVerdict::Proved
        } else {
            PchVerdict::Unknown
        };
        let (bug_type, line) = if pch_verdict == PchVerdict::Refuted {
            let bt = primary_bug_kind
                .as_deref()
                .map(PchBugType::classify)
                .filter(|b| *b != PchBugType::None)
                .unwrap_or(PchBugType::Other);
            (bt, primary_bug_line)
        } else {
            (PchBugType::None, 0)
        };

        let solver1 = detect_solver_tag("z3");
        let solver2 = detect_solver_tag("cvc5");
        let seal_opts = PchSealOptions {
            target_name,
            function_name: primary_fn,
            verdict: pch_verdict,
            bug_type,
            line,
            k_bound: unwind_bound as u32,
            solver1: &solver1,
            solver2: &solver2,
            signing_key_hint: signing_key.as_deref(),
        };
        if let Err(e) = seal_pch_v2(&target_dir, &pch_path, &seal_opts) {
            eprintln!("error: failed sealing .pch v2 bundle: {e}");
            return ExitCode::from(exit::ERROR);
        }
        println!(
            "[Probare] Sealed .pch v2 certificate: {} (verdict: {})",
            pch_path.display(),
            pch_verdict
        );
    }

    for f in &report.functions {
        if matches!(
            f.outcome,
            Outcome::Unknown(UnknownReason::BoundInsufficient)
        ) {
            let rec = f.recommended_k.unwrap_or(unwind_bound.saturating_mul(2));
            if rec > unwind_bound {
                eprintln!(
                    "[Probare] hint: loop in '{}' requires --unwind-bound {} (current K={})",
                    f.name, rec, unwind_bound
                );
            }
        }
    }

    println!(
        "[Probare] Audit complete (verdict: {agg_verdict}). Evidence saved to: {}",
        target_dir.display()
    );
    if any_confirmed_bug {
        ExitCode::from(exit::REFUTED)
    } else {
        ExitCode::from(exit::exit_code_for(&report.outcome))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // SPEC: T7.R016
    #[test]
    fn unwind_bound_flag_is_validated() {
        let usage = ExitCode::from(exit::USAGE);
        for bad in ["0", "65", "999", "abc", "-1", "8x"] {
            assert_eq!(
                run_verify_ll(&["--unwind-bound".into(), bad.into(), "x.ll".into()]),
                usage,
                "bound '{bad}' must be rejected"
            );
        }
        assert_eq!(run_verify_ll(&["--unwind-bound".into()]), usage);
        for ok in ["1", "8", "64"] {
            assert_eq!(
                run_verify_ll(&[
                    "--unwind-bound".into(),
                    ok.into(),
                    "/nonexistent/x.ll".into()
                ]),
                ExitCode::from(exit::ERROR),
                "bound '{ok}' must be accepted"
            );
        }
        assert_eq!(probare_llvm::DEFAULT_UNWIND_BOUND, 8);
        assert_eq!(probare_llvm::MAX_UNWIND_BOUND, 64);
    }

    #[test]
    fn verify_ll_rejects_removed_bypass_flags() {
        let usage = ExitCode::from(exit::USAGE);
        assert_eq!(run_verify_ll(&["--unbounded".into(), "x.ll".into()]), usage);
        assert_eq!(
            run_verify_ll(&["--solver".into(), "z3".into(), "x.ll".into()]),
            usage
        );
    }

    #[test]
    fn solver_tag_formatting_extracts_versions() {
        assert_eq!(
            format_solver_tag("z3", Some("Z3 version 5.1.0 - 64 bit")),
            "z3-5.1.0"
        );
        assert_eq!(
            format_solver_tag("cvc5", Some("cvc5 1.4.2 [git 282d5e0 on branch HEAD]")),
            "cvc5-1.4.2"
        );
        assert_eq!(format_solver_tag("z3", None), "z3");
    }
}
