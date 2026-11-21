
use std::fs;
use probare_llvm::parser::parse_module;
use probare_llvm::lower::lower_function;

fn main() {
    let src = fs::read_to_string("/home/charles/probare-targets/bitcode/parse_bytecode_header.ll").unwrap();
    let module = parse_module(&src).unwrap();
    println!("Parsed module with {} functions", module.functions.len());
    for f in &module.functions {
        println!("Lowering function: {}", f.name);
        let lowered = lower_function(f, &module).unwrap();
        println!("Lowered {} obligations: {}", f.name, lowered.obligations.len());
    }
}
