//! The `probare` command-line tool.

use std::process::ExitCode;

/// Exit codes are a stable public contract (see ARCHITECTURE.md).
#[allow(dead_code)]
mod exit {
    pub const PROVED: u8 = 0;
    pub const REFUTED: u8 = 10;
    pub const UNKNOWN: u8 = 11;
    pub const ERROR: u8 = 20;
    pub const USAGE: u8 = 64;
}

const USAGE: &str = "usage: probare <command>\n\ncommands:\n  check <file>   verify a Probare-core file (not implemented yet)\n  version        print version information";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version") | Some("--version") => {
            println!(
                "probare {} (spec {})",
                env!("CARGO_PKG_VERSION"),
                probare_core::SPEC_VERSION
            );
            ExitCode::SUCCESS
        }
        Some("check") => {
            eprintln!("probare check: not implemented yet (Gate 2)");
            ExitCode::from(exit::ERROR)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(exit::USAGE)
        }
    }
}
