//! `probare-fuzz` CLI (`map | run | triage | audit`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use probare_fuzz::config::{
    CliOverrides, FuzzConfig, EXIT_ERROR, EXIT_PROVED, EXIT_REFUTED, EXIT_UNKNOWN, EXIT_USAGE,
};
use probare_fuzz::map::build_map_with_includes;
use probare_fuzz::pch_fuzz::verify_fuzz_pch;
use probare_fuzz::run::{audit_target_c, run_fuzz_session};
use probare_fuzz::seeds::synthesize_seeds;
use probare_fuzz::triage::triage_crashes_with_harness;

/// Directed hybrid verification, fuzzing, exploit synthesis, and `.pch` v2 CLI.
#[derive(Debug, Parser)]
#[command(
    name = "probare-fuzz",
    version,
    about = "Directed hybrid verification + SMT-guided fuzzing + exploit synthesis + .pch v2 certificates"
)]
struct Cli {
    /// Path to `probare.toml` configuration file.
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Map solver concurrency.
    #[arg(long, global = true)]
    parallel: Option<usize>,

    /// Number of parallel AFL++ instances.
    #[arg(long = "fuzz-cores", global = true)]
    fuzz_cores: Option<usize>,

    /// Host RAM budget in GiB.
    #[arg(long, global = true)]
    ram: Option<usize>,

    /// Comma-separated list of SMT solvers (e.g. `z3,cvc5`).
    #[arg(long, global = true)]
    solvers: Option<String>,

    /// Loop unrolling bound K.
    #[arg(short = 'k', long = "k", global = true)]
    k: Option<u32>,

    /// Fuzzing duration in seconds (`>= 60`).
    #[arg(long, global = true)]
    time: Option<u64>,

    /// Disable AddressSanitizer when compiling harnesses.
    #[arg(long = "no-asan", global = true)]
    no_asan: bool,

    /// Use AVX-512 fast path during wide bit-vector replay.
    #[arg(long, global = true)]
    avx512: bool,

    /// Suppress progress output, printing only final summary.
    #[arg(long, global = true)]
    quiet: bool,

    /// Verbose logging (log every SMT query and solver call).
    #[arg(long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Build dual-solver basic-block map (`probare_map.json`) and initial Z3 seeds.
    Map {
        /// Target `.ll` or `.c` path.
        #[arg(short = 't', long)]
        target: PathBuf,
        /// Target function name.
        #[arg(short = 'f', long)]
        func: String,
        /// Output directory.
        #[arg(short = 'o', long, default_value = "./probare_map")]
        out: PathBuf,
        /// Optional C `-I` include directories.
        #[arg(short = 'I', long = "include")]
        includes: Vec<PathBuf>,
    },
    /// Run full directed fuzzing campaign against a compiled harness binary.
    Run {
        /// Target `.ll` or `.c` path.
        #[arg(short = 't', long)]
        target: PathBuf,
        /// Target function name.
        #[arg(short = 'f', long)]
        func: String,
        /// Compiled fuzz harness executable.
        #[arg(long)]
        harness: PathBuf,
        /// Custom `afl-fuzz` binary path.
        #[arg(long)]
        afl: Option<String>,
        /// Custom `libprobare_mutator.so` path.
        #[arg(long)]
        mutator: Option<String>,
        /// Output directory.
        #[arg(short = 'o', long, default_value = "./fuzz_results")]
        out: PathBuf,
        /// Optional C `-I` include directories.
        #[arg(short = 'I', long = "include")]
        includes: Vec<PathBuf>,
    },
    /// Replay, confirm, minimize, synthesize `exploit.c`, and emit `.pch` v2 for crashes.
    Triage {
        /// Directory containing crash inputs.
        #[arg(short = 'c', long)]
        crashes: PathBuf,
        /// Target `.ll` or `.c` path.
        #[arg(short = 't', long)]
        target: PathBuf,
        /// Target function name.
        #[arg(short = 'f', long)]
        func: String,
        /// Optional compiled sanitizer harness binary.
        #[arg(long)]
        harness: Option<PathBuf>,
        /// Output directory.
        #[arg(short = 'o', long, default_value = "./triage_results")]
        out: PathBuf,
        /// Optional C `-I` include directories.
        #[arg(short = 'I', long = "include")]
        includes: Vec<PathBuf>,
    },
    /// All-in-one C audit: harness generation + Clang ASan + map + seeds + fuzz + triage + `.pch` v2.
    Audit {
        /// Target `.c` path (supports `--target <file.c>` or positional `<file.c>`).
        #[arg(short = 't', long = "target", value_name = "FILE_C")]
        target_flag: Option<PathBuf>,
        /// Positional target `.c` path (when `--target` is omitted).
        #[arg(value_name = "TARGET_C")]
        target_pos: Option<PathBuf>,
        /// Target C function name.
        #[arg(short = 'f', long)]
        func: String,
        /// Output directory.
        #[arg(short = 'o', long, default_value = "./audit_results")]
        out: PathBuf,
        /// Optional C `-I` include directories.
        #[arg(short = 'I', long = "include")]
        includes: Vec<PathBuf>,
    },
    /// Verify a `.pch` v2 certificate bundle.
    VerifyPch {
        /// Path to `.pch` certificate file.
        pch: PathBuf,
        /// Optional Ed25519 key file or hex string.
        #[arg(long)]
        key: Option<String>,
    },
}

fn init_tracing(quiet: bool, verbose: bool) {
    let default_level = if quiet {
        "error"
    } else if verbose {
        "debug"
    } else {
        "info"
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default_level));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .without_time()
        .try_init();
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let kind = e.kind();
            let _ = e.print();
            return match kind {
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
                    ExitCode::from(EXIT_PROVED)
                }
                _ => ExitCode::from(EXIT_USAGE),
            };
        }
    };

    init_tracing(cli.quiet, cli.verbose);

    let parsed_solvers = cli.solvers.as_ref().map(|s| {
        s.split(',')
            .map(|tok| tok.trim().to_string())
            .filter(|tok| !tok.is_empty())
            .collect::<Vec<_>>()
    });

    let overrides = CliOverrides {
        k: cli.k,
        time: cli.time,
        map_parallel: cli.parallel,
        fuzz_cores: cli.fuzz_cores,
        ram_budget: cli.ram,
        solvers: parsed_solvers,
        no_asan: cli.no_asan,
        avx512: cli.avx512,
        quiet: cli.quiet,
        verbose: cli.verbose,
        afl_path: None,
        mutator_path: None,
    };

    let enforce_min_time = matches!(cli.command, Commands::Run { .. } | Commands::Audit { .. });
    let mut cfg =
        match FuzzConfig::load_and_merge(cli.config.as_deref(), &overrides, enforce_min_time) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("usage/configuration error: {e:#}");
                return ExitCode::from(EXIT_USAGE);
            }
        };

    match execute_command(cli.command, &mut cfg).await {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

async fn execute_command(command: Commands, cfg: &mut FuzzConfig) -> anyhow::Result<u8> {
    match command {
        Commands::Map {
            target,
            func,
            out,
            includes,
        } => {
            fs::create_dir_all(&out)?;
            let target_str = target.display().to_string();
            let map =
                build_map_with_includes(&target_str, &func, cfg.k, &includes, Some(&out)).await?;
            let seeds_dir = out.join("seeds");
            let seeds = synthesize_seeds(&map, &seeds_dir).await?;
            if !cfg.quiet {
                println!(
                    "[Probare-Fuzz] Mapped {}() -> {} blocks ({} PROVED, {} UNKNOWN, {} REFUTED) | {} seeds -> {}",
                    map.function,
                    map.total_blocks,
                    map.pruned_block_ids.len(),
                    map.unknown_block_ids.len(),
                    map.refuted_block_ids.len(),
                    seeds.len(),
                    out.display()
                );
            }
            if !map.refuted_block_ids.is_empty() {
                Ok(EXIT_REFUTED)
            } else if !map.unknown_block_ids.is_empty() {
                Ok(EXIT_UNKNOWN)
            } else {
                Ok(EXIT_PROVED)
            }
        }
        Commands::Run {
            target,
            func,
            harness,
            afl,
            mutator,
            out,
            includes,
        } => {
            cfg.target_ll = target.display().to_string();
            cfg.func_name = func;
            cfg.harness_binary = harness.display().to_string();
            cfg.output_dir = out.display().to_string();
            cfg.include_dirs = includes;
            if let Some(a) = afl {
                cfg.afl_path = a;
                cfg.explicit_afl = true;
            }
            if let Some(m) = mutator {
                cfg.mutator_path = m;
            }

            let report = run_fuzz_session(cfg).await?;
            if !cfg.quiet {
                println!(
                    "[Probare-Fuzz] Engine={} | Blocks={} ({} pruned, {} unknown, {} refuted) | Seeds={} | Confirmed crashes={}/{}",
                    report.engine,
                    report.total_blocks,
                    report.pruned_blocks,
                    report.unknown_blocks,
                    report.refuted_blocks,
                    report.seeds_count,
                    report.confirmed_crashes,
                    report.crashes_found
                );
            }
            Ok(report.exit_code)
        }
        Commands::Triage {
            crashes,
            target,
            func,
            harness,
            out,
            includes,
        } => {
            let target_str = target.display().to_string();
            let results = triage_crashes_with_harness(
                &crashes,
                &target_str,
                &func,
                cfg.k,
                harness.as_deref(),
                &includes,
                &out,
            )
            .await?;
            let confirmed = results.iter().filter(|r| r.confirmed).count();
            if !cfg.quiet {
                println!(
                    "[Probare-Fuzz] Triaged {} crashes ({} confirmed) -> {}",
                    results.len(),
                    confirmed,
                    out.display()
                );
            }
            if confirmed > 0 {
                Ok(EXIT_REFUTED)
            } else {
                Ok(EXIT_PROVED)
            }
        }
        Commands::Audit {
            target_flag,
            target_pos,
            func,
            out,
            includes,
        } => {
            let Some(target) = target_flag.or(target_pos) else {
                eprintln!(
                    "usage error: missing target .c file (pass --target <file.c> or <file.c>)"
                );
                return Ok(EXIT_USAGE);
            };
            cfg.func_name = func;
            cfg.output_dir = out.display().to_string();
            cfg.include_dirs = includes;

            let outcome = audit_target_c(cfg, &target).await?;
            if !cfg.quiet {
                match outcome.session.exit_code {
                    EXIT_PROVED => {
                        println!(
                            "✓ PROVED — dual-solver consensus (Z3 5.1.0 + cvc5 1.4.2)\n  K={}, blocks={} ({} proved)\n  .pch emitted: {:?}\n  Exit: 0",
                            cfg.k,
                            outcome.session.total_blocks,
                            outcome.session.pruned_blocks,
                            outcome.pch_files
                        );
                    }
                    EXIT_REFUTED => {
                        let first_bug = outcome
                            .triage
                            .iter()
                            .find(|r| r.confirmed)
                            .and_then(|r| r.bug_type.as_deref())
                            .unwrap_or("MEMORY_SAFETY");
                        println!(
                            "✗ REFUTED — {} ({} confirmed findings)\n  SARIF: {}\n  .pch emitted: {:?}\n  Exit: 10",
                            first_bug,
                            outcome.session.confirmed_crashes,
                            outcome.sarif_path,
                            outcome.pch_files
                        );
                    }
                    _ => {
                        println!(
                            "? UNKNOWN — {} unproved blocks explored ({} seeds, 0 confirmed crashes)\n  .pch emitted: {:?}\n  Exit: 11",
                            outcome.session.unknown_blocks,
                            outcome.session.seeds_count,
                            outcome.pch_files
                        );
                    }
                }
            }
            Ok(outcome.session.exit_code)
        }
        Commands::VerifyPch { pch, key } => {
            let summary = verify_fuzz_pch(Path::new(&pch), key.as_deref())?;
            println!(
                "✓ VERIFIED ({}B LPCH v2, Ed25519 VALID) | target={} | fn={} | verdict={} | bug={}",
                summary.header_bytes,
                summary.target,
                summary.function,
                summary.verdict,
                summary.bug_type
            );
            match summary.verdict.as_str() {
                "PROVED" => Ok(EXIT_PROVED),
                "REFUTED" => Ok(EXIT_REFUTED),
                _ => Ok(EXIT_UNKNOWN),
            }
        }
    }
}
