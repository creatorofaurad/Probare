//! Integration test suite for EVEX translation validation.

use probare_evex::{
    verify_evex_emission, EvexMasking, EvexOpcode, VerifiedEvexNode,
};
use probare_ir::Formula;

#[tokio::test]
async fn test_evex_fma_translation_validation_safe() {
    // 16 lanes for AVX-512 (512 bits / 32 bits = 16)
    let lane_count = 16;

    let node = VerifiedEvexNode {
        opcode: EvexOpcode::Fma231,
        dest_reg: "zmm0".to_string(),
        src1_reg: "zmm1".to_string(),
        src2_reg: "zmm2".to_string(),
        mask_reg: "k1".to_string(),
        masking_mode: EvexMasking::Zeroing,
        memory_safety_proof: Formula::True,
    };

    assert_eq!(
        node.emit_assembly(),
        "vfmadd231ps %zmm2, %zmm1, %zmm0{k1}{z}"
    );

    // Formally verify semantic equivalence with the 7-Solver Pantheon
    let verdict = verify_evex_emission(&node, lane_count).await;
    println!("Pantheon EVEX Verification Result: {:?}", verdict);

    assert!(
        verdict.is_ok(),
        "Emitted EVEX instruction must be proven mathematically equivalent to IR!"
    );
}

#[tokio::test]
async fn test_evex_add_merging_validation_safe() {
    let lane_count = 16;

    let node = VerifiedEvexNode {
        opcode: EvexOpcode::Add,
        dest_reg: "zmm3".to_string(),
        src1_reg: "zmm4".to_string(),
        src2_reg: "zmm5".to_string(),
        mask_reg: "k2".to_string(),
        masking_mode: EvexMasking::Merging,
        memory_safety_proof: Formula::True,
    };

    assert_eq!(
        node.emit_assembly(),
        "vpaddd %zmm5, %zmm4, %zmm3{k2}"
    );

    let verdict = verify_evex_emission(&node, lane_count).await;
    println!("Pantheon EVEX Merging Result: {:?}", verdict);

    assert!(verdict.is_ok());
}
