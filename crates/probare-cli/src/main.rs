//! The `probare` command-line tool.

use std::fs;
use std::process::ExitCode;

use probare_cli::{report_to_data, verify_source, PipelineConfig};
use probare_verdict::Outcome;

/// Exit codes are a stable public contract (see ARCHITECTURE.md).
pub mod exit {
    /// Property holds; all obligations proved.
    pub const PROVED: u8 = 0;
    /// Counter-example confirmed; property refuted.
    pub const REFUTED: u8 = 10;
    /// Solver or verification inconclusive.
    pub const UNKNOWN: u8 = 11;
    /// Semantic or pipeline error.
    pub const ERROR: u8 = 20;
    /// Usage or invocation error.
    pub const USAGE: u8 = 64;
}

const USAGE: &str = "\
usage: probare <command> [options]

commands:
  check <file> [--format text|json|sarif]   verify a Probare-core file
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
            eprintln!("error: missing file argument for check\n{USAGE}");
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

    match report.outcome {
        Outcome::Proved(_) => ExitCode::from(exit::PROVED),
        Outcome::RefutedConfirmed { .. } | Outcome::Refuted => ExitCode::from(exit::REFUTED),
        Outcome::Unknown(_) | Outcome::PossibleViolation => ExitCode::from(exit::UNKNOWN),
        Outcome::Error(_) | Outcome::Unsupported { .. } | Outcome::SolverDisagreement => {
            ExitCode::from(exit::ERROR)
        }
        _ => ExitCode::from(exit::ERROR),
    }
}
