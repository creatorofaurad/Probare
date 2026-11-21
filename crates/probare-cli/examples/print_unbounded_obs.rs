//! CLI example that prints lowered obligations and hypothesis counts for an `.ll` file.

use std::process::ExitCode;

use probare_llvm::{lower_function, parse_module};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: print_unbounded_obs <input.ll>");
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
        return ExitCode::from(11);
    };
    let lowered = match lower_function(func, &module) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("lower error: {e}");
            return ExitCode::from(20);
        }
    };
    for (i, ob) in lowered.obligations.iter().enumerate() {
        println!("Obligation {i}: label={}, kind={}", ob.label, ob.kind);
        println!("  hyps count: {}", ob.hypotheses.len());
        println!("  goal: {:?}", ob.goal);
    }
    ExitCode::SUCCESS
}
