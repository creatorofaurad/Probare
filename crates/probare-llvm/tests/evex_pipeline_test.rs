//! Integration test suite for verified EVEX lowering and translation validation.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_llvm::{lower_and_validate_evex, parse_module};

#[test]
fn test_loop_evex_lowering_and_translation_validation() {
    let ir = r#"
define void @vector_kernel(ptr %dest, ptr %src1, ptr %src2, i32 %n) {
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

    // Run the EVEX translation validation pass
    let result = lower_and_validate_evex(func).expect("EVEX lowering and validation");
    assert!(
        result.is_some(),
        "Expected loop/arithmetic to be lowered to verified EVEX"
    );

    let emission = result.unwrap();
    println!("Vectorized Assembly:\n{:#?}", emission.assembly_output);
    assert!(!emission.assembly_output.is_empty());
    assert_eq!(
        emission.assembly_output[0],
        "vpaddd %zmm5, %zmm4, %zmm3{k2}{z}"
    );
}
