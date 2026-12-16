//! The `probare` command-line tool.

#![forbid(unsafe_code)]

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

mod cdb;
mod emit;
mod ui;

use emit::{
    collect_smt_queries, llvm_report_json, llvm_report_json_with_meta, llvm_report_to_data,
};

use probare_cli::{exit, report_to_data, PipelineConfig};
use probare_cli::pch::{seal_pch_v2, PchSealOptions};
use probare_core::pch::{PchBugType, PchVerdict};
use probare_verdict::{ErrorReason, Outcome, UnknownReason};

const USAGE: &str = "\
usage: probare <command> [options]

commands:
  verify-ll <file.ll> [--format text|json|sarif] [--unwind-bound <1..=64>] [--func <n1,n2>] [--max-size <bytes>] [--assume <file.json>] [--assume-dwarf-sizes]
      Verify an LLVM IR file via bounded dual-solver consensus (Z3 + cvc5)
  audit <file.c> [--output <dir>] [--pch <out.pch>] [--signing-key <file|hex>] [--frontend clang|probare] [--unwind-bound <1..=64>] [--assume-dwarf-sizes] [--cdb <compile_commands.json>] [--func <n1,n2>] [--max-size <bytes>] [--assume <file.json>] [-I <dir>] [-isystem <dir>] [-include <file>] [-imacros <file>] [-D <def>] [-U <name>] [-nostdinc]
      Compile C to LLVM IR, verify via Z3 + cvc5, validate crash reproducers, and optionally seal a .pch v2 certificate

  check <file> [--format text|json|sarif] [--export-evidence <dir>] [--check-evidence <dir>] [--assume <file>]
      Verify a Probare-core (.prb) file
  evidence export-pch <dir> [--output <file.pch>] | verify-pch <file.pch>
      Export or verify a .pch v2 certificate from an evidence directory
  isa-check <file.elf> --isa <riscv64|x86_64|armv9>
      Verify binary instructions against formal ISA semantics
  kernel <tree_dir> [--policy <policy.toml>]
      Modular whole-kernel verification and composition
  synthesize <file.rs|file.c> [--policy <policy.toml>] [--isa <ISA>] [-o <dir>]
      Compile Rust/C to ELF64 + .pch v3
  verify <repo_or_dir> [--profile <kbuild|generic-make|darwin-clang>] [--max-ram-mb <MB>] [--report-format <sarif|markdown|text>] [--output <dir>] [--resume]
      Low-RAM streaming codebase verification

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
    if let Err(e) = verify_trusted_computing_base() {
        eprintln!("{e}");
        return ExitCode::from(exit::ERROR);
    }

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
        "check" => run_check(&args[1..]),
        "evidence" => run_evidence(&args[1..]),
        "isa-check" => run_isa_check_cmd(&args[1..]),
        "kernel" => run_kernel_cmd(&args[1..]),
        "synthesize" => run_synthesize_cmd(&args[1..]),
        "verify" => run_verify_cmd(&args[1..]),
        "_verify-worker" => run_verify_worker_cmd(&args[1..]),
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
    let mut funcs: Vec<String> = Vec::new();
    let mut max_size: Option<u64> = None;
    let mut assume_path: Option<String> = None;
    let mut assume_dwarf_sizes = false;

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
            "--func" => match take_opt(args, &mut i, "--func") {
                Ok(raw) => {
                    for part in raw.split(',') {
                        let name = part.trim();
                        if !name.is_empty() && !funcs.iter().any(|f| f == name) {
                            funcs.push(name.to_string());
                        }
                    }
                }
                Err(c) => return c,
            },
            "--max-size" => match take_opt(args, &mut i, "--max-size") {
                Ok(raw) => match raw.trim().parse::<u64>() {
                    Ok(n) => max_size = Some(n),
                    Err(_) => {
                        eprintln!("error: invalid --max-size '{raw}' (expected unsigned integer)");
                        return ExitCode::from(exit::USAGE);
                    }
                },
                Err(c) => return c,
            },
            "--assume" => match take_opt(args, &mut i, "--assume") {
                Ok(p) => assume_path = Some(p.to_string()),
                Err(c) => return c,
            },
            "--assume-dwarf-sizes" if arg == key => {
                assume_dwarf_sizes = true;
                i += 1;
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

    let assumptions = if let Some(ap) = assume_path {
        let raw_json = match fs::read_to_string(&ap) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error reading --assume file '{ap}': {e}");
                return ExitCode::from(exit::ERROR);
            }
        };
        match probare_llvm::parse_assumptions_json(&raw_json) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("error parsing --assume file '{ap}': {e}");
                return ExitCode::from(exit::USAGE);
            }
        }
    } else {
        std::collections::BTreeMap::new()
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

    let verify_opts = probare_llvm::VerifyOptions {
        unwind_bound,
        solver: None,
        unbounded: false,
        funcs: (!funcs.is_empty()).then_some(funcs),
        max_size,
        assumptions,
        assume_dwarf_sizes,
    };
    let mut report = probare_llvm::verify_module_with_config(&source, &verify_opts);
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
            ui::print_verdict(report.outcome.code(), elapsed_ms, first_ce.as_deref(), None);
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

fn compile_c_with_clang(input_path: &Path, flags: &cdb::CompileFlags) -> Result<String, String> {
    let mut cmd = Command::new("clang");
    let abs_input = std::fs::canonicalize(input_path).unwrap_or_else(|_| input_path.to_path_buf());
    if let Some(ref wd) = flags.work_dir {
        if wd.is_dir() {
            cmd.current_dir(wd);
        }
    }
    if let Some(ref opt) = flags.opt_level {
        cmd.arg(opt);
    } else {
        cmd.args(["-O0", "-Xclang", "-disable-O0-optnone"]);
    }
    cmd.args([
        "-fno-builtin",
        "-S",
        "-emit-llvm",
        "-fno-discard-value-names",
        "-g",
        "-Qunused-arguments",
        "-Wno-unknown-warning-option",
    ]);
    if flags.nostdinc {
        cmd.arg("-nostdinc");
    }
    for inc in &flags.system_include_dirs {
        cmd.arg("-isystem").arg(inc);
    }
    for inc in effective_include_dirs(&abs_input, &flags.include_dirs) {
        cmd.arg(format!("-I{}", inc.display()));
    }
    for fi in &flags.forced_includes {
        cmd.arg("-include").arg(fi);
    }
    for im in &flags.imacros {
        cmd.arg("-imacros").arg(im);
    }
    for def in &flags.defines {
        cmd.arg(format!("-D{def}"));
    }
    for undef in &flags.undefines {
        cmd.arg(format!("-U{undef}"));
    }
    for pt in &flags.passthrough {
        cmd.arg(pt);
    }
    cmd.arg(&abs_input).args(["-o", "-"]);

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
    flags: &cdb::CompileFlags,
) -> Result<String, String> {
    let mut cfg = probare_c_frontend::PreprocConfig::linux_x86_64();
    cfg.include_dirs = effective_include_dirs(input_path, &flags.include_dirs);
    cfg.system_include_dirs = flags.system_include_dirs.clone();
    cfg.forced_includes = flags.forced_includes.clone();
    cfg.imacros = flags.imacros.clone();
    cfg.no_stdinc = flags.nostdinc;
    for def in &flags.defines {
        let (k, v) = def.split_once('=').unwrap_or((def.as_str(), "1"));
        cfg.defines.insert(k.to_string(), v.to_string());
    }
    cfg.undefines = flags.undefines.clone();
    let fname = input_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("input.c");
    probare_c_frontend::compile_c_to_llvm_ir(c_source, fname, &cfg)
        .map(|m| m.llvm_ir)
        .map_err(|e| format!("probare C frontend failed: {e}"))
}

fn downgrade_unconfirmed_refutation(outcome: &mut Outcome) {
    if matches!(outcome, Outcome::RefutedConfirmed { .. } | Outcome::Refuted) {
        *outcome = Outcome::PossibleViolation;
    }
}

fn reconcile_function_outcome(
    prev_outcome: &Outcome,
    obs: &[probare_llvm::verify::LlvmObligationReport],
) -> Outcome {
    for ob in obs {
        if ob.kind != "Unwind"
            && matches!(
                ob.outcome,
                Outcome::RefutedConfirmed { .. } | Outcome::Refuted
            )
        {
            return ob.outcome.clone();
        }
    }
    let ob_outcomes: Vec<Outcome> = obs.iter().map(|o| o.outcome.clone()).collect();
    if matches!(prev_outcome, Outcome::Unsupported { .. }) {
        let agg = probare_verdict::aggregate(&ob_outcomes);
        if matches!(agg, Outcome::SolverDisagreement | Outcome::Error(_)) {
            return agg;
        }
        return prev_outcome.clone();
    }
    if obs.is_empty() {
        return prev_outcome.clone();
    }
    let unwind_ok = obs
        .iter()
        .all(|ob| ob.kind != "Unwind" || ob.outcome.is_proved());
    if !unwind_ok {
        return Outcome::Unknown(UnknownReason::BoundInsufficient);
    }
    probare_verdict::aggregate(&ob_outcomes)
}

fn run_audit(args: &[String]) -> ExitCode {
    let mut input_file: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut pch_out: Option<PathBuf> = None;
    let mut signing_key: Option<String> = None;
    let mut cdb_path: Option<PathBuf> = None;
    let mut frontend = CFrontend::Clang;
    let mut cli_flags = cdb::CompileFlags::default();
    let mut unwind_bound = probare_llvm::DEFAULT_UNWIND_BOUND;
    let mut assume_dwarf_sizes = false;
    let mut funcs: Vec<String> = Vec::new();
    let mut max_size: Option<u64> = None;
    let mut assume_path: Option<String> = None;
    let cli_cwd = std::env::current_dir().ok();

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        if let Some(step) = cli_flags.consume_compiler_arg(args, i, cli_cwd.as_deref()) {
            i += step;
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
            "--cdb" => match take_opt(args, &mut i, "--cdb") {
                Ok(v) => cdb_path = Some(PathBuf::from(v)),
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
            "--func" => match take_opt(args, &mut i, "--func") {
                Ok(raw) => {
                    for part in raw.split(',') {
                        let name = part.trim();
                        if !name.is_empty() && !funcs.iter().any(|f| f == name) {
                            funcs.push(name.to_string());
                        }
                    }
                }
                Err(c) => return c,
            },
            "--max-size" => match take_opt(args, &mut i, "--max-size") {
                Ok(raw) => match raw.trim().parse::<u64>() {
                    Ok(n) => max_size = Some(n),
                    Err(_) => {
                        eprintln!("error: invalid --max-size '{raw}' (expected unsigned integer)");
                        return ExitCode::from(exit::USAGE);
                    }
                },
                Err(c) => return c,
            },
            "--assume" => match take_opt(args, &mut i, "--assume") {
                Ok(p) => assume_path = Some(p.to_string()),
                Err(c) => return c,
            },
            "--assume-dwarf-sizes" if arg == key => {
                assume_dwarf_sizes = true;
                i += 1;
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
    let mut compile_flags = if let Some(ref cdb) = cdb_path {
        match cdb::load_flags_from_cdb(cdb, &input_path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("error loading --cdb '{}': {e}", cdb.display());
                return ExitCode::from(exit::ERROR);
            }
        }
    } else {
        cdb::CompileFlags::default()
    };
    compile_flags.extend_from(&cli_flags);

    let assumptions = if let Some(ap) = assume_path {
        let raw_json = match fs::read_to_string(&ap) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error reading --assume file '{ap}': {e}");
                return ExitCode::from(exit::ERROR);
            }
        };
        match probare_llvm::parse_assumptions_json(&raw_json) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("error parsing --assume file '{ap}': {e}");
                return ExitCode::from(exit::USAGE);
            }
        }
    } else {
        std::collections::BTreeMap::new()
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
            compile_c_with_clang(&input_path, &compile_flags)
        }
        CFrontend::Probare => {
            println!(
                "[Probare] Compiling {} to LLVM IR (native C frontend)...",
                input_path.display()
            );
            compile_c_with_probare_frontend(&input_path, &c_source_code, &compile_flags)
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
    let funcs_filter = (!funcs.is_empty()).then_some(funcs);
    let parsed_mod = match probare_llvm::parse_module_for_funcs(&ir_source, funcs_filter.as_deref())
    {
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
    let audit_opts = probare_llvm::VerifyOptions {
        unwind_bound,
        solver: None,
        unbounded: false,
        funcs: funcs_filter,
        max_size,
        assumptions,
        assume_dwarf_sizes,
    };
    let mut report = probare_llvm::verify_module_with_config(&ir_source, &audit_opts);
    let include_dirs = compile_flags
        .include_dirs
        .iter()
        .chain(compile_flags.system_include_dirs.iter())
        .cloned()
        .collect::<Vec<_>>();
    let defines = compile_flags.defines.clone();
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

    for f in &mut report.functions {
        let llvm_fn = parsed_mod.functions.iter().find(|lf| lf.name == f.name);
        let param_specs = llvm_fn
            .map(|lf| probare_cli::repro::infer_param_specs(lf, &c_source_code))
            .unwrap_or_default();
        let returns_void = llvm_fn.is_some_and(|lf| lf.ret_ty == probare_llvm::ir::Type::Void);

        for ob in &mut f.obligations {
            let solver_outcome_code = ob.outcome.code().to_string();
            let is_sat = ob.kind != "Unwind"
                && (ob.model.is_some()
                    || ob.z3_answer.starts_with("sat")
                    || ob.cvc5_answer.starts_with("sat"));
            let mut final_verdict = solver_outcome_code.clone();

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
                            if !matches!(
                                ob.outcome,
                                Outcome::RefutedConfirmed { .. } | Outcome::Refuted
                            ) {
                                ob.outcome = Outcome::RefutedConfirmed {
                                    solver_unsound_suspected: ob.z3_answer == "unsat"
                                        || ob.cvc5_answer == "unsat",
                                };
                            }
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
                            downgrade_unconfirmed_refutation(&mut ob.outcome);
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
                            downgrade_unconfirmed_refutation(&mut ob.outcome);
                            final_verdict = "possible_violation".to_string();
                            eprintln!(
                                "[Repro] synthesis rejected for {} [{}] (kept downgraded): {e}",
                                f.name, ob.label
                            );
                        }
                    }
                } else {
                    downgrade_unconfirmed_refutation(&mut ob.outcome);
                    final_verdict = "possible_violation".to_string();
                    eprintln!(
                        "[Repro] SAT obligation {} [{}] had no counterexample model; kept downgraded",
                        f.name, ob.label
                    );
                }
            } else {
                downgrade_unconfirmed_refutation(&mut ob.outcome);
            }

            results_items.push(probare_evidence::ResultItem {
                function: f.name.clone(),
                label: ob.label.clone(),
                verdict: final_verdict,
                solver_outcome: solver_outcome_code,
            });
        }
        f.outcome = reconcile_function_outcome(&f.outcome, &f.obligations);
    }

    if !report.functions.is_empty()
        && !matches!(
            report.outcome,
            Outcome::Error(ErrorReason::SolverUnavailable)
        )
    {
        let fn_outcomes: Vec<Outcome> =
            report.functions.iter().map(|f| f.outcome.clone()).collect();
        report.outcome = probare_verdict::aggregate(&fn_outcomes);
    } else if !any_confirmed_bug {
        downgrade_unconfirmed_refutation(&mut report.outcome);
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
        let pch_verdict = if any_confirmed_bug {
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

use sha2::Digest;

fn verify_trusted_computing_base() -> Result<(), String> {
    let hash_path = std::path::Path::new("trusted_hashes.json");
    if !hash_path.exists() {
        return Ok(());
    }

    let content = fs::read_to_string(hash_path).map_err(|e| e.to_string())?;
    let map: std::collections::HashMap<String, String> =
        serde_json::from_str(&content).map_err(|e| e.to_string())?;

    let mut search_paths = vec![
        std::path::PathBuf::from("/usr/local/bin"),
        std::path::PathBuf::from("/usr/bin"),
        std::path::PathBuf::from("/bin"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        search_paths.push(std::path::PathBuf::from(home).join(".local/bin"));
    }

    for (bin_name, expected_hash) in map {
        let mut found_path = None;
        for dir in &search_paths {
            let p = dir.join(&bin_name);
            if p.exists() {
                found_path = Some(p);
                break;
            }
        }

        if let Some(path) = found_path {
            if let Ok(bytes) = fs::read(&path) {
                let actual_hash = hex::encode(sha2::Sha256::digest(&bytes));
                if actual_hash != expected_hash {
                    return Err(format!(
                        "Trusted Computing Base compromised: binary '{bin_name}' hash mismatch"
                    ));
                }
            }
        }
    }

    Ok(())
}


fn run_check(args: &[String]) -> ExitCode {
    let mut file_path = None;
    let mut format = OutputFormat::Text;
    let mut export_evidence_dir: Option<std::path::PathBuf> = None;
    let mut check_evidence_dir: Option<std::path::PathBuf> = None;
    let mut assume_file: Option<std::path::PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --format");
                    return ExitCode::from(exit::USAGE);
                }
                match args[i + 1].as_str() {
                    "text" => format = OutputFormat::Text,
                    "json" => format = OutputFormat::Json,
                    "sarif" => format = OutputFormat::Sarif,
                    other => {
                        eprintln!(
                            "error: unsupported format '{other}'. Choose text, json, or sarif."
                        );
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            arg if arg.starts_with("--format=") => {
                let fmt = &arg["--format=".len()..];
                match fmt {
                    "text" => format = OutputFormat::Text,
                    "json" => format = OutputFormat::Json,
                    "sarif" => format = OutputFormat::Sarif,
                    other => {
                        eprintln!(
                            "error: unsupported format '{other}'. Choose text, json, or sarif."
                        );
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 1;
            }
            "--export-evidence" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --export-evidence");
                    return ExitCode::from(exit::USAGE);
                }
                export_evidence_dir = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--check-evidence" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --check-evidence");
                    return ExitCode::from(exit::USAGE);
                }
                check_evidence_dir = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--assume" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --assume");
                    return ExitCode::from(exit::USAGE);
                }
                assume_file = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            arg if arg.starts_with("--assume=") => {
                let path = &arg["--assume=".len()..];
                assume_file = Some(std::path::PathBuf::from(path));
                i += 1;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            path => {
                if file_path.is_some() {
                    eprintln!("error: multiple input files specified");
                    return ExitCode::from(exit::USAGE);
                }
                file_path = Some(path.to_string());
                i += 1;
            }
        }
    }

    if let Some(ev_dir) = check_evidence_dir {
        match probare_evidence::check_evidence(&ev_dir) {
            Ok(()) => {
                println!("CHECK OK: evidence valid");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("evidence check failed: {e:?}");
                return ExitCode::from(exit::ERROR);
            }
        }
    }

    let path_str = match file_path {
        Some(p) => p,
        None => {
            eprintln!("error: missing file argument for check\n{USAGE}");
            return ExitCode::from(exit::USAGE);
        }
    };

    let mut active_assumptions = Vec::new();
    if let Some(ref af) = assume_file {
        let toml_str = match fs::read_to_string(af) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error reading assumptions file '{}': {e}", af.display());
                return ExitCode::from(exit::ERROR);
            }
        };
        match probare_assume::parse_assumptions(&toml_str) {
            Ok(a) => active_assumptions = a,
            Err(e) => {
                eprintln!("assumption_file_invalid: {e}");
                return ExitCode::from(exit::ERROR);
            }
        }
    }

    let source = match fs::read_to_string(&path_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{path_str}': {e}");
            return ExitCode::from(exit::ERROR);
        }
    };

    let config = PipelineConfig::default();
    let report =
        match probare_cli::verify_source_with_assumptions(&source, &config, &active_assumptions) {
            Ok(r) => r,
            Err(probare_cli::PipelineError::Assumption(e)) => {
                eprintln!("assumption_file_invalid: {e}");
                return ExitCode::from(exit::ERROR);
            }
            Err(e) => {
                eprintln!("verification error: {e}");
                return ExitCode::from(exit::ERROR);
            }
        };

    let mut report_data = report_to_data(&report);
    if report_data.vacuous && !active_assumptions.is_empty() {
        eprintln!("VacuityWarning: active assumptions make preconditions unsatisfiable");
        if report_data.reason.is_none() {
            report_data.reason = Some("VacuityWarning".to_string());
        }
    }

    match format {
        OutputFormat::Json => {
            println!("{}", probare_report::emit_json(&report_data));
        }
        OutputFormat::Sarif => {
            println!("{}", probare_report::emit_sarif(&report_data, &path_str));
        }
        OutputFormat::Text => {
            let vac_flag = if report_data.vacuous {
                " [vacuous]"
            } else {
                ""
            };
            println!("{}: {}{}", report.outcome.code(), path_str, vac_flag);
            for f in &report.functions {
                let f_vac = if f.vacuous { " [vacuous]" } else { "" };
                println!("  function {}: {}{}", f.name, f.outcome.code(), f_vac);
                for ob in &f.obligations {
                    if !ob.outcome.is_proved() {
                        println!(
                            "    obligation {} ({}): {}",
                            ob.obligation.id,
                            ob.obligation.label,
                            ob.outcome.code()
                        );
                        if let Some(ref m) = ob.model {
                            println!("      counterexample model: {:?}", m.bindings);
                        }
                    }
                }
            }
        }
    }

    if let Some(ev_dir) = export_evidence_dir {
        let mut results_items = Vec::new();
        for f in &report.functions {
            for ob in &f.obligations {
                results_items.push(probare_evidence::ResultItem {
                    function: f.name.clone(),
                    label: ob.obligation.label.clone(),
                    verdict: ob.outcome.code().to_string(),
                    solver_outcome: ob.outcome.code().to_string(),
                });
            }
        }
        let agg_verdict = report.outcome.code().to_string();
        let _ = probare_evidence::export_evidence(
            &ev_dir,
            &std::path::PathBuf::from(&path_str),
            &source,
            &[],
            &results_items,
            &agg_verdict,
        );
    }

    ExitCode::from(exit::exit_code_for(&report.outcome))
}


fn run_evidence(args: &[String]) -> ExitCode {
    const EVIDENCE_USAGE: &str = "\
usage: probare evidence <subcommand> [options]

subcommands:
  export-pch <target_dir> [--output <file.pch>]
  verify-pch <file.pch>";

    if args.is_empty() {
        eprintln!("{EVIDENCE_USAGE}");
        return ExitCode::from(exit::USAGE);
    }

    match args[0].as_str() {
        "export-pch" => {
            if args.len() < 2 {
                eprintln!("error: missing target_dir argument for export-pch\n{EVIDENCE_USAGE}");
                return ExitCode::from(exit::USAGE);
            }
            let target_dir = std::path::Path::new(&args[1]);
            let mut output_pch = target_dir.join("artifact.pch");

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--output" => {
                        if i + 1 >= args.len() {
                            eprintln!("error: missing argument for --output");
                            return ExitCode::from(exit::USAGE);
                        }
                        output_pch = std::path::PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    other => {
                        eprintln!("error: unrecognized option '{other}'\n{EVIDENCE_USAGE}");
                        return ExitCode::from(exit::USAGE);
                    }
                }
            }

            println!(
                "[PCH] Bundling and cryptographically sealing evidence in {}...",
                target_dir.display()
            );
            match probare_cli::pch::generate_pch(target_dir, &output_pch) {
                Ok(()) => {
                    println!(
                        "[PCH] ✓ Cryptographic PCH Artifact Generated: {}",
                        output_pch.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: failed to generate PCH artifact: {e}");
                    ExitCode::from(exit::ERROR)
                }
            }
        }
        "verify-pch" => {
            if args.len() < 2 {
                eprintln!("error: missing file.pch argument for verify-pch\n{EVIDENCE_USAGE}");
                return ExitCode::from(exit::USAGE);
            }
            let pch_path = std::path::Path::new(&args[1]);
            println!(
                "[PCH] Verifying cryptographic seal for {}...",
                pch_path.display()
            );
            match probare_cli::pch::verify_pch(pch_path) {
                Ok(true) => {
                    println!("[PCH] ✓ VERIFIED: Cryptographic Ed25519 signature & SHA-256 payload integrity valid.");
                    ExitCode::SUCCESS
                }
                Ok(false) => {
                    eprintln!("[PCH] ✖ FAILED: Cryptographic integrity check failed or signature invalid.");
                    ExitCode::from(exit::REFUTED)
                }
                Err(e) => {
                    eprintln!("error: failed to verify PCH artifact: {e}");
                    ExitCode::from(exit::ERROR)
                }
            }
        }
        other => {
            eprintln!("error: unrecognized evidence subcommand '{other}'\n{EVIDENCE_USAGE}");
            ExitCode::from(exit::USAGE)
        }
    }
}

fn run_synthesize_cmd(args: &[String]) -> ExitCode {
    let mut source: Option<String> = None;
    let mut policy = String::from("[memory_safety]\nAddNsw = true\n");
    let mut isa = String::from("x86_64");
    let mut out_dir = String::from("out");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--policy" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --policy");
                    return ExitCode::from(exit::USAGE);
                }
                policy = args[i + 1].clone();
                i += 2;
            }
            "--isa" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --isa");
                    return ExitCode::from(exit::USAGE);
                }
                isa = args[i + 1].clone();
                i += 2;
            }
            "-o" | "--output" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --output");
                    return ExitCode::from(exit::USAGE);
                }
                out_dir = args[i + 1].clone();
                i += 2;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            other => {
                source = Some(other.to_string());
                i += 1;
            }
        }
    }

    let Some(src) = source else {
        eprintln!("error: missing source file for synthesize\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };

    match probare_cli::synthesize::synthesize(&src, &policy, &isa, &out_dir) {
        Ok(out) => {
            println!("✓ SYNTHESIZED: {}", out.elf_path);
            println!("  PCH v3:      {}", out.pch_path);
            println!("  Chain SHA:   {}", hex::encode(out.chain_hash));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: synthesize failed: {e}");
            ExitCode::from(exit::ERROR)
        }
    }
}

fn run_kernel_cmd(args: &[String]) -> ExitCode {
    let mut root: Option<String> = None;
    let mut policy = String::from("[memory_safety]\nOob = true\n");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--policy" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --policy");
                    return ExitCode::from(exit::USAGE);
                }
                policy = fs::read_to_string(&args[i + 1]).unwrap_or_else(|_| args[i + 1].clone());
                i += 2;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            other => {
                root = Some(other.to_string());
                i += 1;
            }
        }
    }

    let Some(tree) = root else {
        eprintln!("error: missing kernel directory for kernel\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };

    let out = probare_cli::kernel::run_kernel(&tree, &policy);
    println!(
        "✓ KERNEL VERIFIED: {}/{} modules -> {}",
        out.done, out.total, out.whole_kernel_pch
    );
    ExitCode::SUCCESS
}

fn run_isa_check_cmd(args: &[String]) -> ExitCode {
    let mut elf_path: Option<String> = None;
    let mut isa = String::from("x86_64");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--isa" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --isa");
                    return ExitCode::from(exit::USAGE);
                }
                isa = args[i + 1].clone();
                i += 2;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            other => {
                elf_path = Some(other.to_string());
                i += 1;
            }
        }
    }

    let Some(elf) = elf_path else {
        eprintln!("error: missing ELF file for isa-check\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };

    let out = probare_cli::isa_check::run_isa_check(&elf, &isa);
    if out.valid {
        println!(
            "✓ ISA CHECK VALID ({isa}): {} instructions verified",
            out.instructions
        );
        ExitCode::SUCCESS
    } else {
        eprintln!("✗ ISA CHECK FAILED ({isa}): {}", out.reason);
        ExitCode::from(exit::REFUTED)
    }
}

fn run_verify_cmd(args: &[String]) -> ExitCode {
    let mut target: Option<std::path::PathBuf> = None;
    let mut profile = probare_scan::FlagProfile::GenericMake;
    let mut max_ram_mb: u64 = probare_scan::DEFAULT_MAX_RAM_MB;
    let mut report_format = probare_report::ReportFormat::Sarif;
    let mut output_dir: Option<std::path::PathBuf> = None;
    let mut resume = false;
    let mut fetch_dedup = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --profile");
                    return ExitCode::from(exit::USAGE);
                }
                match probare_scan::FlagProfile::from_cli_str(&args[i + 1]) {
                    Ok(p) => profile = p,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            arg if arg.starts_with("--profile=") => {
                match probare_scan::FlagProfile::from_cli_str(&arg["--profile=".len()..]) {
                    Ok(p) => profile = p,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 1;
            }
            "--max-ram-mb" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --max-ram-mb");
                    return ExitCode::from(exit::USAGE);
                }
                match args[i + 1].parse::<u64>() {
                    Ok(v) if v >= 128 => max_ram_mb = v,
                    _ => {
                        eprintln!("error: --max-ram-mb must be an integer >= 128");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            arg if arg.starts_with("--max-ram-mb=") => {
                match arg["--max-ram-mb=".len()..].parse::<u64>() {
                    Ok(v) if v >= 128 => max_ram_mb = v,
                    _ => {
                        eprintln!("error: --max-ram-mb must be an integer >= 128");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 1;
            }
            "--report-format" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --report-format");
                    return ExitCode::from(exit::USAGE);
                }
                match probare_report::ReportFormat::from_cli_str(&args[i + 1]) {
                    Ok(f) => report_format = f,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            arg if arg.starts_with("--report-format=") => {
                match probare_report::ReportFormat::from_cli_str(&arg["--report-format=".len()..]) {
                    Ok(f) => report_format = f,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 1;
            }
            "--output" | "-o" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --output");
                    return ExitCode::from(exit::USAGE);
                }
                output_dir = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            arg if arg.starts_with("--output=") => {
                output_dir = Some(std::path::PathBuf::from(&arg["--output=".len()..]));
                i += 1;
            }
            "--resume" => {
                resume = true;
                i += 1;
            }
            "--fetch-dedup" => {
                fetch_dedup = true;
                i += 1;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            path => {
                if target.is_some() {
                    eprintln!("error: multiple targets provided to verify");
                    return ExitCode::from(exit::USAGE);
                }
                target = Some(std::path::PathBuf::from(path));
                i += 1;
            }
        }
    }

    let Some(target_path) = target else {
        eprintln!("error: missing <repo_or_dir> argument for verify\n{USAGE}");
        return ExitCode::from(exit::USAGE);
    };

    let out_dir = output_dir.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("probare_verify_out_{}", std::process::id()))
    });

    let opts = probare_cli::verify::VerifyCliOptions {
        target: target_path,
        profile,
        max_ram_mb,
        report_format,
        output_dir: out_dir,
        resume,
        fetch_dedup,
    };

    match probare_cli::verify::run_verify_pipeline(&opts) {
        Ok(summary) => {
            println!("✓ probare verify completed (deterministic / LLM-free)");
            println!("  Discovered : {} files", summary.files_discovered);
            println!("  Cached     : {} files (--resume)", summary.files_resumed_cached);
            println!(
                "  Processed  : {} files across {} recycled worker(s)",
                summary.files_processed_now, summary.worker_batches_run
            );
            println!(
                "  Skipped    : {} skipped(missing_headers)",
                summary.files_skipped_missing_headers
            );
            println!(
                "  Peak RSS   : {} MiB (limit {} MiB)",
                summary.peak_worker_rss_kb.div_ceil(1024),
                max_ram_mb
            );
            println!("  Findings   : {}", summary.findings_count);
            println!(
                "  Report     : {}",
                summary.audit_bundle.primary_report_path.display()
            );
            println!(
                "  PCH v3     : {}",
                summary.audit_bundle.pch_v3_path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: probare verify failed: {e}");
            ExitCode::from(exit::ERROR)
        }
    }
}

fn run_verify_worker_cmd(args: &[String]) -> ExitCode {
    let mut batch: Option<std::path::PathBuf> = None;
    let mut result: Option<std::path::PathBuf> = None;
    let mut profile = probare_scan::FlagProfile::GenericMake;
    let mut max_ram_mb: u64 = probare_scan::DEFAULT_MAX_RAM_MB;
    let mut output_dir: Option<std::path::PathBuf> = None;
    let mut cdb_path: Option<std::path::PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--batch" if i + 1 < args.len() => {
                batch = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--result" if i + 1 < args.len() => {
                result = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--profile" if i + 1 < args.len() => {
                if let Ok(p) = probare_scan::FlagProfile::from_cli_str(&args[i + 1]) {
                    profile = p;
                }
                i += 2;
            }
            "--max-ram-mb" if i + 1 < args.len() => {
                if let Ok(v) = args[i + 1].parse::<u64>() {
                    max_ram_mb = v;
                }
                i += 2;
            }
            "--output" if i + 1 < args.len() => {
                output_dir = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--cdb" if i + 1 < args.len() => {
                cdb_path = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let (Some(batch_p), Some(result_p), Some(out_p)) = (batch, result, output_dir) else {
        eprintln!("error: _verify-worker requires --batch, --result, and --output");
        return ExitCode::from(exit::USAGE);
    };

    match probare_cli::verify::run_verify_worker(
        &batch_p,
        &result_p,
        profile,
        max_ram_mb,
        &out_p,
        cdb_path.as_deref(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: _verify-worker failed: {e}");
            ExitCode::from(exit::ERROR)
        }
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
        assert_eq!(
            run_verify_ll(&[
                "--func".into(),
                "foo,bar".into(),
                "--max-size".into(),
                "65536".into(),
                "/nonexistent/x.ll".into()
            ]),
            ExitCode::from(exit::ERROR)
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
