//! CLI example that extracts SMT-LIB2 obligation files for an `io_uring` SSA `.ll` module.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use probare_llvm::{lower_function, parse_module};
use probare_smt::emit_query;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let ll_path = args
        .get(1)
        .cloned()
        .or_else(|| std::env::var("PROBARE_URING_LL").ok())
        .unwrap_or_else(|| "hunt_ssa.ll".to_string());
    let out_dir = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("uring_smt"));
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("error creating '{}': {e}", out_dir.display());
        return ExitCode::from(20);
    }
    let src = match fs::read_to_string(&ll_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{ll_path}': {e}");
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
    for f in &module.functions {
        let lowered = match lower_function(f, &module) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("skipping '{}': {e}", f.name);
                continue;
            }
        };
        println!(
            "Function {} obligations: {}",
            f.name,
            lowered.obligations.len()
        );
        for (i, ob) in lowered.obligations.iter().enumerate() {
            let smt = emit_query(&ob.hypotheses, &ob.goal);
            let filename = out_dir.join(format!("{}_{}.smt2", f.name, i));
            if let Err(e) = fs::write(&filename, &smt) {
                eprintln!("error writing '{}': {e}", filename.display());
                return ExitCode::from(20);
            }
        }
    }
    ExitCode::SUCCESS
}
