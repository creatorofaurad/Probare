//! ISA acceptance gate: x86 flags engine exactness, row tables across RV64GC/x86-64/ARMv9,
//! `IsaSemantics` decoders, and 3,000-sequence deterministic cross-ISA verification.

use crate::arm::instr::{ArmV9Semantics, ARM_ROWS};
use crate::arm::state::{ArmState, NZCV_C, NZCV_N, NZCV_V, NZCV_Z};
use crate::eval_alu;
use crate::riscv::instr::{RiscV64Semantics, RV_ROWS};
use crate::x86::instr::*;
use probare_core::isa::{ArchState, IsaSemantics, IsaTarget};

#[test]
fn add_overflow_flags() {
    let f = add_flags(u64::MAX, 1, 64);
    assert!(f.cf && f.zf && !f.of);
}

#[test]
fn sub_borrow_flags() {
    let f = sub_flags(0, 1, 64);
    assert!(f.cf && f.sf);
}

#[test]
fn signed_overflow() {
    let f = add_flags(i64::MAX as u64, 1, 64);
    assert!(f.of && !f.cf);
}

#[test]
fn parity_even() {
    assert!(parity(0));
    assert!(!parity(1));
}

#[test]
fn logic_clears_cf_of() {
    let f = logic_flags(0xFF, 64);
    assert!(!f.cf && !f.of && !f.zf);
}

#[test]
fn rows_present() {
    assert!(crate::riscv::instr::row("ADD").is_some());
    assert!(crate::x86::instr::row("ADD").is_some());
    assert!(crate::arm::instr::row("ADD").is_some());
    assert!(crate::arm::instr::row("ADDS")
        .unwrap()
        .flags_modified
        .contains(&"N"));
    assert!(crate::arm::instr::row("ADD")
        .unwrap()
        .flags_modified
        .is_empty());
    assert!(RV_ROWS.len() >= 200);
    assert!(X86_ROWS.len() >= 315);
    assert!(ARM_ROWS.len() >= 175);
}

#[test]
fn alu_wrap() {
    assert_eq!(eval_alu(crate::AluOp::Add, u64::MAX, 1, 64), 0);
}

#[test]
fn arm_state_decoder_and_nzcv() {
    let mut s = ArmState::new();
    assert!(s.sys.contains_key("SCTLR"));
    s.x[1] = u64::MAX;
    s.x[2] = 1;
    let next = crate::arm::verify::step_concrete(&s, "ADDS", 0, 1, 2);
    assert_eq!(next.x[0], 0);
    assert!(next.pstate_flag(NZCV_Z));
    assert!(next.pstate_flag(NZCV_C));
    assert!(!next.pstate_flag(NZCV_N));
    assert!(!next.pstate_flag(NZCV_V));

    let sem = ArmV9Semantics;
    assert_eq!(sem.target(), IsaTarget::ArmV9A);
    assert_ne!(sem.spec_sha256(), [0u8; 32]);
    // ADD X0, X1, X2 => 0x8b020020
    let (ins, len) = sem.decode(0x1000, &0x8b02_0020u32.to_le_bytes()).unwrap();
    assert_eq!(len, 4);
    assert_eq!(ins.opcode, "ADD");
    let s0 = ArchState::tagged(IsaTarget::ArmV9A, "s0");
    let s1 = ArchState::tagged(IsaTarget::ArmV9A, "s1");
    assert!(sem.post_condition(&ins, &s0, &s1).smtlib2.contains("bvadd"));
}

#[test]
fn acceptance_gate() {
    // Flags engine exactness + unique ISA spec digests + 1,000 random sequences per ISA (3,000 total).
    assert!(add_flags(u64::MAX, 1, 64).cf);
    let rv_sha = RiscV64Semantics.spec_sha256();
    let x86_sha = X86_64Semantics.spec_sha256();
    let arm_sha = ArmV9Semantics.spec_sha256();
    assert_ne!(rv_sha, x86_sha);
    assert_ne!(x86_sha, arm_sha);
    assert_ne!(rv_sha, arm_sha);

    assert_eq!(
        crate::riscv::verify::verify_random_sequences(1000, 0x1111_2222),
        1000
    );
    assert_eq!(
        crate::x86::verify::verify_random_sequences(1000, 0x3333_4444),
        1000
    );
    assert_eq!(
        crate::arm::verify::verify_random_sequences(1000, 0x5555_6666),
        1000
    );
}
