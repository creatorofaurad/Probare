//! The `probare` command-line tool.

use std::fs;
use std::process::ExitCode;

use probare_cli::exit;
use probare_cli::{report_to_data, verify_source, PipelineConfig};

const USAGE: &str = "\
usage: probare <command> [options]

commands:
  check <file> [--format text|json|sarif] [--export-evidence <dir>] [--check-evidence <dir>] [--assume <file>]   verify a Probare-core file
  version                                    print version information";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
    Sarif,
}

/// Main entrypoint for the command-line application.
pub fn main() -> ExitCode {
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
        "check" => run_check(&args[1..]),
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

    let mut _active_assumptions = Vec::new();
    if let Some(ref af) = assume_file {
        let toml_str = match fs::read_to_string(af) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error reading assumptions file '{}': {e}", af.display());
                return ExitCode::from(exit::ERROR);
            }
        };
        match probare_assume::parse_assumptions(&toml_str) {
            Ok(a) => _active_assumptions = a,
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
    let report = match verify_source(&source, &config) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("verification error: {e}");
            return ExitCode::from(exit::ERROR);
        }
    };

    let report_data = report_to_data(&report);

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
