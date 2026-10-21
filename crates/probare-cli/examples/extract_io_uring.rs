use std::fs;
use probare_llvm::{parse_module, lower_function};
use probare_smt::emit_query;

fn main() {
    let src = fs::read_to_string("/home/charles/liburing_hunt/hunt_ssa.ll").unwrap();
    let module = parse_module(&src).unwrap();
    for f in &module.functions {
        let lowered = lower_function(f, &module).unwrap();
        println!("Function {} obligations: {}", f.name, lowered.obligations.len());
        for (i, ob) in lowered.obligations.iter().enumerate() {
            let smt = emit_query(&ob.hypotheses, &ob.goal);
            let filename = format!("/home/charles/liburing_hunt/{}_{}.smt2", f.name, i);
            fs::write(&filename, &smt).unwrap();
            println!("  Wrote {} ({} bytes, kind={})", filename, smt.len(), ob.kind);
        }
    }
}
