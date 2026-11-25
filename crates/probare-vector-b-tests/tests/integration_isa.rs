//! ISA acceptance gate: exact Intel SDM x86 flags + 1,000 random sequences per ISA (3,000 total).

pub const SEQ_PER_ISA: usize = 1000;

#[test]
fn isa_gate() {
    let f = probare_isa::x86::instr::add_flags(u64::MAX, 1, 64);
    assert!(f.cf && f.zf && !f.of);
    let sf = probare_isa::x86::instr::sub_flags(0, 1, 64);
    assert!(sf.cf && sf.sf);

    assert_eq!(
        probare_isa::riscv::verify::verify_random_sequences(SEQ_PER_ISA, 0xCAFE_0001),
        SEQ_PER_ISA
    );
    assert_eq!(
        probare_isa::x86::verify::verify_random_sequences(SEQ_PER_ISA, 0xCAFE_0002),
        SEQ_PER_ISA
    );
    assert_eq!(
        probare_isa::arm::verify::verify_random_sequences(SEQ_PER_ISA, 0xCAFE_0003),
        SEQ_PER_ISA
    );
}
