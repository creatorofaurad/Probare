//! CLI example running dual-solver bounded verification on an `.ll` target module.

use std::process::ExitCode;

use probare_llvm::verify_module_with_bound;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let ll_path = args
        .get(1)
        .cloned()
        .or_else(|| std::env::var("PROBARE_TARGET_LL").ok())
        .unwrap_or_else(|| "target.ll".to_string());
    let src = match std::fs::read_to_string(&ll_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading '{ll_path}': {e}");
            return ExitCode::from(20);
        }
    };
    let t0 = std::time::Instant::now();
    let rep = verify_module_with_bound(&src, 8);
    println!("Finished in {:?}", t0.elapsed());
    println!("Overall outcome: {}", rep.outcome.code());
    for f in &rep.functions {
        println!("Function: {}", f.name);
        for ob in &f.obligations {
            println!(
                "  Obligation {}: kind={}, outcome={}",
                ob.label,
                ob.kind,
                ob.outcome.code()
            );
            if ob.outcome.code() == "refuted" {
                if let Some(m) = &ob.model {
                    println!("    Counterexample: {m:?}");
                }
            }
        }
    }
    ExitCode::SUCCESS
}
