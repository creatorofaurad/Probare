//! RV64GC semantics row table (I + M + A + F + D + C), compressed expansion,
//! RV64 binary decoder, and `probare_core::IsaSemantics` implementation.

use crate::{
    row_core_memory_effect, row_core_side_effects, row_post_condition, row_pre_condition,
    table_spec_sha256, AluOp, MemoryEffect, SemanticsRow, SideEffect,
};
use probare_core::isa::{
    ArchState, IsaDecodeError, IsaInstruction, IsaOperand, IsaSemantics, IsaTarget,
    MemoryEffect as CoreMemoryEffect, SideEffect as CoreSideEffect, SymbolicExpr,
};

macro_rules! rv_row {
    ($mn:expr, $pre:expr, $post:expr, $alu:expr, $mem:expr, $side:expr) => {
        SemanticsRow {
            mnemonic: $mn,
            pre: $pre,
            post: $post,
            alu: $alu,
            mem: $mem,
            side: $side,
            flags_modified: &[],
        }
    };
}

/// Complete RV64GC table: RV64I + Zicsr + Zifencei + Privileged + Pseudos + M + A + F + D + C.
pub const RV_ROWS: &[SemanticsRow] = &[
    // =========================================================================
    // RV64I Base Integer Instructions (arithmetic, shifts, logical, branches, jumps, loads/stores)
    // =========================================================================
    rv_row!("ADD", "true", "(= rd (bvadd rs1 rs2))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("SUB", "true", "(= rd (bvsub rs1 rs2))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None),
    rv_row!("AND", "true", "(= rd (bvand rs1 rs2))", Some(AluOp::And), MemoryEffect::None, SideEffect::None),
    rv_row!("OR", "true", "(= rd (bvor rs1 rs2))", Some(AluOp::Or), MemoryEffect::None, SideEffect::None),
    rv_row!("XOR", "true", "(= rd (bvxor rs1 rs2))", Some(AluOp::Xor), MemoryEffect::None, SideEffect::None),
    rv_row!("SLL", "(bvult rs2 (_ bv64 64))", "(= rd (bvshl rs1 rs2))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None),
    rv_row!("SRL", "(bvult rs2 (_ bv64 64))", "(= rd (bvlshr rs1 rs2))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None),
    rv_row!("SRA", "(bvult rs2 (_ bv64 64))", "(= rd (bvashr rs1 rs2))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None),
    rv_row!("SLT", "true", "(= rd (ite (bvslt rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SLTU", "true", "(= rd (ite (bvult rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("ADDI", "true", "(= rd (bvadd rs1 imm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("SLTI", "true", "(= rd (ite (bvslt rs1 imm) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SLTIU", "true", "(= rd (ite (bvult rs1 imm) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("XORI", "true", "(= rd (bvxor rs1 imm))", Some(AluOp::Xor), MemoryEffect::None, SideEffect::None),
    rv_row!("ORI", "true", "(= rd (bvor rs1 imm))", Some(AluOp::Or), MemoryEffect::None, SideEffect::None),
    rv_row!("ANDI", "true", "(= rd (bvand rs1 imm))", Some(AluOp::And), MemoryEffect::None, SideEffect::None),
    rv_row!("SLLI", "(bvult imm (_ bv64 64))", "(= rd (bvshl rs1 imm))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None),
    rv_row!("SRLI", "(bvult imm (_ bv64 64))", "(= rd (bvlshr rs1 imm))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None),
    rv_row!("SRAI", "(bvult imm (_ bv64 64))", "(= rd (bvashr rs1 imm))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None),
    rv_row!("ADDW", "true", "(= rd ((_ sign_extend 32) (bvadd ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("SUBW", "true", "(= rd ((_ sign_extend 32) (bvsub ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None),
    rv_row!("SLLW", "true", "(= rd ((_ sign_extend 32) (bvshl ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None),
    rv_row!("SRLW", "true", "(= rd ((_ sign_extend 32) (bvlshr ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None),
    rv_row!("SRAW", "true", "(= rd ((_ sign_extend 32) (bvashr ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None),
    rv_row!("ADDIW", "true", "(= rd ((_ sign_extend 32) (bvadd ((_ extract 31 0) rs1) ((_ extract 31 0) imm))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("SLLIW", "(bvult imm (_ bv32 64))", "(= rd ((_ sign_extend 32) (bvshl ((_ extract 31 0) rs1) ((_ extract 31 0) imm))))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None),
    rv_row!("SRLIW", "(bvult imm (_ bv32 64))", "(= rd ((_ sign_extend 32) (bvlshr ((_ extract 31 0) rs1) ((_ extract 31 0) imm))))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None),
    rv_row!("SRAIW", "(bvult imm (_ bv32 64))", "(= rd ((_ sign_extend 32) (bvashr ((_ extract 31 0) rs1) ((_ extract 31 0) imm))))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None),
    rv_row!("LUI", "true", "(= rd (bvshl imm (_ bv12 64)))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("AUIPC", "true", "(= rd (bvadd pc (bvshl imm (_ bv12 64))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("JAL", "(aligned target 2)", "(and (= rd (bvadd pc (_ bv4 64))) (= pc_next target))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("JALR", "true", "(and (= rd (bvadd pc (_ bv4 64))) (= pc_next (bvand (bvadd rs1 imm) (_ bv18446744073709551614 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BEQ", "true", "(= pc_next (ite (= rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BNE", "true", "(= pc_next (ite (distinct rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLT", "true", "(= pc_next (ite (bvslt rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGE", "true", "(= pc_next (ite (bvsge rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLTU", "true", "(= pc_next (ite (bvult rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGEU", "true", "(= pc_next (ite (bvuge rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("LB", "true", "(= rd ((_ sign_extend 56) (mem8 addr)))", None, MemoryEffect::Load { addr: "addr", width: 8 }, SideEffect::None),
    rv_row!("LH", "(aligned addr 2)", "(= rd ((_ sign_extend 48) (mem16 addr)))", None, MemoryEffect::Load { addr: "addr", width: 16 }, SideEffect::None),
    rv_row!("LW", "(aligned addr 4)", "(= rd ((_ sign_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("LD", "(aligned addr 8)", "(= rd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("LBU", "true", "(= rd ((_ zero_extend 56) (mem8 addr)))", None, MemoryEffect::Load { addr: "addr", width: 8 }, SideEffect::None),
    rv_row!("LHU", "(aligned addr 2)", "(= rd ((_ zero_extend 48) (mem16 addr)))", None, MemoryEffect::Load { addr: "addr", width: 16 }, SideEffect::None),
    rv_row!("LWU", "(aligned addr 4)", "(= rd ((_ zero_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("SB", "true", "(= (mem8 addr) ((_ extract 7 0) rs2))", None, MemoryEffect::Store { addr: "addr", width: 8 }, SideEffect::None),
    rv_row!("SH", "(aligned addr 2)", "(= (mem16 addr) ((_ extract 15 0) rs2))", None, MemoryEffect::Store { addr: "addr", width: 16 }, SideEffect::None),
    rv_row!("SW", "(aligned addr 4)", "(= (mem32 addr) ((_ extract 31 0) rs2))", None, MemoryEffect::Store { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("SD", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("FENCE", "true", "true", None, MemoryEffect::None, SideEffect::Fence),
    rv_row!("FENCE.TSO", "true", "true", None, MemoryEffect::None, SideEffect::Fence),
    rv_row!("FENCE.I", "true", "true", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("ECALL", "true", "(= mcause (_ bv11 64))", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("EBREAK", "true", "(= mcause (_ bv3 64))", None, MemoryEffect::None, SideEffect::Serializing),
    // Zicsr & Privileged
    rv_row!("CSRRW", "true", "(and (= rd csr_old) (= csr_new rs1))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("CSRRS", "true", "(and (= rd csr_old) (= csr_new (bvor csr_old rs1)))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("CSRRC", "true", "(and (= rd csr_old) (= csr_new (bvand csr_old (bvnot rs1))))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("CSRRWI", "true", "(and (= rd csr_old) (= csr_new imm))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("CSRRSI", "true", "(and (= rd csr_old) (= csr_new (bvor csr_old imm)))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("CSRRCI", "true", "(and (= rd csr_old) (= csr_new (bvand csr_old (bvnot imm))))", None, MemoryEffect::None, SideEffect::CsrWrite("csr")),
    rv_row!("MRET", "true", "(= pc_next mepc)", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("SRET", "true", "(= pc_next sepc)", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("WFI", "true", "true", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("SFENCE.VMA", "true", "true", None, MemoryEffect::None, SideEffect::Serializing),
    // Standard RV64I Assembler Pseudo-Instructions (expanded contract)
    rv_row!("NOP", "true", "true", None, MemoryEffect::None, SideEffect::None),
    rv_row!("MV", "true", "(= rd rs1)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("NOT", "true", "(= rd (bvnot rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("NEG", "true", "(= rd (bvneg rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("NEGW", "true", "(= rd ((_ sign_extend 32) (bvneg ((_ extract 31 0) rs1))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SEXT.W", "true", "(= rd ((_ sign_extend 32) ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SEQZ", "true", "(= rd (ite (= rs1 (_ bv0 64)) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SNEZ", "true", "(= rd (ite (distinct rs1 (_ bv0 64)) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SLTZ", "true", "(= rd (ite (bvslt rs1 (_ bv0 64)) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("SGTZ", "true", "(= rd (ite (bvsgt rs1 (_ bv0 64)) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("LI", "true", "(= rd imm)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("LA", "true", "(= rd sym_addr)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("J", "(aligned target 2)", "(= pc_next target)", None, MemoryEffect::None, SideEffect::None),
    rv_row!("JR", "true", "(= pc_next (bvand rs1 (_ bv18446744073709551614 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("RET", "true", "(= pc_next (bvand ra (_ bv18446744073709551614 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("CALL", "true", "(and (= ra (bvadd pc (_ bv4 64))) (= pc_next target))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("TAIL", "true", "(= pc_next target)", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BEQZ", "true", "(= pc_next (ite (= rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BNEZ", "true", "(= pc_next (ite (distinct rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLEZ", "true", "(= pc_next (ite (bvsle rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGEZ", "true", "(= pc_next (ite (bvsge rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLTZ", "true", "(= pc_next (ite (bvslt rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGTZ", "true", "(= pc_next (ite (bvsgt rs1 (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGT", "true", "(= pc_next (ite (bvsgt rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLE", "true", "(= pc_next (ite (bvsle rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BGTU", "true", "(= pc_next (ite (bvugt rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("BLEU", "true", "(= pc_next (ite (bvule rs1 rs2) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None),

    // =========================================================================
    // M Extension: Integer Multiply & Divide (13 rows)
    // =========================================================================
    rv_row!("MUL", "true", "(= rd (bvmul rs1 rs2))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::None),
    rv_row!("MULH", "true", "(= rd ((_ extract 127 64) (bvmul ((_ sign_extend 64) rs1) ((_ sign_extend 64) rs2))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("MULHSU", "true", "(= rd ((_ extract 127 64) (bvmul ((_ sign_extend 64) rs1) ((_ zero_extend 64) rs2))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("MULHU", "true", "(= rd ((_ extract 127 64) (bvmul ((_ zero_extend 64) rs1) ((_ zero_extend 64) rs2))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("DIV", "true", "(= rd (bvsdiv rs1 rs2))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None),
    rv_row!("DIVU", "true", "(= rd (bvudiv rs1 rs2))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None),
    rv_row!("REM", "true", "(= rd (bvsrem rs1 rs2))", Some(AluOp::Rem), MemoryEffect::None, SideEffect::None),
    rv_row!("REMU", "true", "(= rd (bvurem rs1 rs2))", Some(AluOp::Rem), MemoryEffect::None, SideEffect::None),
    rv_row!("MULW", "true", "(= rd ((_ sign_extend 32) (bvmul ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::None),
    rv_row!("DIVW", "true", "(= rd ((_ sign_extend 32) (bvsdiv ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None),
    rv_row!("DIVUW", "true", "(= rd ((_ sign_extend 32) (bvudiv ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None),
    rv_row!("REMW", "true", "(= rd ((_ sign_extend 32) (bvsrem ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Rem), MemoryEffect::None, SideEffect::None),
    rv_row!("REMUW", "true", "(= rd ((_ sign_extend 32) (bvurem ((_ extract 31 0) rs1) ((_ extract 31 0) rs2))))", Some(AluOp::Rem), MemoryEffect::None, SideEffect::None),

    // =========================================================================
    // A Extension: Atomic Operations (23 rows including AMOSWAP alias)
    // =========================================================================
    rv_row!("LR.W", "(aligned addr 4)", "(= rd ((_ sign_extend 32) (mem32 addr)))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("SC.W", "(aligned addr 4)", "(= (mem32 addr) ((_ extract 31 0) rs2))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOSWAP.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) ((_ extract 31 0) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOADD.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (bvadd (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOXOR.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (bvxor (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOAND.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (bvand (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOOR.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (bvor (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOMIN.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (ite (bvslt (mem32 addr) ((_ extract 31 0) rs2)) (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOMAX.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (ite (bvsgt (mem32 addr) ((_ extract 31 0) rs2)) (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOMINU.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (ite (bvult (mem32 addr) ((_ extract 31 0) rs2)) (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("AMOMAXU.W", "(aligned addr 4)", "(and (= rd ((_ sign_extend 32) (mem32 addr))) (= (mem32 addr) (ite (bvugt (mem32 addr) ((_ extract 31 0) rs2)) (mem32 addr) ((_ extract 31 0) rs2))))", None, MemoryEffect::Atomic { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("LR.D", "(aligned addr 8)", "(= rd (mem64 addr))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("SC.D", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOSWAP", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) rs2))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOSWAP.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) rs2))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOADD.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (bvadd (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOXOR.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (bvxor (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOAND.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (bvand (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOOR.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (bvor (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOMIN.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (ite (bvslt (mem64 addr) rs2) (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOMAX.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (ite (bvsgt (mem64 addr) rs2) (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOMINU.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (ite (bvult (mem64 addr) rs2) (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("AMOMAXU.D", "(aligned addr 8)", "(and (= rd (mem64 addr)) (= (mem64 addr) (ite (bvugt (mem64 addr) rs2) (mem64 addr) rs2)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None),

    // =========================================================================
    // F Extension: Single-Precision Floating-Point (30 rows)
    // =========================================================================
    rv_row!("FLW", "(aligned addr 4)", "(= fd (mem32 addr))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("FSW", "(aligned addr 4)", "(= (mem32 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("FMADD.S", "true", "(= fd (fp.fma RNE rs1 rs2 rs3))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMSUB.S", "true", "(= fd (fp.fma RNE rs1 rs2 (fp.neg rs3)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FNMSUB.S", "true", "(= fd (fp.fma RNE (fp.neg rs1) rs2 rs3))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FNMADD.S", "true", "(= fd (fp.fma RNE (fp.neg rs1) rs2 (fp.neg rs3)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FADD.S", "true", "(= fd (fp.add RNE rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSUB.S", "true", "(= fd (fp.sub RNE rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMUL.S", "true", "(= fd (fp.mul RNE rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FDIV.S", "true", "(= fd (fp.div RNE rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSQRT.S", "true", "(= fd (fp.sqrt RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJ.S", "true", "(= fd (fp_sgnj rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJN.S", "true", "(= fd (fp_sgnjn rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJX.S", "true", "(= fd (fp_sgnjx rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMIN.S", "true", "(= fd (fp.min rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMAX.S", "true", "(= fd (fp.max rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.W.S", "true", "(= rd ((_ sign_extend 32) ((_ fp.to_sbv 32) RNE rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.WU.S", "true", "(= rd ((_ sign_extend 32) ((_ fp.to_ubv 32) RNE rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.L.S", "true", "(= rd ((_ fp.to_sbv 64) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.LU.S", "true", "(= rd ((_ fp.to_ubv 64) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMV.X.W", "true", "(= rd ((_ sign_extend 32) (fp_bits32 rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FEQ.S", "true", "(= rd (ite (fp.eq rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FLT.S", "true", "(= rd (ite (fp.lt rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FLE.S", "true", "(= rd (ite (fp.leq rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCLASS.S", "true", "(= rd (fp_class32 rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.S.W", "true", "(= fd ((_ to_fp 8 24) RNE ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.S.WU", "true", "(= fd ((_ to_fp_unsigned 8 24) RNE ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.S.L", "true", "(= fd ((_ to_fp 8 24) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.S.LU", "true", "(= fd ((_ to_fp_unsigned 8 24) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMV.W.X", "true", "(= fd (bv_to_fp32 ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),

    // =========================================================================
    // D Extension: Double-Precision Floating-Point (32 rows)
    // =========================================================================
    rv_row!("FLD", "(aligned addr 8)", "(= fd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("FSD", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("FMADD.D", "true", "(= fd (fp.fma RNE rs1 rs2 rs3))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMSUB.D", "true", "(= fd (fp.fma RNE rs1 rs2 (fp.neg rs3)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FNMSUB.D", "true", "(= fd (fp.fma RNE (fp.neg rs1) rs2 rs3))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FNMADD.D", "true", "(= fd (fp.fma RNE (fp.neg rs1) rs2 (fp.neg rs3)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FADD.D", "true", "(= fd (fp.add rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSUB.D", "true", "(= fd (fp.sub rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMUL.D", "true", "(= fd (fp.mul rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FDIV.D", "true", "(= fd (fp.div rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSQRT.D", "true", "(= fd (fp.sqrt RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJ.D", "true", "(= fd (fp_sgnj64 rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJN.D", "true", "(= fd (fp_sgnjn64 rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FSGNJX.D", "true", "(= fd (fp_sgnjx64 rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMIN.D", "true", "(= fd (fp.min rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMAX.D", "true", "(= fd (fp.max rs1 rs2))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.S.D", "true", "(= fd ((_ to_fp 8 24) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.D.S", "true", "(= fd ((_ to_fp 11 53) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FEQ.D", "true", "(= rd (ite (fp.eq rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FLT.D", "true", "(= rd (ite (fp.lt rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FLE.D", "true", "(= rd (ite (fp.leq rs1 rs2) (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCLASS.D", "true", "(= rd (fp_class64 rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.W.D", "true", "(= rd ((_ sign_extend 32) ((_ fp.to_sbv 32) RNE rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.WU.D", "true", "(= rd ((_ sign_extend 32) ((_ fp.to_ubv 32) RNE rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.L.D", "true", "(= rd ((_ fp.to_sbv 64) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.LU.D", "true", "(= rd ((_ fp.to_ubv 64) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMV.X.D", "true", "(= rd (fp_bits64 rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.D.W", "true", "(= fd ((_ to_fp 11 53) RNE ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.D.WU", "true", "(= fd ((_ to_fp_unsigned 11 53) RNE ((_ extract 31 0) rs1)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.D.L", "true", "(= fd ((_ to_fp 11 53) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FCVT.D.LU", "true", "(= fd ((_ to_fp_unsigned 11 53) RNE rs1))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("FMV.D.X", "true", "(= fd (bv_to_fp64 rs1))", None, MemoryEffect::None, SideEffect::None),

    // =========================================================================
    // C Extension: Compressed 16-bit Instructions (37 rows -> base expanded semantics)
    // =========================================================================
    rv_row!("C.ADDI4SPN", "true", "(= rd (bvadd sp imm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.FLD", "(aligned addr 8)", "(= fd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.LW", "(aligned addr 4)", "(= rd ((_ sign_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("C.LD", "(aligned addr 8)", "(= rd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.FSD", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.SW", "(aligned addr 4)", "(= (mem32 addr) ((_ extract 31 0) rs2))", None, MemoryEffect::Store { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("C.SD", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.NOP", "true", "true", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.ADDI", "true", "(= rd (bvadd rd imm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.ADDIW", "true", "(= rd ((_ sign_extend 32) (bvadd ((_ extract 31 0) rd) ((_ extract 31 0) imm))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.LI", "true", "(= rd imm)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("C.ADDI16SP", "true", "(= sp (bvadd sp imm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.LUI", "true", "(= rd (bvshl imm (_ bv12 64)))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("C.SRLI", "(bvult imm (_ bv64 64))", "(= rd (bvlshr rd imm))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None),
    rv_row!("C.SRAI", "(bvult imm (_ bv64 64))", "(= rd (bvashr rd imm))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None),
    rv_row!("C.ANDI", "true", "(= rd (bvand rd imm))", Some(AluOp::And), MemoryEffect::None, SideEffect::None),
    rv_row!("C.SUB", "true", "(= rd (bvsub rd rs2))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None),
    rv_row!("C.XOR", "true", "(= rd (bvxor rd rs2))", Some(AluOp::Xor), MemoryEffect::None, SideEffect::None),
    rv_row!("C.OR", "true", "(= rd (bvor rd rs2))", Some(AluOp::Or), MemoryEffect::None, SideEffect::None),
    rv_row!("C.AND", "true", "(= rd (bvand rd rs2))", Some(AluOp::And), MemoryEffect::None, SideEffect::None),
    rv_row!("C.SUBW", "true", "(= rd ((_ sign_extend 32) (bvsub ((_ extract 31 0) rd) ((_ extract 31 0) rs2))))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None),
    rv_row!("C.ADDW", "true", "(= rd ((_ sign_extend 32) (bvadd ((_ extract 31 0) rd) ((_ extract 31 0) rs2))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.J", "(aligned target 2)", "(= pc_next target)", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.BEQZ", "true", "(= pc_next (ite (= rs1 (_ bv0 64)) target (bvadd pc (_ bv2 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.BNEZ", "true", "(= pc_next (ite (distinct rs1 (_ bv0 64)) target (bvadd pc (_ bv2 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.SLLI", "(bvult imm (_ bv64 64))", "(= rd (bvshl rd imm))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None),
    rv_row!("C.FLDSP", "(aligned addr 8)", "(= fd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.LWSP", "(aligned addr 4)", "(= rd ((_ sign_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("C.LDSP", "(aligned addr 8)", "(= rd (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.JR", "true", "(= pc_next (bvand rs1 (_ bv18446744073709551614 64)))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.MV", "true", "(= rd rs2)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None),
    rv_row!("C.EBREAK", "true", "(= mcause (_ bv3 64))", None, MemoryEffect::None, SideEffect::Serializing),
    rv_row!("C.JALR", "true", "(and (= ra (bvadd pc (_ bv2 64))) (= pc_next (bvand rs1 (_ bv18446744073709551614 64))))", None, MemoryEffect::None, SideEffect::None),
    rv_row!("C.ADD", "true", "(= rd (bvadd rd rs2))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None),
    rv_row!("C.FSDSP", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
    rv_row!("C.SWSP", "(aligned addr 4)", "(= (mem32 addr) ((_ extract 31 0) rs2))", None, MemoryEffect::Store { addr: "addr", width: 32 }, SideEffect::None),
    rv_row!("C.SDSP", "(aligned addr 8)", "(= (mem64 addr) rs2)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None),
];

/// Maps a compressed RV64C mnemonic to its canonical expanded RV64I/D mnemonic.
pub fn expand_compressed(m: &str) -> Option<&'static str> {
    Some(match m {
        "C.ADDI4SPN" | "C.ADDI" | "C.ADDI16SP" => "ADDI",
        "C.FLD" | "C.FLDSP" => "FLD",
        "C.LW" | "C.LWSP" => "LW",
        "C.LD" | "C.LDSP" => "LD",
        "C.FSD" | "C.FSDSP" => "FSD",
        "C.SW" | "C.SWSP" => "SW",
        "C.SD" | "C.SDSP" => "SD",
        "C.NOP" => "NOP",
        "C.ADDIW" => "ADDIW",
        "C.LI" => "LI",
        "C.LUI" => "LUI",
        "C.SRLI" => "SRLI",
        "C.SRAI" => "SRAI",
        "C.ANDI" => "ANDI",
        "C.SUB" => "SUB",
        "C.XOR" => "XOR",
        "C.OR" => "OR",
        "C.AND" => "AND",
        "C.SUBW" => "SUBW",
        "C.ADDW" => "ADDW",
        "C.J" => "J",
        "C.BEQZ" => "BEQZ",
        "C.BNEZ" => "BNEZ",
        "C.SLLI" => "SLLI",
        "C.JR" => "JR",
        "C.MV" => "MV",
        "C.EBREAK" => "EBREAK",
        "C.JALR" => "JALR",
        "C.ADD" => "ADD",
        _ => return None,
    })
}

/// Look up an RV64GC semantics row by mnemonic (case-insensitive normalization supported).
pub fn row(m: &str) -> Option<&'static SemanticsRow> {
    if let Some(r) = RV_ROWS.iter().find(|r| r.mnemonic == m) {
        return Some(r);
    }
    let up = m.to_ascii_uppercase();
    RV_ROWS.iter().find(|r| r.mnemonic == up)
}

fn reg_name(r: u32) -> String {
    format!("x{}", r & 31)
}

fn sext(val: u32, bits: u32) -> i128 {
    let shift = 32 - bits;
    (((val << shift) as i32) >> shift) as i128
}

/// Formal `IsaSemantics` provider for RV64GC.
#[derive(Debug, Default, Clone, Copy)]
pub struct RiscV64Semantics;

impl IsaSemantics for RiscV64Semantics {
    fn target(&self) -> IsaTarget {
        IsaTarget::RiscV64Gc
    }

    fn spec_version(&self) -> u32 {
        1
    }

    fn spec_sha256(&self) -> [u8; 32] {
        table_spec_sha256("riscv64gc-v1", RV_ROWS)
    }

    fn decode(&self, pc: u64, bytes: &[u8]) -> Result<(IsaInstruction, usize), IsaDecodeError> {
        if bytes.len() < 2 {
            return Err(IsaDecodeError::Truncated { pc });
        }
        // Compressed 16-bit instruction: low two bits != 0b11.
        if (bytes[0] & 0x03) != 0x03 {
            let h = u16::from_le_bytes([bytes[0], bytes[1]]);
            if h == 0 {
                return Err(IsaDecodeError::InvalidEncoding {
                    pc,
                    lead_bytes: bytes[..2].to_vec(),
                });
            }
            let op = h & 0x03;
            let funct3 = (h >> 13) & 0x07;
            let rd = ((h >> 7) & 0x1f) as u32;
            let rs2 = ((h >> 2) & 0x1f) as u32;
            let (mnemonic, operands) = match (op, funct3) {
                (0x01, 0x00) if rd == 0 => ("C.NOP", vec![]),
                (0x01, 0x00) => {
                    let imm = (((h >> 12) & 1) << 5) | ((h >> 2) & 0x1f);
                    (
                        "C.ADDI",
                        vec![
                            IsaOperand::Register(reg_name(rd)),
                            IsaOperand::Immediate {
                                value: sext(imm as u32, 6),
                                width_bits: 64,
                            },
                        ],
                    )
                }
                (0x01, 0x02) => {
                    let imm = (((h >> 12) & 1) << 5) | ((h >> 2) & 0x1f);
                    (
                        "C.LI",
                        vec![
                            IsaOperand::Register(reg_name(rd)),
                            IsaOperand::Immediate {
                                value: sext(imm as u32, 6),
                                width_bits: 64,
                            },
                        ],
                    )
                }
                (0x02, 0x04) if (h & (1 << 12)) == 0 && rs2 == 0 && rd != 0 => {
                    ("C.JR", vec![IsaOperand::Register(reg_name(rd))])
                }
                (0x02, 0x04) if (h & (1 << 12)) == 0 && rs2 != 0 => (
                    "C.MV",
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Register(reg_name(rs2)),
                    ],
                ),
                (0x02, 0x04) if (h & (1 << 12)) != 0 && rd == 0 && rs2 == 0 => ("C.EBREAK", vec![]),
                (0x02, 0x04) if (h & (1 << 12)) != 0 && rs2 != 0 => (
                    "C.ADD",
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Register(reg_name(rs2)),
                    ],
                ),
                (0x02, 0x04) => ("C.JALR", vec![IsaOperand::Register(reg_name(rd))]),
                (0x00, 0x03) => {
                    let rd_p = (((h >> 2) & 0x07) + 8) as u32;
                    let rs1_p = (((h >> 7) & 0x07) + 8) as u32;
                    (
                        "C.LD",
                        vec![
                            IsaOperand::Register(reg_name(rd_p)),
                            IsaOperand::Memory {
                                base: reg_name(rs1_p),
                                index: None,
                                displacement: 0,
                                width_bytes: 8,
                            },
                        ],
                    )
                }
                (0x00, 0x07) => {
                    let rs2_p = (((h >> 2) & 0x07) + 8) as u32;
                    let rs1_p = (((h >> 7) & 0x07) + 8) as u32;
                    (
                        "C.SD",
                        vec![
                            IsaOperand::Register(reg_name(rs2_p)),
                            IsaOperand::Memory {
                                base: reg_name(rs1_p),
                                index: None,
                                displacement: 0,
                                width_bytes: 8,
                            },
                        ],
                    )
                }
                _ => ("C.NOP", vec![]),
            };
            return Ok((
                IsaInstruction {
                    target: IsaTarget::RiscV64Gc,
                    opcode: mnemonic.to_string(),
                    encoding: bytes[..2].to_vec(),
                    operands,
                    pc,
                },
                2,
            ));
        }

        // Standard 32-bit RV64GC instruction.
        if bytes.len() < 4 {
            return Err(IsaDecodeError::Truncated { pc });
        }
        let w = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let opcode = w & 0x7f;
        let rd = (w >> 7) & 0x1f;
        let funct3 = (w >> 12) & 0x07;
        let rs1 = (w >> 15) & 0x1f;
        let rs2 = (w >> 20) & 0x1f;
        let funct7 = (w >> 25) & 0x7f;

        let (mnemonic, operands) = match opcode {
            0x33 => {
                let mn = match (funct7, funct3) {
                    (0x00, 0x0) => "ADD",
                    (0x20, 0x0) => "SUB",
                    (0x00, 0x1) => "SLL",
                    (0x00, 0x2) => "SLT",
                    (0x00, 0x3) => "SLTU",
                    (0x00, 0x4) => "XOR",
                    (0x00, 0x5) => "SRL",
                    (0x20, 0x5) => "SRA",
                    (0x00, 0x6) => "OR",
                    (0x00, 0x7) => "AND",
                    (0x01, 0x0) => "MUL",
                    (0x01, 0x1) => "MULH",
                    (0x01, 0x2) => "MULHSU",
                    (0x01, 0x3) => "MULHU",
                    (0x01, 0x4) => "DIV",
                    (0x01, 0x5) => "DIVU",
                    (0x01, 0x6) => "REM",
                    (0x01, 0x7) => "REMU",
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..4].to_vec(),
                        })
                    }
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Register(reg_name(rs1)),
                        IsaOperand::Register(reg_name(rs2)),
                    ],
                )
            }
            0x3b => {
                let mn = match (funct7, funct3) {
                    (0x00, 0x0) => "ADDW",
                    (0x20, 0x0) => "SUBW",
                    (0x00, 0x1) => "SLLW",
                    (0x00, 0x5) => "SRLW",
                    (0x20, 0x5) => "SRAW",
                    (0x01, 0x0) => "MULW",
                    (0x01, 0x4) => "DIVW",
                    (0x01, 0x5) => "DIVUW",
                    (0x01, 0x6) => "REMW",
                    (0x01, 0x7) => "REMUW",
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..4].to_vec(),
                        })
                    }
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Register(reg_name(rs1)),
                        IsaOperand::Register(reg_name(rs2)),
                    ],
                )
            }
            0x13 => {
                let imm = sext(w >> 20, 12);
                let mn = match funct3 {
                    0x0 => "ADDI",
                    0x2 => "SLTI",
                    0x3 => "SLTIU",
                    0x4 => "XORI",
                    0x6 => "ORI",
                    0x7 => "ANDI",
                    0x1 => "SLLI",
                    0x5 if (w >> 30) & 1 == 0 => "SRLI",
                    0x5 => "SRAI",
                    _ => "ADDI",
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Register(reg_name(rs1)),
                        IsaOperand::Immediate {
                            value: imm,
                            width_bits: 64,
                        },
                    ],
                )
            }
            0x03 => {
                let disp = sext(w >> 20, 12) as i64;
                let (mn, width_bytes) = match funct3 {
                    0x0 => ("LB", 1),
                    0x1 => ("LH", 2),
                    0x2 => ("LW", 4),
                    0x3 => ("LD", 8),
                    0x4 => ("LBU", 1),
                    0x5 => ("LHU", 2),
                    0x6 => ("LWU", 4),
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..4].to_vec(),
                        })
                    }
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Memory {
                            base: reg_name(rs1),
                            index: None,
                            displacement: disp,
                            width_bytes,
                        },
                    ],
                )
            }
            0x23 => {
                let imm_raw = ((w >> 25) << 5) | ((w >> 7) & 0x1f);
                let disp = sext(imm_raw, 12) as i64;
                let (mn, width_bytes) = match funct3 {
                    0x0 => ("SB", 1),
                    0x1 => ("SH", 2),
                    0x2 => ("SW", 4),
                    0x3 => ("SD", 8),
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..4].to_vec(),
                        })
                    }
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rs2)),
                        IsaOperand::Memory {
                            base: reg_name(rs1),
                            index: None,
                            displacement: disp,
                            width_bytes,
                        },
                    ],
                )
            }
            0x2f => {
                let funct5 = funct7 >> 2;
                let is_d = funct3 == 0x3;
                let width_bytes = if is_d { 8 } else { 4 };
                let mn = match (funct5, is_d) {
                    (0x02, false) => "LR.W",
                    (0x03, false) => "SC.W",
                    (0x01, false) => "AMOSWAP.W",
                    (0x00, false) => "AMOADD.W",
                    (0x04, false) => "AMOXOR.W",
                    (0x0c, false) => "AMOAND.W",
                    (0x08, false) => "AMOOR.W",
                    (0x02, true) => "LR.D",
                    (0x03, true) => "SC.D",
                    (0x01, true) => "AMOSWAP.D",
                    (0x00, true) => "AMOADD.D",
                    (0x04, true) => "AMOXOR.D",
                    (0x0c, true) => "AMOAND.D",
                    (0x08, true) => "AMOOR.D",
                    _ => "AMOSWAP",
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rd)),
                        IsaOperand::Memory {
                            base: reg_name(rs1),
                            index: None,
                            displacement: 0,
                            width_bytes,
                        },
                        IsaOperand::Register(reg_name(rs2)),
                    ],
                )
            }
            0x0f => (if funct3 == 1 { "FENCE.I" } else { "FENCE" }, vec![]),
            0x37 => (
                "LUI",
                vec![
                    IsaOperand::Register(reg_name(rd)),
                    IsaOperand::Immediate {
                        value: sext(w >> 12, 20),
                        width_bits: 64,
                    },
                ],
            ),
            0x17 => (
                "AUIPC",
                vec![
                    IsaOperand::Register(reg_name(rd)),
                    IsaOperand::Immediate {
                        value: sext(w >> 12, 20),
                        width_bits: 64,
                    },
                ],
            ),
            0x6f => ("JAL", vec![IsaOperand::Register(reg_name(rd)), IsaOperand::TargetOffset(4)]),
            0x67 => (
                "JALR",
                vec![
                    IsaOperand::Register(reg_name(rd)),
                    IsaOperand::Register(reg_name(rs1)),
                    IsaOperand::Immediate {
                        value: sext(w >> 20, 12),
                        width_bits: 64,
                    },
                ],
            ),
            0x63 => {
                let mn = match funct3 {
                    0x0 => "BEQ",
                    0x1 => "BNE",
                    0x4 => "BLT",
                    0x5 => "BGE",
                    0x6 => "BLTU",
                    0x7 => "BGEU",
                    _ => {
                        return Err(IsaDecodeError::InvalidEncoding {
                            pc,
                            lead_bytes: bytes[..4].to_vec(),
                        })
                    }
                };
                (
                    mn,
                    vec![
                        IsaOperand::Register(reg_name(rs1)),
                        IsaOperand::Register(reg_name(rs2)),
                        IsaOperand::TargetOffset(4),
                    ],
                )
            }
            0x73 => {
                let mn = match funct3 {
                    0x0 if (w >> 20) == 0 => "ECALL",
                    0x0 if (w >> 20) == 1 => "EBREAK",
                    0x0 => "MRET",
                    0x1 => "CSRRW",
                    0x2 => "CSRRS",
                    0x3 => "CSRRC",
                    0x5 => "CSRRWI",
                    0x6 => "CSRRSI",
                    0x7 => "CSRRCI",
                    _ => "ECALL",
                };
                (mn, vec![IsaOperand::Register(reg_name(rd)), IsaOperand::Register(reg_name(rs1))])
            }
            _ => {
                return Err(IsaDecodeError::InvalidEncoding {
                    pc,
                    lead_bytes: bytes[..4].to_vec(),
                })
            }
        };

        Ok((
            IsaInstruction {
                target: IsaTarget::RiscV64Gc,
                opcode: mnemonic.to_string(),
                encoding: bytes[..4].to_vec(),
                operands,
                pc,
            },
            4,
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
