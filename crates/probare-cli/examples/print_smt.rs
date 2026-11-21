//! CLI example that prints DAG-compressed SMT-LIB2 queries for an `.ll` file.

use std::process::ExitCode;

use probare_llvm::{lower_function, parse_module};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: print_smt <input.ll>");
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
        println!("Solving ob {i}...");
        let mut all_hyps = ob.hypotheses.to_vec();
        all_hyps.push(probare_ir::Formula::Not(Box::new(ob.goal.clone())));
        let form = probare_ir::Formula::And(all_hyps);
        let smt_query = probare_solver::emit_probare_formula(&form);
        println!("SMT query:\n{smt_query}");
    }
    ExitCode::SUCCESS
}
