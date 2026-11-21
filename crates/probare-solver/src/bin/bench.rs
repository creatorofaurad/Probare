//! Microbenchmark comparing Z3 and Bitwuzla latency on bit-vector multiplication obligations.

use std::time::{Duration, Instant};

use probare_solver::bridge::emit_probare_formula;
use probare_solver::run_solver;

#[tokio::main]
async fn main() {
    println!("Building the CUTLASS Workspace Overflow Formula...");

    let formula = probare_ir::Formula::BvULt(
        Box::new(probare_ir::Term::BVMul(
            Box::new(probare_ir::Term::Var(
                "problem_m".into(),
                probare_ir::Sort::BitVec(32),
            )),
            Box::new(probare_ir::Term::Var(
                "split_k".into(),
                probare_ir::Sort::BitVec(32),
            )),
        )),
        Box::new(probare_ir::Term::Var(
            "workspace_limit".into(),
            probare_ir::Sort::BitVec(32),
        )),
    );

    let start_emit = Instant::now();
    let smt_script = emit_probare_formula(&formula);
    let emit_dur = start_emit.elapsed();
    println!("Emission Time: {emit_dur:?}");
    println!("SMT-LIB2 Size: {} bytes", smt_script.len());

    println!("\n--- Racing Z3 vs Bitwuzla ---");

    let start_z3 = Instant::now();
    match run_solver(
        "z3",
        &["-in", "-smt2"],
        &smt_script,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(res_z3) => {
            let z3_dur = start_z3.elapsed();
            let z3_summary = match &res_z3 {
                probare_solver::SolverOutcome::Sat(_) => "Sat",
                probare_solver::SolverOutcome::Unsat
                | probare_solver::SolverOutcome::UnsatWithProof(_) => "Unsat",
                probare_solver::SolverOutcome::Unknown => "Unknown",
                probare_solver::SolverOutcome::Timeout => "Timeout",
            };
            println!("Z3 Time: {z3_dur:?} | Outcome: {z3_summary}");
        }
        Err(e) => eprintln!("Z3 unavailable: {e}"),
    }

    let start_bz = Instant::now();
    match run_solver(
        "bitwuzla",
        &["--lang=smt2"],
        &smt_script,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(res_bz) => {
            let bz_dur = start_bz.elapsed();
            let bz_summary = match &res_bz {
                probare_solver::SolverOutcome::Sat(_) => "Sat",
                probare_solver::SolverOutcome::Unsat
                | probare_solver::SolverOutcome::UnsatWithProof(_) => "Unsat",
                probare_solver::SolverOutcome::Unknown => "Unknown",
                probare_solver::SolverOutcome::Timeout => "Timeout",
            };
            println!("Bitwuzla Time: {bz_dur:?} | Outcome: {bz_summary}");
        }
        Err(e) => eprintln!("Bitwuzla unavailable: {e}"),
    }
}
