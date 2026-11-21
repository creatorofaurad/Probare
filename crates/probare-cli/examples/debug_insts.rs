//! Diagnostic CLI example that profiles instruction-prefix lowering latency on an `.ll` file.

use std::process::ExitCode;

use probare_llvm::ir::{Inst, Operand, Type};
use probare_llvm::{lower_function, parse_module};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        eprintln!("usage: debug_insts <input.ll>");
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
    println!("Function: {}, blocks: {}", func.name, func.blocks.len());
    for (bi, block) in func.blocks.iter().enumerate() {
        println!(
            "Block {} ({}, insts: {})",
            bi,
            block.name,
            block.insts.len()
        );
        for (ii, inst) in block.insts.iter().enumerate() {
            let mut test_func = func.clone();
            test_func.blocks.truncate(bi + 1);
            test_func.blocks[bi].insts.truncate(ii + 1);
            if !matches!(test_func.blocks[bi].insts.last(), Some(Inst::Ret { .. })) {
                test_func.blocks[bi].insts.push(Inst::Ret {
                    value: Some((Operand::ConstInt(0), Type::Int(32))),
                });
            }
            let start = std::time::Instant::now();
            match lower_function(&test_func, &module) {
                Ok(_lowered) => {
                    println!("  Inst {:3}: {:?} took {:?}", ii, inst, start.elapsed());
                }
                Err(e) => {
                    println!("  Inst {:3}: {:?} ERROR: {}", ii, inst, e);
                    return ExitCode::from(20);
                }
            }
        }
    }
    ExitCode::SUCCESS
}
