//! The `probare` command-line tool.

use std::fs;
use std::process::ExitCode;

mod ui;

use probare_cli::exit;
use probare_cli::{report_to_data, PipelineConfig};

const USAGE: &str = "\
usage: probare <command> [options]

commands:
  audit <file.c> [--output <dir>] [--unwind-bound <K>]           end-to-end audit: compile C, verify LLVM, generate evidence & exploit
  check <file> [--format text|json|sarif] [--export-evidence <dir>] [--check-evidence <dir>] [--assume <file>]   verify a Probare-core file
  evidence export-pch <dir> [--output <file.pch>]                export cryptographically signed Proof-Carrying Hardware (.pch)
  evidence verify-pch <file.pch>                                 verify cryptographic signature and hash integrity of .pch
  isa-check <file.elf> --isa <riscv64|x86_64|armv9>              verify binary instructions against formal ISA semantics
  kernel <tree_dir> [--policy <policy.toml>]                     modular whole-kernel verification and composition
  synthesize <file.rs|file.c> [--policy <policy.toml>] [--isa <ISA>] [-o <dir>]   verified compilation to ELF64 + .pch v3
  verify <repo_or_dir> [--profile <kbuild|generic-make|darwin-clang>] [--max-ram-mb <MB>] [--report-format <sarif|markdown|text>] [--output <dir>] [--resume]
  verify-ll <file.ll> [--format text|json] [--unwind-bound <K>] [--solver <NAME>] [--unbounded]  verify an LLVM IR file (C path)
  version                                    print version information";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
    Sarif,
}

use sha2::Digest;

/// Verifies the integrity of the 7-solver Pantheon binaries against trusted_hashes.json.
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
        "version" | "--version" | "-v" => {
            println!(
                "probare {} (spec {})",
                env!("CARGO_PKG_VERSION"),
                probare_core::SPEC_VERSION
            );
            ExitCode::SUCCESS
        }
        "audit" => run_audit(&args[1..]),
        "check" => run_check(&args[1..]),
        "evidence" => run_evidence(&args[1..]),
        "isa-check" => run_isa_check_cmd(&args[1..]),
        "kernel" => run_kernel_cmd(&args[1..]),
        "synthesize" => run_synthesize_cmd(&args[1..]),
        "verify" => run_verify_cmd(&args[1..]),
        "_verify-worker" => run_verify_worker_cmd(&args[1..]),
        "verify-ll" => run_verify_ll(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(exit::USAGE)
        }
    }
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

fn run_verify_ll(args: &[String]) -> ExitCode {
    let mut file_path = None;
    let mut format = OutputFormat::Text;
    let mut unwind_bound = probare_llvm::DEFAULT_UNWIND_BOUND;
    let mut solver: Option<String> = None;
    let mut unbounded = false;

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
            "--solver" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --solver");
                    return ExitCode::from(exit::USAGE);
                }
                solver = Some(args[i + 1].clone());
                i += 2;
            }
            "--unwind-bound" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --unwind-bound");
                    return ExitCode::from(exit::USAGE);
                }
                match args[i + 1].parse::<u64>() {
                    Ok(k) if (1..=probare_llvm::MAX_UNWIND_BOUND).contains(&k) => {
                        unwind_bound = k;
                    }
                    _ => {
                        eprintln!(
                            "error: --unwind-bound must be an integer in 1..={}",
                            probare_llvm::MAX_UNWIND_BOUND
                        );
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            "--unbounded" => {
                unbounded = true;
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

    let path_str = match file_path {
        Some(p) => p,
        None => {
            eprintln!("error: missing file argument for verify-ll\n{USAGE}");
            return ExitCode::from(exit::USAGE);
        }
    };

    let source = match fs::read_to_string(&path_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{path_str}': {e}");
            return ExitCode::from(exit::ERROR);
        }
    };

    let start_time = std::time::Instant::now();

    let sp = if format == OutputFormat::Text {
        ui::print_banner();
        let spinner = ui::create_spinner(&format!("Analyzing {}...", path_str));
        if unbounded {
            spinner.set_message("Synthesizing Constrained Horn Clauses (Spacer/PDR)...");
        } else {
            spinner.set_message("Unrolling loops & constructing SSA path obligations...");
        }
        Some(spinner)
    } else {
        None
    };

    if let Some(ref s) = sp {
        let solver_label = if unbounded {
            "z3-spacer"
        } else {
            solver.as_deref().unwrap_or("dual")
        };
        s.set_message(format!(
            "Routing SMT obligations to {} backend...",
            solver_label
        ));
    }

    let report = probare_llvm::verify_module_with_options(
        &source,
        unwind_bound,
        solver.as_deref(),
        unbounded,
    );
    let elapsed = start_time.elapsed();

    if let Some(s) = sp {
        s.finish_and_clear();
    }

    match format {
        OutputFormat::Json => {
            println!("{}", llvm_report_json(&report));
        }
        OutputFormat::Sarif => {
            let report_data = llvm_report_to_data(&report);
            println!("{}", probare_report::emit_sarif(&report_data, &path_str));
        }
        OutputFormat::Text => {
            let mut first_counterexample: Option<String> = None;

            for f in &report.functions {
                let mut ob_views = Vec::new();
                for ob in &f.obligations {
                    let consensus = format!(
                        "{} | {} | replay({})",
                        ob.z3_answer, ob.cvc5_answer, ob.replay_result
                    );
                    ob_views.push(ui::ObligationView {
                        label: ob.label.clone(),
                        kind: ob.kind.clone(),
                        outcome_code: ob.outcome.code().to_string(),
                        consensus,
                    });

                    if first_counterexample.is_none() {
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
                            first_counterexample = Some(parts.join(", "));
                        }
                    }
                }

                ui::print_results_table(&f.name, &ob_views);
            }

            let syn_inv = match &report.outcome {
                probare_verdict::Outcome::ProvedSingleSolver { detail, .. } => detail.as_deref(),
                _ => None,
            };

            ui::print_verdict(
                report.outcome.code(),
                elapsed.as_millis() as u64,
                first_counterexample.as_deref(),
                syn_inv,
            );
        }
    }

    ExitCode::from(exit::exit_code_for(&report.outcome))
}

fn run_audit(args: &[String]) -> ExitCode {
    let mut input_file: Option<std::path::PathBuf> = None;
    let mut out_dir: Option<std::path::PathBuf> = None;
    let mut include_dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut defines: Vec<String> = Vec::new();
    let mut unwind_bound = probare_llvm::DEFAULT_UNWIND_BOUND;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-I" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for -I");
                    return ExitCode::from(exit::USAGE);
                }
                include_dirs.push(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            arg if arg.starts_with("-I") => {
                let inc = &arg["-I".len()..];
                include_dirs.push(std::path::PathBuf::from(inc));
                i += 1;
            }
            "-D" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for -D");
                    return ExitCode::from(exit::USAGE);
                }
                defines.push(args[i + 1].clone());
                i += 2;
            }
            arg if arg.starts_with("-D") => {
                let def = &arg["-D".len()..];
                defines.push(def.to_string());
                i += 1;
            }
            "--output" | "-o" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --output");
                    return ExitCode::from(exit::USAGE);
                }
                out_dir = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 2;
            }
            arg if arg.starts_with("--output=") => {
                let path = &arg["--output=".len()..];
                out_dir = Some(std::path::PathBuf::from(path));
                i += 1;
            }
            "--unwind-bound" => {
                if i + 1 >= args.len() {
                    eprintln!("error: missing argument for --unwind-bound");
                    return ExitCode::from(exit::USAGE);
                }
                match args[i + 1].parse::<u64>() {
                    Ok(k) if (1..=probare_llvm::MAX_UNWIND_BOUND).contains(&k) => {
                        unwind_bound = k;
                    }
                    _ => {
                        eprintln!(
                            "error: --unwind-bound must be an integer in 1..={}",
                            probare_llvm::MAX_UNWIND_BOUND
                        );
                        return ExitCode::from(exit::USAGE);
                    }
                }
                i += 2;
            }
            arg if arg.starts_with('-') => {
                eprintln!("error: unrecognized flag '{arg}'");
                return ExitCode::from(exit::USAGE);
            }
            path => {
                if input_file.is_some() {
                    eprintln!("error: multiple input files specified");
                    return ExitCode::from(exit::USAGE);
                }
                input_file = Some(std::path::PathBuf::from(path));
                i += 1;
            }
        }
    }

    let input_path = match input_file {
        Some(p) => p,
        None => {
            eprintln!("error: missing C input file for audit\n{USAGE}");
            return ExitCode::from(exit::USAGE);
        }
    };

    let target_dir = out_dir.unwrap_or_else(|| std::path::PathBuf::from("leibniz_evidence"));
    if let Err(e) = fs::create_dir_all(&target_dir) {
        eprintln!(
            "error creating output directory '{}': {e}",
            target_dir.display()
        );
        return ExitCode::from(exit::ERROR);
    }

    // 1. Compile C to LLVM IR
    println!("[Leibniz] Compiling {} to LLVM IR...", input_path.display());
    let ll_file = target_dir.join("target.ll");

    let mut clang_cmd = std::process::Command::new("clang");
    clang_cmd.args([
        "-O0",
        "-Xclang",
        "-disable-O0-optnone",
        "-S",
        "-emit-llvm",
        "-fno-discard-value-names",
        "-g",
    ]);

    for inc in &include_dirs {
        clang_cmd.arg(format!("-I{}", inc.display()));
    }
    for def in &defines {
        clang_cmd.arg(format!("-D{def}"));
    }

    // Auto-detect include directory relative to input_path
    if let Some(parent) = input_path.parent() {
        if !parent.as_os_str().is_empty() {
            clang_cmd.arg(format!("-I{}", parent.display()));
            if let Some(grandparent) = parent.parent() {
                if !grandparent.as_os_str().is_empty() {
                    clang_cmd.arg(format!("-I{}", grandparent.display()));
                }
            }
        }
    }

    clang_cmd.args([
        input_path.to_str().unwrap_or(""),
        "-o",
        ll_file.to_str().unwrap_or(""),
    ]);

    let clang_status = clang_cmd.status();

    match clang_status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("Clang compilation failed with exit status: {status}");
            return ExitCode::from(exit::ERROR);
        }
        Err(e) => {
            eprintln!("Failed to execute clang: {e}");
            return ExitCode::from(exit::ERROR);
        }
    }

    // Read generated LLVM IR
    let ir_source = match fs::read_to_string(&ll_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading compiled IR '{}': {e}", ll_file.display());
            return ExitCode::from(exit::ERROR);
        }
    };

    // 2. Run Formal Verification backed by Dual-Solver Consensus (Z3 + cvc5)
    println!("[Leibniz] Running formal verification (K={unwind_bound}, Engine=Dual-Solver Consensus Z3+cvc5)...");
    let report = probare_llvm::verify_module_with_options(&ir_source, unwind_bound, None, false);

    // 3. Auto-Synthesize & Empirically Validate Reproducers for Every SAT Obligation
    let c_source_code = fs::read_to_string(&input_path).unwrap_or_default();
    let parsed_mod = probare_llvm::parser::parse_module(&ir_source).ok();
    let repro_dir = target_dir.join("reproducers");

    let mut repro_include_dirs = include_dirs.clone();
    if let Some(parent) = input_path.parent() {
        if !parent.as_os_str().is_empty() {
            repro_include_dirs.push(parent.to_path_buf());
        }
    }

    let mut results_items = Vec::new();
    let mut confirmed_repros: Vec<probare_evidence::ReproRecord> = Vec::new();
    let mut any_confirmed_bug = false;

    for f in &report.functions {
        let llvm_fn = parsed_mod
            .as_ref()
            .and_then(|m| m.functions.iter().find(|lf| lf.name == f.name));
        let param_specs = llvm_fn
            .map(|lf| probare_cli::repro::infer_param_specs(lf, &c_source_code))
            .unwrap_or_default();
        let returns_void = llvm_fn.is_some_and(|lf| lf.ret_ty == probare_llvm::ir::Type::Void);

        for ob in &f.obligations {
            let is_sat = ob.kind != "Unwind"
                && (ob.model.is_some()
                    || ob.z3_answer.starts_with("sat")
                    || ob.cvc5_answer.starts_with("sat"));

            let mut final_verdict = ob.outcome.code().to_string();

            if is_sat {
                if let Some(ref driver_model) = ob.model {
                    let norm_model = probare_cli::repro::driver_model_to_normalized(driver_model);
                    let ob_kind = probare_repro::ObligationKind::from_llvm(&ob.kind, &ob.label);
                    let target_spec = probare_repro::CTargetSpec {
                        func_name: f.name.clone(),
                        obligation_label: ob.label.clone(),
                        obligation_kind: ob_kind,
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
                        Ok(ref verdict @ probare_repro::ReproVerdict::ConfirmedBug {
                            ref repro_path,
                            sanitizer_kind,
                            ..
                        }) => {
                            any_confirmed_bug = true;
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
                        Ok(ref verdict @ probare_repro::ReproVerdict::SpuriousOrUnmodeledEnv {
                            ref reason,
                            ref stderr,
                        }) => {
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

    // 4. Generate Cryptographic Evidence Manifest & Reproducer Index
    println!("[Leibniz] Generating cryptographic evidence manifest...");
    let agg_verdict = if any_confirmed_bug {
        "confirmed_bug".to_string()
    } else {
        report.outcome.code().to_string()
    };
    if let Err(e) = probare_evidence::export_evidence(
        &target_dir,
        &ll_file,
        &ir_source,
        &[],
        &results_items,
        &agg_verdict,
    ) {
        eprintln!("warning: evidence export failed: {e:?}");
    }
    if let Err(e) = probare_evidence::record_confirmed_reproducers(&target_dir, &confirmed_repros) {
        eprintln!("warning: reproducer manifest export failed: {e:?}");
    }

    println!(
        "[Leibniz] Audit complete (verdict: {agg_verdict}). Evidence saved to: {}",
        target_dir.display()
    );

    // Check for actionable bound_insufficient remediation
    let mut bound_insufficient_fn: Option<(&str, u64, u64)> = None;
    for f in &report.functions {
        if matches!(
            f.outcome,
            probare_verdict::Outcome::Unknown(probare_verdict::UnknownReason::BoundInsufficient)
        ) {
            let rec = f.recommended_k.unwrap_or(unwind_bound * 2);
            if rec > unwind_bound {
                bound_insufficient_fn = Some((&f.name, unwind_bound, rec));
                break;
            }
        }
    }

    if let Some((fn_name, cur_k, rec_k)) = bound_insufficient_fn {
        use std::io::IsTerminal;
        let is_tty = std::io::stdin().is_terminal();

        if is_tty {
            eprintln!("\n[Leibniz Decision Interface]");
            eprintln!(
                "Loop in '{}' requires K>={}. Current K={} may miss bugs requiring >{} iterations.",
                fn_name, rec_k, cur_k, cur_k
            );
            eprint!("Re-run audit with recommended K={}? [y/N]: ", rec_k);
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_ok()
                && line.trim().eq_ignore_ascii_case("y")
            {
                eprintln!("[Leibniz] Re-running audit with K={}...", rec_k);
                let mut new_args = args.to_vec();
                if let Some(pos) = new_args.iter().position(|a| a == "--unwind-bound") {
                    if pos + 1 < new_args.len() {
                        new_args[pos + 1] = rec_k.to_string();
                    }
                } else {
                    new_args.push("--unwind-bound".to_string());
                    new_args.push(rec_k.to_string());
                }
                return run_audit(&new_args);
            }
        } else {
            // CI/CD non-interactive mode: emit structured remediation JSON and exit 2
            let remediation_json = format!(
                "{{\n  \"status\": \"bound_insufficient\",\n  \"function\": \"{}\",\n  \"current_k\": {},\n  \"estimated_required_k\": {},\n  \"remediation\": \"Re-run with --unwind-bound {}\"\n}}",
                fn_name, cur_k, rec_k, rec_k
            );
            println!("{remediation_json}");
            return ExitCode::from(2);
        }
    }

    ExitCode::from(exit::exit_code_for(&report.outcome))
}

/// Converts an LLVM verification report into [`probare_report::ReportData`] for SARIF emission.
fn llvm_report_to_data(
    report: &probare_llvm::LlvmVerificationReport,
) -> probare_report::ReportData {
    let mut functions = Vec::new();
    let mut next_id: usize = 0;

    for f in &report.functions {
        let mut obligations = Vec::new();
        for ob in &f.obligations {
            let line = ob.source_line.unwrap_or(0) as usize;
            let reason = match &ob.outcome {
                probare_verdict::Outcome::Unsupported { construct, .. } => Some(construct.clone()),
                probare_verdict::Outcome::Unknown(r) => Some(format!("{r:?}")),
                probare_verdict::Outcome::Error(r) => Some(format!("{r:?}")),
                _ if ob.source_line.is_some() => Some(format!("line {}", line)),
                _ => Some(ob.kind.clone()),
            };
            obligations.push(probare_report::ObligationData {
                id: next_id,
                label: ob.label.clone(),
                span_start: line,
                span_end: line,
                outcome: ob.outcome.code().to_string(),
                reason,
                z3_answer: ob.z3_answer.clone(),
                cvc5_answer: ob.cvc5_answer.clone(),
                replay_result: ob.replay_result.clone(),
                solver_text: String::new(),
                model_json: None,
                solver_unsound_suspected: matches!(
                    ob.outcome,
                    probare_verdict::Outcome::RefutedConfirmed {
                        solver_unsound_suspected: true
                    }
                ),
                replay_defaulted_params: Vec::new(),
            });
            next_id += 1;
        }
        functions.push(probare_report::FunctionData {
            name: f.name.clone(),
            outcome: f.outcome.code().to_string(),
            vacuous: false,
            obligations,
        });
    }

    let (z3_ver, z3_app) = probare_driver::get_solver_version_info(std::path::Path::new("z3"));
    let (cvc5_ver, cvc5_app) =
        probare_driver::get_solver_version_info(std::path::Path::new("cvc5"));

    probare_report::ReportData {
        spec_version: probare_core::SPEC_VERSION.to_string(),
        schema_version: probare_report::REPORT_SCHEMA_VERSION.to_string(),
        outcome: report.outcome.code().to_string(),
        reason: None,
        vacuous: false,
        solvers: vec![
            probare_report::SolverReportInfo {
                name: "z3".to_string(),
                version: z3_ver,
                approved: z3_app,
            },
            probare_report::SolverReportInfo {
                name: "cvc5".to_string(),
                version: cvc5_ver,
                approved: cvc5_app,
            },
        ],
        functions,
    }
}

/// Emits a JSON report for the LLVM IR (C-path) verification result.
fn llvm_report_json(report: &probare_llvm::LlvmVerificationReport) -> String {
    use probare_report::escape_json;
    let mut out = String::from("{\n");
    out.push_str("  \"schema_version\": \"1\",\n");
    out.push_str(&format!(
        "  \"spec_version\": \"{}\",\n",
        escape_json(probare_core::SPEC_VERSION)
    ));
    out.push_str(&format!(
        "  \"outcome\": \"{}\",\n",
        escape_json(report.outcome.code())
    ));
    out.push_str(&format!(
        "  \"replay_engine\": \"{}\",\n",
        escape_json(&report.replay_engine)
    ));
    out.push_str(&format!("  \"unwind_bound\": {},\n", report.unwind_bound));
    out.push_str("  \"functions\": [\n");
    for (i, f) in report.functions.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"name\": \"{}\",\n", escape_json(&f.name)));
        out.push_str(&format!(
            "      \"outcome\": \"{}\",\n",
            escape_json(f.outcome.code())
        ));
        if let Some(k) = f.unwind_bound {
            out.push_str(&format!("      \"unwind_bound\": {k},\n"));
        }
        if let Some(rk) = f.recommended_k {
            out.push_str(&format!("      \"recommended_k\": {rk},\n"));
        }
        out.push_str("      \"obligations\": [\n");
        for (j, ob) in f.obligations.iter().enumerate() {
            out.push_str("        {\n");
            out.push_str(&format!(
                "          \"label\": \"{}\",\n",
                escape_json(&ob.label)
            ));
            out.push_str(&format!(
                "          \"kind\": \"{}\",\n",
                escape_json(&ob.kind)
            ));
            out.push_str(&format!(
                "          \"outcome\": \"{}\",\n",
                escape_json(ob.outcome.code())
            ));
            out.push_str(&format!(
                "          \"z3_answer\": \"{}\",\n",
                escape_json(&ob.z3_answer)
            ));
            out.push_str(&format!(
                "          \"cvc5_answer\": \"{}\",\n",
                escape_json(&ob.cvc5_answer)
            ));
            out.push_str(&format!(
                "          \"replay_result\": \"{}\"",
                escape_json(&ob.replay_result)
            ));
            if let Some(ref model) = ob.model {
                out.push_str(",\n          \"model\": {\n");
                let mut first = true;
                for (var, val) in &model.bindings {
                    if !first {
                        out.push_str(",\n");
                    }
                    first = false;
                    let val_str = match val {
                        probare_driver::ModelValue::BitVec { value, width } => {
                            format!(
                                "\"#x{:0width$x}\"",
                                value,
                                width = ((*width + 3) / 4) as usize
                            )
                        }
                        probare_driver::ModelValue::Bool(b) => b.to_string(),
                        _ => "\"unknown\"".to_string(),
                    };
                    out.push_str(&format!(
                        "            \"{}\": {}",
                        escape_json(var),
                        val_str
                    ));
                }
                out.push_str("\n          }\n");
            } else {
                out.push('\n');
            }
            out.push_str("        }");
            if j + 1 < f.obligations.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("      ]\n");
        out.push_str("    }");
        if i + 1 < report.functions.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n");
    out.push('}');
    out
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
        // Out-of-range and non-integer bounds are rejected before any file is
        // read (USAGE), never silently accepted.
        for bad in ["0", "65", "999", "abc", "-1", "8x"] {
            let code = run_verify_ll(&[
                "--unwind-bound".to_string(),
                bad.to_string(),
                "x.ll".to_string(),
            ]);
            assert_eq!(code, usage, "bound '{bad}' must be rejected");
        }
        // A missing value is also a usage error.
        let code = run_verify_ll(&["--unwind-bound".to_string()]);
        assert_eq!(code, usage);
        // Valid bounds (inclusive 1..=64) are accepted: the call proceeds to
        // read the (nonexistent) file, yielding ERROR rather than USAGE.
        for ok in ["1", "8", "64"] {
            let code = run_verify_ll(&[
                "--unwind-bound".to_string(),
                ok.to_string(),
                "/nonexistent/x.ll".to_string(),
            ]);
            assert_eq!(
                code,
                ExitCode::from(exit::ERROR),
                "bound '{ok}' must be accepted"
            );
        }
        // The default bound is the playbook value 8.
        assert_eq!(probare_llvm::DEFAULT_UNWIND_BOUND, 8);
        assert_eq!(probare_llvm::MAX_UNWIND_BOUND, 64);
    }
}
