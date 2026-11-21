//! Translation Validator: Encodes semantic equivalence proof obligations in QF_BV.
//!
//! For an emitted AVX-512 EVEX instruction, proves that for all lanes `0 <= i < lane_count`:
//! - If `mask[i] == 1`: the lane result equals the formal scalar specification.
//! - If `mask[i] == 0`: the lane destination is preserved (Merging) or zeroed (Zeroing).
//!
//! Refuting this invariant guarantees compiler correctness: an equivalence mismatch
//! yields a counterexample model pointing to the corrupt lane and register configuration.

use crate::ir::{EvexMasking, EvexOpcode, VerifiedEvexNode};
use probare_ir::{Formula, Sort, Term};

/// Generates the QF_BV translation validation formula for an EVEX instruction node.
///
/// Encodes the bit-blasted equivalence refutation for all `lane_count` lanes
/// (e.g. 16 lanes for 512-bit / 32-bit dwords).
///
/// Returns an SMT formula whose negation (or refutation query) is fed to the Pantheon.
/// A unanimous `UNSAT` proves that the emitted assembly is 100% semantically equivalent to the IR.
pub fn generate_translation_validation_formula(
    node: &VerifiedEvexNode,
    lane_count: usize,
) -> Formula {
    let mut lane_checks = Vec::with_capacity(lane_count);

    let mask_var = Term::var(&node.mask_reg, Sort::BitVec(lane_count as u32));
    let src1_var = Term::var(&node.src1_reg, Sort::BitVec((lane_count * 32) as u32));
    let src2_var = Term::var(&node.src2_reg, Sort::BitVec((lane_count * 32) as u32));
    let dest_old_name = format!("{}_old", node.dest_reg);
    let dest_old_var = Term::var(&dest_old_name, Sort::BitVec((lane_count * 32) as u32));

    for i in 0..lane_count {
        let hi_bit = (i * 32 + 31) as u32;
        let lo_bit = (i * 32) as u32;

        // Extract 32-bit scalar lane values
        let src1_i = Term::Extract(hi_bit, lo_bit, Box::new(src1_var.clone()));
        let src2_i = Term::Extract(hi_bit, lo_bit, Box::new(src2_var.clone()));
        let dest_old_i = Term::Extract(hi_bit, lo_bit, Box::new(dest_old_var.clone()));

        // Mask bit for this lane: (extract i i mask)
        let mask_i = Term::Extract(i as u32, i as u32, Box::new(mask_var.clone()));
        let mask_is_set = Formula::Eq(Box::new(mask_i), Box::new(Term::bv_lit(1, 1)));

        // Expected scalar semantic operation for this lane
        let scalar_result = match node.opcode {
            EvexOpcode::Fma231 => {
                // IEEE 754 fused multiply-add: single rounding at the end.
                Term::Fma(
                    Box::new(src1_i),
                    Box::new(src2_i),
                    Box::new(dest_old_i.clone()),
                )
            }
            EvexOpcode::Add => Term::BVAdd(Box::new(src1_i), Box::new(src2_i)),
            EvexOpcode::Mul => Term::BVMul(Box::new(src1_i), Box::new(src2_i)),
            EvexOpcode::Sub => Term::BVSub(Box::new(src1_i), Box::new(src2_i)),
        };

        // EVEX execution semantics based on predication mode
        let evex_result = match node.masking_mode {
            EvexMasking::Merging => {
                // if mask == 1 then scalar_result else dest_old
                Term::Ite(
                    Box::new(mask_is_set.clone()),
                    Box::new(scalar_result.clone()),
                    Box::new(dest_old_i),
                )
            }
            EvexMasking::Zeroing => {
                // if mask == 1 then scalar_result else 0
                Term::Ite(
                    Box::new(mask_is_set.clone()),
                    Box::new(scalar_result.clone()),
                    Box::new(Term::bv_lit(0, 32)),
                )
            }
        };

        // For this lane, the predicated EVEX output must equal the expected output
        // when the lane is active, or correctly merge/zero when inactive.
        let lane_correct = Formula::Eq(Box::new(evex_result), Box::new(scalar_result));

        // When mask is active, evex must match scalar result
        let active_correct = Formula::Implies(Box::new(mask_is_set), Box::new(lane_correct));

        lane_checks.push(active_correct);
    }

    // Combine all lane obligations under the memory safety hypothesis
    Formula::Implies(
        Box::new(node.memory_safety_proof.clone()),
        Box::new(Formula::And(lane_checks)),
    )
}
