//! CLI example invoking single-solver advisory verification on an `.ll` file.

use std::process::ExitCode;

use probare_llvm::verify_module_with_solver;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: test_verify_mod <input.ll> [solver]");
        return ExitCode::from(64);
    };
    let solver = args.get(2).map(String::as_str).unwrap_or("z3");
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{path}': {e}");
            return ExitCode::from(20);
        }
    };
    let rep = verify_module_with_solver(&src, 2, Some(solver));
    println!("Outcome: {:?}", rep.outcome);
    ExitCode::SUCCESS
}
