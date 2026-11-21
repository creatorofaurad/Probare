//! IEEE 754 QF_UFFPBV (Floating-Point & Bit-Vector) SMT-LIB2 Emitter.
//!
//! Uses a canonical total projection `__fp32_bits : Float32 -> (_ BitVec 32)` so both
//! Z3 and cvc5 accept the query in standard SMT-LIB 2.6 without Z3-only `fp.to_ieee_bv`.

use probare_ir::Term;

use crate::emitter::emit_term;

/// Emits IEEE 754 addition with RNE over 32-bit bit-vector representations.
pub fn emit_fp_add_round_nearest(t1: &Term, t2: &Term, _sort_bits: u32) -> String {
    format!(
        "(__fp32_bits (fp.add RNE ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {})))",
        emit_term(t1),
        emit_term(t2)
    )
}

/// Emits IEEE 754 fused multiply-add with RNE over 32-bit bit-vector representations:
/// `dest = (src1 * src2) + src3` with a single final rounding.
pub fn emit_fp_fma_round_nearest(t1: &Term, t2: &Term, t3: &Term) -> String {
    format!(
        "(__fp32_bits (fp.fma RNE ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {}) ((_ to_fp 8 24) {})))",
        emit_term(t1),
        emit_term(t2),
        emit_term(t3)
    )
}
