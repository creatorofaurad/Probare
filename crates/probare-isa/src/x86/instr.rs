//! x86-64 semantics row table + exact Intel SDM arithmetic flags engine + decoder.

use crate::x86::state::{AF, CF, OF, PF, SF, ZF};
use crate::{
    row_core_memory_effect, row_core_side_effects, row_post_condition, row_pre_condition,
    table_spec_sha256, AluOp, MemoryEffect, SemanticsRow, SideEffect,
};
use probare_core::isa::{
    ArchState, IsaDecodeError, IsaInstruction, IsaOperand, IsaSemantics, IsaTarget,
    MemoryEffect as CoreMemoryEffect, SideEffect as CoreSideEffect, SymbolicExpr,
};

/// Computed arithmetic status flags (Intel SDM Vol. 1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub cf: bool,
    pub pf: bool,
    pub af: bool,
    pub zf: bool,
    pub sf: bool,
    pub of: bool,
}

/// Parity of low byte (even number of set bits -> PF = 1).
pub fn parity(v: u64) -> bool {
    (v as u8).count_ones() % 2 == 0
}

/// ADD flags: result = a + b at `width` bits (normative Intel SDM boolean formulas).
pub fn add_flags(a: u64, b: u64, width: u32) -> Flags {
    let width = width.clamp(1, 64);
    let mask = u64::MAX >> (64 - width);
    let a = a & mask;
    let b = b & mask;
    let (r, carry) = a.overflowing_add(b);
    let r = r & mask;
    let sign_bit = 1u64 << (width - 1);
    // OF: signed overflow = carry into sign bit XOR carry out.
    let of = ((a ^ r) & (b ^ r) & sign_bit) != 0;
    Flags {
        cf: carry || (width < 64 && (a + b) > mask),
        pf: parity(r),
        af: ((a & 0xF) + (b & 0xF)) > 0xF,
        zf: r == 0,
        sf: (r & sign_bit) != 0,
        of,
    }
}

/// SUB flags: result = a - b at `width` bits (normative Intel SDM boolean formulas).
pub fn sub_flags(a: u64, b: u64, width: u32) -> Flags {
    let width = width.clamp(1, 64);
    let mask = u64::MAX >> (64 - width);
    let a = a & mask;
    let b = b & mask;
    let (r, borrow) = a.overflowing_sub(b);
    let r = r & mask;
    let sign_bit = 1u64 << (width - 1);
    let of = ((a ^ b) & (a ^ r) & sign_bit) != 0;
    Flags {
        cf: borrow,
        pf: parity(r),
        af: (a & 0xF) < (b & 0xF),
        zf: r == 0,
        sf: (r & sign_bit) != 0,
        of,
    }
}

/// Logic ops (AND/OR/XOR/TEST): CF = OF = 0, AF cleared/undefined, SF/ZF/PF from result.
pub fn logic_flags(r: u64, width: u32) -> Flags {
    let width = width.clamp(1, 64);
    let mask = u64::MAX >> (64 - width);
    let r = r & mask;
    Flags {
        cf: false,
        pf: parity(r),
        af: false,
        zf: r == 0,
        sf: (r & (1u64 << (width - 1))) != 0,
        of: false,
    }
}

/// SHL flags: CF = last bit shifted out; OF defined for count == 1.
pub fn shl_flags(a: u64, count: u32, width: u32) -> Flags {
    let width = width.clamp(1, 64);
    let mask = u64::MAX >> (64 - width);
    let a = a & mask;
    let r = (a.wrapping_shl(count)) & mask;
    let cf = if count == 0 {
        false
    } else if count <= width {
        (a >> (width - count)) & 1 != 0
    } else {
        false
    };
    let of = if count == 1 {
        cf ^ ((r & (1u64 << (width - 1))) != 0)
    } else {
        false
    };
    Flags {
        cf,
        pf: parity(r),
        af: false,
        zf: r == 0,
        sf: (r & (1u64 << (width - 1))) != 0,
        of,
    }
}

/// SHR flags: CF = last bit shifted out; OF = original MSB for count == 1.
pub fn shr_flags(a: u64, count: u32, width: u32) -> Flags {
    let width = width.clamp(1, 64);
    let mask = u64::MAX >> (64 - width);
    let a = a & mask;
    let r = (a.wrapping_shr(count)) & mask;
    let cf = if count == 0 {
        false
    } else if count <= width {
        (a >> (count - 1)) & 1 != 0
    } else {
        false
    };
    let of = if count == 1 {
        (a & (1u64 << (width - 1))) != 0
    } else {
        false
    };
    Flags {
        cf,
        pf: parity(r),
        af: false,
        zf: r == 0,
        sf: (r & (1u64 << (width - 1))) != 0,
        of,
    }
}

/// Apply arithmetic flags to an RFLAGS word (preserves all unmodified bits including reserved bit 1).
pub fn apply(rflags: u64, f: Flags) -> u64 {
    let mut r = rflags;
    for (bit, val) in [
        (CF, f.cf),
        (PF, f.pf),
        (AF, f.af),
        (ZF, f.zf),
        (SF, f.sf),
        (OF, f.of),
    ] {
        if val {
            r |= 1u64 << bit;
        } else {
            r &= !(1u64 << bit);
        }
    }
    r
}

const ARITH_FLAGS: &[&str] = &["CF", "PF", "AF", "ZF", "SF", "OF"];
const LOGIC_FLAGS: &[&str] = &["PF", "ZF", "SF"];
const SHIFT_FLAGS: &[&str] = &["CF", "PF", "ZF", "SF", "OF"];
const INC_FLAGS: &[&str] = &["PF", "AF", "ZF", "SF", "OF"];

macro_rules! x86_row {
    ($mn:expr, $pre:expr, $post:expr, $alu:expr, $mem:expr, $side:expr, $fl:expr) => {
        SemanticsRow {
            mnemonic: $mn,
            pre: $pre,
            post: $post,
            alu: $alu,
            mem: $mem,
            side: $side,
            flags_modified: $fl,
        }
    };
}

/// Comprehensive x86-64 semantics table (~325 rows across ALU, Load/Store, Control,
/// SSE/SSE4.2, AVX/AVX2/FMA, AVX-512 EVEX, and System/Privileged instructions).
pub const X86_ROWS: &[SemanticsRow] = &[
    // =========================================================================
    // 1. General-Purpose ALU & Bit Manipulation (56 rows)
    // =========================================================================
    x86_row!("ADD", "true", "(= dst (bvadd src1 src2))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("ADC", "true", "(= dst (bvadd (bvadd src1 src2) cf_bv))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("SUB", "true", "(= dst (bvsub src1 src2))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("SBB", "true", "(= dst (bvsub (bvsub src1 src2) cf_bv))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("MUL", "true", "(= rdx_rax (bvmul ((_ zero_extend 64) rax) ((_ zero_extend 64) src)))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("IMUL", "true", "(= dst (bvmul src1 src2))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("DIV", "(distinct src (_ bv0 64))", "(and (= rax (bvudiv rdx_rax src)) (= rdx (bvurem rdx_rax src)))", Some(AluOp::Div), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("IDIV", "(distinct src (_ bv0 64))", "(and (= rax (bvsdiv rdx_rax src)) (= rdx (bvsrem rdx_rax src)))", Some(AluOp::Div), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("INC", "true", "(= dst (bvadd src1 (_ bv1 64)))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, INC_FLAGS),
    x86_row!("DEC", "true", "(= dst (bvsub src1 (_ bv1 64)))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, INC_FLAGS),
    x86_row!("NEG", "true", "(= dst (bvneg src1))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("NOT", "true", "(= dst (bvnot src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("AND", "true", "(= dst (bvand src1 src2))", Some(AluOp::And), MemoryEffect::None, SideEffect::Flags, LOGIC_FLAGS),
    x86_row!("OR", "true", "(= dst (bvor src1 src2))", Some(AluOp::Or), MemoryEffect::None, SideEffect::Flags, LOGIC_FLAGS),
    x86_row!("XOR", "true", "(= dst (bvxor src1 src2))", Some(AluOp::Xor), MemoryEffect::None, SideEffect::Flags, LOGIC_FLAGS),
    x86_row!("TEST", "true", "(= flags (logic_flags (bvand src1 src2)))", Some(AluOp::And), MemoryEffect::None, SideEffect::Flags, LOGIC_FLAGS),
    x86_row!("CMP", "true", "(= flags (sub_flags src1 src2))", Some(AluOp::Cmp), MemoryEffect::None, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("SHL", "true", "(= dst (bvshl src count))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("SAL", "true", "(= dst (bvshl src count))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("SHR", "true", "(= dst (bvlshr src count))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("SAR", "true", "(= dst (bvashr src count))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("ROL", "true", "(= dst (bvrol src count))", Some(AluOp::Rol), MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("ROR", "true", "(= dst (bvror src count))", Some(AluOp::Ror), MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("RCL", "true", "(= dst (bvrcl src count cf))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("RCR", "true", "(= dst (bvrcr src count cf))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "OF"]),
    x86_row!("SHLD", "true", "(= dst (bvshld src1 src2 count))", None, MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("SHRD", "true", "(= dst (bvshrd src1 src2 count))", None, MemoryEffect::None, SideEffect::Flags, SHIFT_FLAGS),
    x86_row!("BSF", "true", "(= dst (ctz src1))", None, MemoryEffect::None, SideEffect::Flags, &["ZF"]),
    x86_row!("BSR", "true", "(= dst (bvsub (_ bv63 64) (clz src1)))", None, MemoryEffect::None, SideEffect::Flags, &["ZF"]),
    x86_row!("TZCNT", "true", "(= dst (ctz src1))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "ZF"]),
    x86_row!("LZCNT", "true", "(= dst (clz src1))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "ZF"]),
    x86_row!("POPCNT", "true", "(= dst (popcnt src1))", None, MemoryEffect::None, SideEffect::Flags, &["ZF"]),
    x86_row!("BT", "true", "(= cf (bit_test src1 src2))", None, MemoryEffect::None, SideEffect::Flags, &["CF"]),
    x86_row!("BTS", "true", "(and (= cf (bit_test src1 src2)) (= dst (bit_set src1 src2)))", None, MemoryEffect::None, SideEffect::Flags, &["CF"]),
    x86_row!("BTR", "true", "(and (= cf (bit_test src1 src2)) (= dst (bit_reset src1 src2)))", None, MemoryEffect::None, SideEffect::Flags, &["CF"]),
    x86_row!("BTC", "true", "(and (= cf (bit_test src1 src2)) (= dst (bit_complement src1 src2)))", None, MemoryEffect::None, SideEffect::Flags, &["CF"]),
    x86_row!("BSWAP", "true", "(= dst (bswap64 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ANDN", "true", "(= dst (bvand (bvnot src1) src2))", None, MemoryEffect::None, SideEffect::Flags, &["SF", "ZF"]),
    x86_row!("BEXTR", "true", "(= dst (bextr src1 src2))", None, MemoryEffect::None, SideEffect::Flags, &["ZF"]),
    x86_row!("BLSI", "true", "(= dst (bvand (bvneg src1) src1))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "SF", "ZF"]),
    x86_row!("BLSMSK", "true", "(= dst (bvxor (bvsub src1 (_ bv1 64)) src1))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "SF", "ZF"]),
    x86_row!("BLSR", "true", "(= dst (bvand (bvsub src1 (_ bv1 64)) src1))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "SF", "ZF"]),
    x86_row!("MULX", "true", "(= dst_pair (bvmul ((_ zero_extend 64) rdx) ((_ zero_extend 64) src2)))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PDEP", "true", "(= dst (pdep src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PEXT", "true", "(= dst (pext src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("RORX", "true", "(= dst (bvror src1 count))", Some(AluOp::Ror), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SARX", "true", "(= dst (bvashr src1 src2))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SHLX", "true", "(= dst (bvshl src1 src2))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SHRX", "true", "(= dst (bvlshr src1 src2))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ADCX", "true", "(= dst (bvadd (bvadd src1 src2) cf_bv))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, &["CF"]),
    x86_row!("ADOX", "true", "(= dst (bvadd (bvadd src1 src2) of_bv))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, &["OF"]),
    x86_row!("XADD", "true", "(and (= dst (bvadd src1 src2)) (= src2 src1))", Some(AluOp::Add), MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("CBW", "true", "(= ax ((_ sign_extend 8) al))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CWDE", "true", "(= eax ((_ sign_extend 16) ax))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CDQE", "true", "(= rax ((_ sign_extend 32) eax))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CQO", "true", "(= rdx (ite (bvslt rax (_ bv0 64)) (_ bv18446744073709551615 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 2. Load / Store / Data Movement / Conditional Moves (48 rows)
    // =========================================================================
    x86_row!("MOV", "true", "(= dst src)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVZX", "true", "(= dst ((_ zero_extend 32) ((_ extract 31 0) src)))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVSX", "true", "(= dst ((_ sign_extend 32) ((_ extract 31 0) src)))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVSXD", "true", "(= dst ((_ sign_extend 32) ((_ extract 31 0) src)))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVABS", "true", "(= dst imm64)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVNTI", "true", "(= (mem64 addr) src)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    x86_row!("MOVBE", "true", "(= dst (bswap64 (mem64 addr)))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None, &[]),
    x86_row!("LEA", "true", "(= dst addr)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("XCHG", "true", "(and (= dst src) (= src dst_old))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    x86_row!("CMPXCHG", "true", "(ite (= rax dst) (= dst src) (= rax dst))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("CMPXCHG8B", "(aligned addr 8)", "(= zf (= edx_eax (mem64 addr)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::Flags, &["ZF"]),
    x86_row!("CMPXCHG16B", "(aligned addr 16)", "(= zf (= rdx_rax (mem128 addr)))", None, MemoryEffect::Atomic { addr: "addr", width: 128 }, SideEffect::Flags, &["ZF"]),
    x86_row!("PUSH", "true", "(and (= rsp_next (bvsub rsp (_ bv8 64))) (= (mem64 rsp_next) src))", None, MemoryEffect::Store { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("POP", "true", "(and (= dst (mem64 rsp)) (= rsp_next (bvadd rsp (_ bv8 64))))", None, MemoryEffect::Load { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("PUSHFQ", "true", "(and (= rsp_next (bvsub rsp (_ bv8 64))) (= (mem64 rsp_next) rflags))", None, MemoryEffect::Store { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("POPFQ", "true", "(and (= rflags (mem64 rsp)) (= rsp_next (bvadd rsp (_ bv8 64))))", None, MemoryEffect::Load { addr: "rsp", width: 64 }, SideEffect::Flags, ARITH_FLAGS),
    x86_row!("CMOVE", "true", "(= dst (ite zf src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVNE", "true", "(= dst (ite (not zf) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVL", "true", "(= dst (ite (distinct sf of) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVLE", "true", "(= dst (ite (or zf (distinct sf of)) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVG", "true", "(= dst (ite (and (not zf) (= sf of)) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVGE", "true", "(= dst (ite (= sf of) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVB", "true", "(= dst (ite cf src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVBE", "true", "(= dst (ite (or cf zf) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVA", "true", "(= dst (ite (and (not cf) (not zf)) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVAE", "true", "(= dst (ite (not cf) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVS", "true", "(= dst (ite sf src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVNS", "true", "(= dst (ite (not sf) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVO", "true", "(= dst (ite of src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CMOVNO", "true", "(= dst (ite (not of) src dst_old))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETE", "true", "(= dst (ite zf (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETNE", "true", "(= dst (ite (not zf) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETL", "true", "(= dst (ite (distinct sf of) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETLE", "true", "(= dst (ite (or zf (distinct sf of)) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETG", "true", "(= dst (ite (and (not zf) (= sf of)) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETGE", "true", "(= dst (ite (= sf of) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETB", "true", "(= dst (ite cf (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETBE", "true", "(= dst (ite (or cf zf) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETA", "true", "(= dst (ite (and (not cf) (not zf)) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SETAE", "true", "(= dst (ite (not cf) (_ bv1 8) (_ bv0 8)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVSB", "true", "(= (mem8 rdi) (mem8 rsi))", None, MemoryEffect::Store { addr: "rdi", width: 8 }, SideEffect::None, &[]),
    x86_row!("MOVSW", "true", "(= (mem16 rdi) (mem16 rsi))", None, MemoryEffect::Store { addr: "rdi", width: 16 }, SideEffect::None, &[]),
    x86_row!("MOVSQ", "true", "(= (mem64 rdi) (mem64 rsi))", None, MemoryEffect::Store { addr: "rdi", width: 64 }, SideEffect::None, &[]),
    x86_row!("STOSB", "true", "(= (mem8 rdi) al)", None, MemoryEffect::Store { addr: "rdi", width: 8 }, SideEffect::None, &[]),
    x86_row!("STOSQ", "true", "(= (mem64 rdi) rax)", None, MemoryEffect::Store { addr: "rdi", width: 64 }, SideEffect::None, &[]),
    x86_row!("LODSB", "true", "(= al (mem8 rsi))", None, MemoryEffect::Load { addr: "rsi", width: 8 }, SideEffect::None, &[]),
    x86_row!("LODSQ", "true", "(= rax (mem64 rsi))", None, MemoryEffect::Load { addr: "rsi", width: 64 }, SideEffect::None, &[]),
    x86_row!("SCASB", "true", "(= flags (sub_flags al (mem8 rdi)))", None, MemoryEffect::Load { addr: "rdi", width: 8 }, SideEffect::Flags, ARITH_FLAGS),

    // =========================================================================
    // 3. Control Flow (30 rows)
    // =========================================================================
    x86_row!("JMP", "true", "(= rip_next target)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JE", "true", "(= rip_next (ite zf target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JNE", "true", "(= rip_next (ite (not zf) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JL", "true", "(= rip_next (ite (distinct sf of) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JLE", "true", "(= rip_next (ite (or zf (distinct sf of)) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JG", "true", "(= rip_next (ite (and (not zf) (= sf of)) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JGE", "true", "(= rip_next (ite (= sf of) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JB", "true", "(= rip_next (ite cf target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JBE", "true", "(= rip_next (ite (or cf zf) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JA", "true", "(= rip_next (ite (and (not cf) (not zf)) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JAE", "true", "(= rip_next (ite (not cf) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JS", "true", "(= rip_next (ite sf target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JNS", "true", "(= rip_next (ite (not sf) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JO", "true", "(= rip_next (ite of target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JNO", "true", "(= rip_next (ite (not of) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JP", "true", "(= rip_next (ite pf target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JNP", "true", "(= rip_next (ite (not pf) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("JRCXZ", "true", "(= rip_next (ite (= rcx (_ bv0 64)) target rip_fallthrough))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CALL", "true", "(and (= (mem64 (bvsub rsp (_ bv8 64))) rip_fallthrough) (= rip_next target))", None, MemoryEffect::Store { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("RET", "true", "(and (= rip_next (mem64 rsp)) (= rsp_next (bvadd rsp (_ bv8 64))))", None, MemoryEffect::Load { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("LEAVE", "true", "(and (= rbp_next (mem64 rbp)) (= rsp_next (bvadd rbp (_ bv8 64))))", None, MemoryEffect::Load { addr: "rbp", width: 64 }, SideEffect::None, &[]),
    x86_row!("ENTER", "true", "(= (mem64 (bvsub rsp (_ bv8 64))) rbp)", None, MemoryEffect::Store { addr: "rsp", width: 64 }, SideEffect::None, &[]),
    x86_row!("LOOP", "true", "(and (= rcx_next (bvsub rcx (_ bv1 64))) (= rip_next (ite (distinct rcx_next (_ bv0 64)) target rip_fallthrough)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("LOOPE", "true", "(= rcx_next (bvsub rcx (_ bv1 64)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("LOOPNE", "true", "(= rcx_next (bvsub rcx (_ bv1 64)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("NOP", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("UD2", "false", "false", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("INT", "true", "(= trap_vector imm8)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("INT3", "true", "(= trap_vector (_ bv3 8))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("ENDBR64", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 4. FPU / SSE / SSE2 / SSSE3 / SSE4.2 (58 rows)
    // =========================================================================
    x86_row!("MOVAPS", "(aligned addr 16)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVUPS", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVAPD", "(aligned addr 16)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVUPD", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVSS", "true", "(= dst_f32 src_f32)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVSD", "true", "(= dst_f64 src_f64)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVDQA", "(aligned addr 16)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVDQU", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    x86_row!("MOVD", "true", "(= dst ((_ zero_extend 96) ((_ extract 31 0) src)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MOVQ", "true", "(= dst ((_ zero_extend 64) src))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ADDPS", "true", "(= dst (fp.add.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ADDSS", "true", "(= dst_f32 (fp.add RNE src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ADDPD", "true", "(= dst (fp.add.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ADDSD", "true", "(= dst_f64 (fp.add RNE src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SUBPS", "true", "(= dst (fp.sub.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SUBSS", "true", "(= dst_f32 (fp.sub RNE src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SUBPD", "true", "(= dst (fp.sub.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SUBSD", "true", "(= dst_f64 (fp.sub RNE src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MULPS", "true", "(= dst (fp.mul.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MULSS", "true", "(= dst_f32 (fp.mul RNE src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MULPD", "true", "(= dst (fp.mul.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MULSD", "true", "(= dst_f64 (fp.mul RNE src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("DIVPS", "true", "(= dst (fp.div.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("DIVSS", "true", "(= dst_f32 (fp.div RNE src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("DIVPD", "true", "(= dst (fp.div.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("DIVSD", "true", "(= dst_f64 (fp.div RNE src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SQRTPS", "true", "(= dst (fp.sqrt.lanes4 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SQRTSS", "true", "(= dst_f32 (fp.sqrt RNE src1_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SQRTPD", "true", "(= dst (fp.sqrt.lanes2 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("SQRTSD", "true", "(= dst_f64 (fp.sqrt RNE src1_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MINPS", "true", "(= dst (fp.min.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MAXPS", "true", "(= dst (fp.max.lanes4 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MINPD", "true", "(= dst (fp.min.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("MAXPD", "true", "(= dst (fp.max.lanes2 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ANDPS", "true", "(= dst (bvand src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ORPS", "true", "(= dst (bvor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("XORPS", "true", "(= dst (bvxor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("ANDNPS", "true", "(= dst (bvand (bvnot src1) src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("COMISS", "true", "(= flags (fp_cmp_flags src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "PF", "ZF"]),
    x86_row!("UCOMISS", "true", "(= flags (fp_cmp_flags src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "PF", "ZF"]),
    x86_row!("COMISD", "true", "(= flags (fp_cmp_flags src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "PF", "ZF"]),
    x86_row!("UCOMISD", "true", "(= flags (fp_cmp_flags src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::Flags, &["CF", "PF", "ZF"]),
    x86_row!("PADDB", "true", "(= dst (bvadd.lanes16x8 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PADDW", "true", "(= dst (bvadd.lanes8x16 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PADDD", "true", "(= dst (bvadd.lanes4x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PADDQ", "true", "(= dst (bvadd.lanes2x64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PSUBB", "true", "(= dst (bvsub.lanes16x8 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PSUBW", "true", "(= dst (bvsub.lanes8x16 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PSUBD", "true", "(= dst (bvsub.lanes4x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PSUBQ", "true", "(= dst (bvsub.lanes2x64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PMULLW", "true", "(= dst (bvmul.lanes8x16 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PMULLD", "true", "(= dst (bvmul.lanes4x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PAND", "true", "(= dst (bvand src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("POR", "true", "(= dst (bvor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PXOR", "true", "(= dst (bvxor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PANDN", "true", "(= dst (bvand (bvnot src1) src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("PSHUFD", "true", "(= dst (pshufd src1 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CRC32", "true", "(= dst (crc32c src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 5. AVX / AVX2 / FMA (45 rows)
    // =========================================================================
    x86_row!("VMOVAPS", "(aligned addr 32)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VMOVUPS", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VMOVAPD", "(aligned addr 32)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VMOVUPD", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VMOVDQA", "(aligned addr 32)", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VMOVDQU", "true", "(= dst src)", None, MemoryEffect::Load { addr: "addr", width: 256 }, SideEffect::None, &[]),
    x86_row!("VADDPS", "true", "(= dst (fp.add.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VADDPD", "true", "(= dst (fp.add.lanes64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VADDSS", "true", "(= dst_f32 (fp.add RNE src1_f32 src2_f32))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VADDSD", "true", "(= dst_f64 (fp.add RNE src1_f64 src2_f64))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSUBPS", "true", "(= dst (fp.sub.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSUBPD", "true", "(= dst (fp.sub.lanes64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMULPS", "true", "(= dst (fp.mul.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMULPD", "true", "(= dst (fp.mul.lanes64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VDIVPS", "true", "(= dst (fp.div.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VDIVPD", "true", "(= dst (fp.div.lanes64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSQRTPS", "true", "(= dst (fp.sqrt.lanes src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSQRTPD", "true", "(= dst (fp.sqrt.lanes64 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMINPS", "true", "(= dst (fp.min.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMAXPS", "true", "(= dst (fp.max.lanes src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VANDPS", "true", "(= dst (bvand src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VORPS", "true", "(= dst (bvor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VXORPS", "true", "(= dst (bvxor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDB", "true", "(= dst (bvadd.lanes32x8 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDW", "true", "(= dst (bvadd.lanes16x16 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDD", "true", "(= dst (bvadd.lanes8x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDQ", "true", "(= dst (bvadd.lanes4x64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBB", "true", "(= dst (bvsub.lanes32x8 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBW", "true", "(= dst (bvsub.lanes16x16 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBD", "true", "(= dst (bvsub.lanes8x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBQ", "true", "(= dst (bvsub.lanes4x64 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMULLD", "true", "(= dst (bvmul.lanes8x32 src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPAND", "true", "(= dst (bvand src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPOR", "true", "(= dst (bvor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPXOR", "true", "(= dst (bvxor src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPANDN", "true", "(= dst (bvand (bvnot src1) src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSLLD", "true", "(= dst (bvshl.lanes8x32 src1 count))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSRLD", "true", "(= dst (bvlshr.lanes8x32 src1 count))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSRAD", "true", "(= dst (bvashr.lanes8x32 src1 count))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPERM2I128", "true", "(= dst (vperm2i128 src1 src2 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPERMD", "true", "(= dst (vpermd src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPERMQ", "true", "(= dst (vpermq src1 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFMADD213PS", "true", "(= dst (fp.fma.lanes src1 dst src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFMADD213PD", "true", "(= dst (fp.fma.lanes64 src1 dst src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VZEROUPPER", "true", "(= ymm_hi (_ bv0 128))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 6. AVX-512 EVEX & Opmask Instructions (64 rows)
    // =========================================================================
    x86_row!("VMOVDQA32", "(aligned addr 64)", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VMOVDQA64", "(aligned addr 64)", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VMOVDQU32", "true", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VMOVDQU64", "true", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VMOVDQU8", "true", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VMOVDQU16", "true", "(= dst (evex_mask k src))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VADDPS_ZMM", "true", "(= dst (evex_mask k (fp.add.lanes16 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VADDPD_ZMM", "true", "(= dst (evex_mask k (fp.add.lanes8 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSUBPS_ZMM", "true", "(= dst (evex_mask k (fp.sub.lanes16 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSUBPD_ZMM", "true", "(= dst (evex_mask k (fp.sub.lanes8 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMULPS_ZMM", "true", "(= dst (evex_mask k (fp.mul.lanes16 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VMULPD_ZMM", "true", "(= dst (evex_mask k (fp.mul.lanes8 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VDIVPS_ZMM", "true", "(= dst (evex_mask k (fp.div.lanes16 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VDIVPD_ZMM", "true", "(= dst (evex_mask k (fp.div.lanes8 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSQRTPS_ZMM", "true", "(= dst (evex_mask k (fp.sqrt.lanes16 src1)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VSQRTPD_ZMM", "true", "(= dst (evex_mask k (fp.sqrt.lanes8 src1)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFMADD231PS", "true", "(= dst (evex_mask k (fp.fma.lanes16 src1 src2 dst)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFMADD231PD", "true", "(= dst (evex_mask k (fp.fma.lanes8 src1 src2 dst)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFNMADD231PS", "true", "(= dst (evex_mask k (fp.fnma.lanes16 src1 src2 dst)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VFNMADD231PD", "true", "(= dst (evex_mask k (fp.fnma.lanes8 src1 src2 dst)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDD_ZMM", "true", "(= dst (evex_mask k (bvadd.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPADDQ_ZMM", "true", "(= dst (evex_mask k (bvadd.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBD_ZMM", "true", "(= dst (evex_mask k (bvsub.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPSUBQ_ZMM", "true", "(= dst (evex_mask k (bvsub.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMULLD_ZMM", "true", "(= dst (evex_mask k (bvmul.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMULLQ", "true", "(= dst (evex_mask k (bvmul.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPANDD", "true", "(= dst (evex_mask k (bvand src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPANDQ", "true", "(= dst (evex_mask k (bvand src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPORD", "true", "(= dst (evex_mask k (bvor src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPORQ", "true", "(= dst (evex_mask k (bvor src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPXORD", "true", "(= dst (evex_mask k (bvxor src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPXORQ", "true", "(= dst (evex_mask k (bvxor src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPANDND", "true", "(= dst (evex_mask k (bvand (bvnot src1) src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPANDNQ", "true", "(= dst (evex_mask k (bvand (bvnot src1) src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMINSD", "true", "(= dst (evex_mask k (bvsmin.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMAXSD", "true", "(= dst (evex_mask k (bvsmax.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMINUD", "true", "(= dst (evex_mask k (bvumin.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMAXUD", "true", "(= dst (evex_mask k (bvumax.lanes16x32 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMINSQ", "true", "(= dst (evex_mask k (bvsmin.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMAXSQ", "true", "(= dst (evex_mask k (bvsmax.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMINUQ", "true", "(= dst (evex_mask k (bvumin.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPMAXUQ", "true", "(= dst (evex_mask k (bvumax.lanes8x64 src1 src2)))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPCMPD", "true", "(= kdst (vpcmpd src1 src2 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPCMPQ", "true", "(= kdst (vpcmpq src1 src2 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPCMPUD", "true", "(= kdst (vpcmpud src1 src2 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPCMPUQ", "true", "(= kdst (vpcmpuq src1 src2 imm8))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPTESTMD", "true", "(= kdst (vptestmd src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPTESTMQ", "true", "(= kdst (vptestmq src1 src2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VCOMPRESSD", "true", "(= dst (vcompressd k src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VCOMPRESSQ", "true", "(= dst (vcompressq k src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VEXPANDD", "true", "(= dst (vexpandd k src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VEXPANDQ", "true", "(= dst (vexpandq k src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPERMT2D", "true", "(= dst (vpermt2d src1 src2 src3))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPERMT2Q", "true", "(= dst (vpermt2q src1 src2 src3))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPBROADCASTD", "true", "(= dst (broadcast16x32 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPBROADCASTQ", "true", "(= dst (broadcast8x64 src1))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("VPGATHERDD", "true", "(= dst (vpgatherdd k base idx))", None, MemoryEffect::Load { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("VPSCATTERDD", "true", "(= mem_next (vpscatterdd k base idx src))", None, MemoryEffect::Store { addr: "addr", width: 512 }, SideEffect::None, &[]),
    x86_row!("KMOVW", "true", "(= kdst ksrc)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("KMOVQ", "true", "(= kdst ksrc)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("KANDW", "true", "(= kdst (bvand k1 k2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("KORW", "true", "(= kdst (bvor k1 k2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("KXORW", "true", "(= kdst (bvxor k1 k2))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("KNOTW", "true", "(= kdst (bvnot k1))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 7. System / Privileged / Memory Ordering / Crypto (35 rows)
    // =========================================================================
    x86_row!("SYSCALL", "true", "(and (= rip MSR_LSTAR) (= cs MSR_STAR))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("SYSRET", "(= cpl (_ bv0 2))", "(= rip rcx)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("SYSENTER", "true", "(= rip MSR_SYSENTER_EIP)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("SYSEXIT", "(= cpl (_ bv0 2))", "(= rip rdx)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("IRETQ", "(= cpl (_ bv0 2))", "(and (= rip (mem64 rsp)) (= rflags (mem64 (bvadd rsp (_ bv16 64)))))", None, MemoryEffect::Load { addr: "rsp", width: 64 }, SideEffect::Serializing, ARITH_FLAGS),
    x86_row!("CLI", "(= cpl (_ bv0 2))", "(= if_flag false)", None, MemoryEffect::None, SideEffect::Serializing, &["IF"]),
    x86_row!("STI", "(= cpl (_ bv0 2))", "(= if_flag true)", None, MemoryEffect::None, SideEffect::Serializing, &["IF"]),
    x86_row!("HLT", "(= cpl (_ bv0 2))", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("PAUSE", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("CPUID", "true", "(and (= eax (cpuid_eax eax ecx)) (= ebx (cpuid_ebx eax ecx)))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("RDTSC", "true", "(= edx_eax tsc_counter)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("RDTSCP", "true", "(and (= edx_eax tsc_counter) (= ecx MSR_TSC_AUX))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("RDMSR", "(= cpl (_ bv0 2))", "(= edx_eax (msr ecx))", None, MemoryEffect::None, SideEffect::CsrWrite("MSR"), &[]),
    x86_row!("WRMSR", "(= cpl (_ bv0 2))", "(= (msr ecx) edx_eax)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("RDPMC", "true", "(= edx_eax (pmc ecx))", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("RDFSBASE", "true", "(= dst fs_base)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("RDGSBASE", "true", "(= dst gs_base)", None, MemoryEffect::None, SideEffect::None, &[]),
    x86_row!("WRFSBASE", "true", "(= fs_base src)", None, MemoryEffect::None, SideEffect::CsrWrite("FS_BASE"), &[]),
    x86_row!("WRGSBASE", "true", "(= gs_base src)", None, MemoryEffect::None, SideEffect::CsrWrite("GS_BASE"), &[]),
    x86_row!("SWAPGS", "(= cpl (_ bv0 2))", "(and (= gs_base_next MSR_KERNEL_GS_BASE) (= MSR_KERNEL_GS_BASE_next gs_base))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("INVLPG", "(= cpl (_ bv0 2))", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("INVPCID", "(= cpl (_ bv0 2))", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("MFENCE", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("LFENCE", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("SFENCE", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("CLFLUSH", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("CLFLUSHOPT", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("CLWB", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    x86_row!("LGDT", "(= cpl (_ bv0 2))", "(= gdtr (mem80 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::Serializing, &[]),
    x86_row!("LIDT", "(= cpl (_ bv0 2))", "(= idtr (mem80 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::Serializing, &[]),
    x86_row!("SGDT", "true", "(= (mem80 addr) gdtr)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    x86_row!("SIDT", "true", "(= (mem80 addr) idtr)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    x86_row!("IN", "(= cpl (_ bv0 2))", "(= rax (io_read dx))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("OUT", "(= cpl (_ bv0 2))", "(= (io_port dx) rax)", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    x86_row!("RDRAND", "true", "(= dst rng_val)", None, MemoryEffect::None, SideEffect::Flags, &["CF"]),
];

/// Look up an x86-64 semantics row by mnemonic.
pub fn row(m: &str) -> Option<&'static SemanticsRow> {
    if let Some(r) = X86_ROWS.iter().find(|r| r.mnemonic == m) {
        return Some(r);
    }
    let up = m.to_ascii_uppercase();
    X86_ROWS.iter().find(|r| r.mnemonic == up)
}

const GPR64: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12",
    "r13", "r14", "r15",
];

/// Formal `IsaSemantics` provider for x86-64 (SSE4.2 + AVX-512).
#[derive(Debug, Default, Clone, Copy)]
pub struct X86_64Semantics;

impl IsaSemantics for X86_64Semantics {
    fn target(&self) -> IsaTarget {
        IsaTarget::X86_64Avx512
    }

    fn spec_version(&self) -> u32 {
        1
    }

    fn spec_sha256(&self) -> [u8; 32] {
        table_spec_sha256("x86_64_avx512-v1", X86_ROWS)
    }

    fn decode(&self, pc: u64, bytes: &[u8]) -> Result<(IsaInstruction, usize), IsaDecodeError> {
        if bytes.is_empty() {
            return Err(IsaDecodeError::Truncated { pc });
        }
        let mut idx = 0usize;
        let mut rex: u8 = 0;
        if bytes[idx] >= 0x40 && bytes[idx] <= 0x4f {
            rex = bytes[idx];
            idx += 1;
            if idx >= bytes.len() {
                return Err(IsaDecodeError::Truncated { pc });
            }
        }
        let rex_r = ((rex >> 2) & 1) as usize;
        let rex_b = (rex & 1) as usize;

        let op = bytes[idx];
        idx += 1;

        let (mnemonic, operands, total_len) = match op {
            0x90 => ("NOP", vec![], idx),
            0xc3 => ("RET", vec![], idx),
            0xcc => ("INT3", vec![], idx),
            0xf4 => ("HLT", vec![], idx),
            0xfa => ("CLI", vec![], idx),
            0xfb => ("STI", vec![], idx),
            0x50..=0x57 => {
                let r = ((op - 0x50) as usize) | (rex_b << 3);
                ("PUSH", vec![IsaOperand::Register(GPR64[r].into())], idx)
            }
            0x58..=0x5f => {
                let r = ((op - 0x58) as usize) | (rex_b << 3);
                ("POP", vec![IsaOperand::Register(GPR64[r].into())], idx)
            }
            0xb8..=0xbf => {
                let r = ((op - 0xb8) as usize) | (rex_b << 3);
                let is_64 = (rex & 0x08) != 0;
                let imm_len = if is_64 { 8 } else { 4 };
                if idx + imm_len > bytes.len() {
                    return Err(IsaDecodeError::Truncated { pc });
                }
                let val = if is_64 {
                    i64::from_le_bytes([
                        bytes[idx],
                        bytes[idx + 1],
                        bytes[idx + 2],
                        bytes[idx + 3],
                        bytes[idx + 4],
                        bytes[idx + 5],
                        bytes[idx + 6],
                        bytes[idx + 7],
                    ]) as i128
                } else {
                    i32::from_le_bytes([
                        bytes[idx],
                        bytes[idx + 1],
                        bytes[idx + 2],
                        bytes[idx + 3],
                    ]) as i128
                };
                (
                    "MOV",
                    vec![
                        IsaOperand::Register(GPR64[r].into()),
                        IsaOperand::Immediate {
                            value: val,
                            width_bits: if is_64 { 64 } else { 32 },
                        },
                    ],
                    idx + imm_len,
                )
            }
            0x01 | 0x29 | 0x21 | 0x09 | 0x31 | 0x39 | 0x89 | 0x8b | 0x8d => {
                if idx >= bytes.len() {
                    return Err(IsaDecodeError::Truncated { pc });
                }
                let modrm = bytes[idx];
                idx += 1;
                let reg = (((modrm >> 3) & 7) as usize) | (rex_r << 3);
                let rm = ((modrm & 7) as usize) | (rex_b << 3);
                let mn = match op {
                    0x01 => "ADD",
                    0x29 => "SUB",
                    0x21 => "AND",
                    0x09 => "OR",
                    0x31 => "XOR",
                    0x39 => "CMP",
                    0x89 | 0x8b => "MOV",
                    0x8d => "LEA",
                    _ => "NOP",
                };
                let (dst, src) = if op == 0x8b || op == 0x8d {
                    (GPR64[reg], GPR64[rm])
                } else {
                    (GPR64[rm], GPR64[reg])
                };
                let operands = if op == 0x89 || op == 0x8b || op == 0x8d {
                    vec![
                        IsaOperand::Register(dst.into()),
                        IsaOperand::Register(src.into()),
                    ]
                } else {
                    vec![
                        IsaOperand::Register(dst.into()),
                        IsaOperand::Register(dst.into()),
                        IsaOperand::Register(src.into()),
                    ]
                };
                (mn, operands, idx)
            }
            0xd3 => {
                if idx >= bytes.len() {
                    return Err(IsaDecodeError::Truncated { pc });
                }
                let modrm = bytes[idx];
                idx += 1;
                let ext = (modrm >> 3) & 7;
                let rm = ((modrm & 7) as usize) | (rex_b << 3);
                let mn = match ext {
                    4 => "SHL",
                    5 => "SHR",
                    7 => "SAR",
                    _ => "SHL",
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(GPR64[rm].into()),
                        IsaOperand::Register(GPR64[rm].into()),
                        IsaOperand::Register("rcx".into()),
                    ],
                    idx,
                )
            }
            0xe8 | 0xe9 => {
                if idx + 4 > bytes.len() {
                    return Err(IsaDecodeError::Truncated { pc });
                }
                let disp = i32::from_le_bytes([
                    bytes[idx],
                    bytes[idx + 1],
                    bytes[idx + 2],
                    bytes[idx + 3],
                ]) as i64;
                let mn = if op == 0xe8 { "CALL" } else { "JMP" };
                (mn, vec![IsaOperand::TargetOffset(disp)], idx + 4)
            }
            0x0f => {
                if idx >= bytes.len() {
                    return Err(IsaDecodeError::Truncated { pc });
                }
                let op2 = bytes[idx];
                idx += 1;
                match op2 {
                    0x05 => ("SYSCALL", vec![], idx),
                    0x0b => ("UD2", vec![], idx),
                    0xaf => {
                        if idx >= bytes.len() {
                            return Err(IsaDecodeError::Truncated { pc });
                        }
                        let modrm = bytes[idx];
                        idx += 1;
                        let reg = (((modrm >> 3) & 7) as usize) | (rex_r << 3);
                        let rm = ((modrm & 7) as usize) | (rex_b << 3);
                        (
                            "IMUL",
                            vec![
                                IsaOperand::Register(GPR64[reg].into()),
                                IsaOperand::Register(GPR64[reg].into()),
                                IsaOperand::Register(GPR64[rm].into()),
                            ],
                            idx,
                        )
                    }
                    0xae => {
                        if idx >= bytes.len() {
                            return Err(IsaDecodeError::Truncated { pc });
                        }
                        let modrm = bytes[idx];
                        idx += 1;
                        let mn = match modrm {
                            0xe8 => "LFENCE",
                            0xf0 => "MFENCE",
                            0xf8 => "SFENCE",
                            _ => "MFENCE",
                        };
                        (mn, vec![], idx)
                    }
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..idx.min(4)].to_vec(),
                        })
                    }
                }
            }
            _ => {
                return Err(IsaDecodeError::InvalidEncoding {
                    pc,
                    lead_bytes: bytes[..idx.min(4)].to_vec(),
                })
            }
        };

        Ok((
            IsaInstruction {
                target: IsaTarget::X86_64Avx512,
                opcode: mnemonic.to_string(),
                encoding: bytes[..total_len].to_vec(),
                operands,
                pc,
            },
            total_len,
        ))
    }

    fn pre_condition(&self, instr: &IsaInstruction, state: &ArchState) -> SymbolicExpr {
        match row(&instr.opcode) {
            Some(r) => row_pre_condition(r, instr, state),
            None => SymbolicExpr::bool_false(),
        }
    }

    fn post_condition(
        &self,
        instr: &IsaInstruction,
        state: &ArchState,
        next_state: &ArchState,
    ) -> SymbolicExpr {
        match row(&instr.opcode) {
            Some(r) => row_post_condition(r, instr, state, next_state),
            None => SymbolicExpr::bool_false(),
        }
    }

    fn memory_effect(&self, instr: &IsaInstruction, state: &ArchState) -> CoreMemoryEffect {
        match row(&instr.opcode) {
            Some(r) => row_core_memory_effect(r, instr, state),
            None => CoreMemoryEffect::none(),
        }
    }

    fn side_effects(&self, instr: &IsaInstruction) -> Vec<CoreSideEffect> {
        match row(&instr.opcode) {
            Some(r) => row_core_side_effects(r),
            None => Vec::new(),
        }
    }
}
