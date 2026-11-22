//! Emits the full lowered `QF_ABV` SMT-LIB2 obligation script (`smt_trace.smt2`)
//! for a target LLVM IR module (`target.ll`) prior to `.pch` v2 cryptographic sealing.

use std::env;
use std::fs;
use std::process::ExitCode;

use probare_llvm::lower::lower_function_with_summaries;
use probare_llvm::{accelerate_or_unroll_function, compute_summaries, parse_module};
use probare_smt::emit_query;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: emit-smt-trace <input.ll> <output.smt2>");
        return ExitCode::from(2);
    }
    let ll_src = match fs::read_to_string(&args[0]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading {}: {e}", args[0]);
            return ExitCode::from(1);
        }
    };
    let module = match parse_module(&ll_src) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error parsing {}: {e:?}", args[0]);
            return ExitCode::from(1);
        }
    };

    let summaries = compute_summaries(&module);
    let mut out = String::from(
        "; Probare Formal Verification Engine — Lowered QF_ABV SMT-LIB2 Obligation Bundle\n\n",
    );
    let mut total_obs = 0usize;

    for func in &module.functions {
        if func.blocks.is_empty() {
            continue;
        }
        let Ok(unrolled) = accelerate_or_unroll_function(func, 8) else {
            continue;
        };
        let Ok(lowered) = lower_function_with_summaries(&unrolled, &module, &summaries) else {
            continue;
        };
        out.push_str(&format!(
            "; === Function: @{} ({} obligations) ===\n",
            lowered.name,
            lowered.obligations.len()
        ));
        for ob in &lowered.obligations {
            total_obs += 1;
            out.push_str(&format!("; Obligation #{total_obs}: {} [{}]\n", ob.label, ob.kind));
            for line in emit_query(&ob.hypotheses, &ob.goal).lines() {
                if line.starts_with("(set-logic") || line.starts_with("(set-option") {
                    out.push_str(&format!("; {line}\n"));
                } else {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out.push('\n');
        }
    }

    let final_smt = format!(
        "(set-logic QF_ABV)\n(set-option :produce-models true)\n; Total Lowered Obligations: {total_obs}\n\n{out}"
    );
    if let Err(e) = fs::write(&args[1], final_smt) {
        eprintln!("error writing {}: {e}", args[1]);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
