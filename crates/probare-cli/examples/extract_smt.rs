use std::fs;
use probare_llvm::{parse_module, unroll_function, lower_function, has_loop};
use probare_smt::emit_query;

fn main() {
    let src = fs::read_to_string("/home/charles/mongoose_hunt/mqtt_mem2reg.ll").unwrap();
    let module = parse_module(&src).unwrap();
    for f in &module.functions {
        let lowered = lower_function(f, &module).unwrap();
        println!("Function {} obligations: {}", f.name, lowered.obligations.len());
        for (i, ob) in lowered.obligations.iter().enumerate() {
            let smt = emit_query(&ob.hypotheses, &ob.goal);
            println!("  Obligation {}: kind={}, smt_len={}", i, ob.kind, smt.len());
            let filename = format!("/home/charles/mongoose_hunt/obligation_{}_{}.smt2", f.name, i);
            fs::write(&filename, smt).unwrap();
            println!("  Wrote {}", filename);
        }
    }
}
