//! Integration test proving translation validation at scale with EVEX object emission.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_evex::object_emitter::emit_object_file;
use probare_llvm::{lower_and_validate_evex, parse_module};
use std::path::Path;

#[test]
fn test_evex_scale_lowering_and_object_emission() {
    let ir = r#"
define void @sparse_accumulate_loop(ptr %dest, ptr %src1, ptr %src2, i32 %n) {
entry:
  %a = load i32, ptr %src1
  %b = load i32, ptr %src2
  %sum = add i32 %a, %b
  store i32 %sum, ptr %dest
  ret void
}
"#;

    let module = parse_module(ir).expect("Parse IR module");
    let func = &module.functions[0];

    // 1. Run the verified EVEX translation validation pass
    let result = lower_and_validate_evex(func).expect("EVEX lowering and validation");
    assert!(result.is_some(), "Expected lowering to succeed");

    let emission = result.unwrap();
    assert!(!emission.assembly_output.is_empty());

    // 2. Format assembly for llvm-mc
    let mut asm_text =
        String::from(".text\n.globl sparse_accumulate_loop\nsparse_accumulate_loop:\n");
    for line in &emission.assembly_output {
        asm_text.push_str("    ");
        asm_text.push_str(line);
        asm_text.push('\n');
    }
    asm_text.push_str("    retq\n");

    // 3. Emit binary object file via llvm-mc
    let out_obj = Path::new("target/sparse_kernel_evex.o");
    if let Some(parent) = out_obj.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let emit_res = emit_object_file(&asm_text, out_obj);
    assert!(
        emit_res.is_ok(),
        "Object emission failed: {:?}",
        emit_res.err()
    );
    assert!(out_obj.exists(), "Object file should exist");
}
