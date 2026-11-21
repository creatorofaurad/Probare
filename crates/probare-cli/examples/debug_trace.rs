//! Diagnostic CLI example that parses and lowers a single LLVM IR `.ll` file.

use std::process::ExitCode;

use probare_llvm::{lower_function, parse_module};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: debug_trace <input.ll>");
        return ExitCode::from(64);
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{path}': {e}");
            return ExitCode::from(20);
        }
    };
    let module = match parse_module(&src) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("parse error: {e}");
            return ExitCode::from(20);
        }
    };
    let Some(func) = module.functions.first() else {
        eprintln!("module contains no functions");
        return ExitCode::from(11);
    };
    let start = std::time::Instant::now();
    match lower_function(func, &module) {
        Ok(lowered) => {
            println!(
                "Lowered '{}' in {:?}, obligations: {}",
                func.name,
                start.elapsed(),
                lowered.obligations.len()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("lower error: {e}");
            ExitCode::from(20)
        }
    }
}
