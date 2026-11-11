//! IEEE 754 QF_FPBV (Floating-Point & Bit-Vector) SMT-LIB2 Emitter.

use crate::emitter::emit_term;
use probare_ir::Term;

/// Emits IEEE 754 addition with RNE over bitvector representations.
pub fn emit_fp_add_round_nearest(t1: &Term, t2: &Term, _sort_bits: u32) -> String {
    format!(
        "(fp.to_ieee_bv (fp.add RNE ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {})))",
        emit_term(t1),
        emit_term(t2)
    )
}

/// Emits IEEE 754 fused multiply-add with RNE over bitvector representations:
/// dest = (src1 * src2) + src3 with a single final rounding.
pub fn emit_fp_fma_round_nearest(t1: &Term, t2: &Term, t3: &Term) -> String {
    format!(
        "(fp.to_ieee_bv (fp.fma RNE ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {})))",
        emit_term(t1),
        emit_term(t2),
        emit_term(t3)
    )
}
