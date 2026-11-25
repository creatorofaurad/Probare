//! ARMv9-A semantics row table (~190 rows across data-proc, imm, load/store, branch,
//! system, and SIMD/FP/NEON), AArch64 32-bit decoder, and `IsaSemantics` impl.

use crate::{
    row_core_memory_effect, row_core_side_effects, row_post_condition, row_pre_condition,
    table_spec_sha256, AluOp, MemoryEffect, SemanticsRow, SideEffect,
};
use probare_core::isa::{
    ArchState, IsaDecodeError, IsaInstruction, IsaOperand, IsaSemantics, IsaTarget,
    MemoryEffect as CoreMemoryEffect, SideEffect as CoreSideEffect, SymbolicExpr,
};

const NZCV: &[&str] = &["N", "Z", "C", "V"];

macro_rules! arm_row {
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

/// Complete ARMv9-A semantics table (190 rows).
pub const ARM_ROWS: &[SemanticsRow] = &[
    // =========================================================================
    // 1. Data-Processing Register (52 rows)
    // =========================================================================
    arm_row!("ADD", "true", "(= rd (bvadd rn rm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADDS", "true", "(and (= rd (bvadd rn rm)) (= nzcv (add_flags rn rm)))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("SUB", "true", "(= rd (bvsub rn rm))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SUBS", "true", "(and (= rd (bvsub rn rm)) (= nzcv (sub_flags rn rm)))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("ADC", "true", "(= rd (bvadd (bvadd rn rm) c_bv))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADCS", "true", "(and (= rd (bvadd (bvadd rn rm) c_bv)) (= nzcv (adc_flags rn rm c_bv)))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("SBC", "true", "(= rd (bvsub (bvadd rn (bvnot rm)) (bvsub (_ bv1 64) c_bv)))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SBCS", "true", "(and (= rd (bvsub rn rm)) (= nzcv (sbc_flags rn rm c_bv)))", Some(AluOp::Sub), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("NEG", "true", "(= rd (bvneg rm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("NEGS", "true", "(and (= rd (bvneg rm)) (= nzcv (sub_flags (_ bv0 64) rm)))", None, MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("AND", "true", "(= rd (bvand rn rm))", Some(AluOp::And), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ANDS", "true", "(and (= rd (bvand rn rm)) (= nzcv (logic_nzcv (bvand rn rm))))", Some(AluOp::And), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("ORR", "true", "(= rd (bvor rn rm))", Some(AluOp::Or), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ORN", "true", "(= rd (bvor rn (bvnot rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("EOR", "true", "(= rd (bvxor rn rm))", Some(AluOp::Xor), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("EON", "true", "(= rd (bvxor rn (bvnot rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BIC", "true", "(= rd (bvand rn (bvnot rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BICS", "true", "(and (= rd (bvand rn (bvnot rm))) (= nzcv (logic_nzcv rd)))", None, MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("MVN", "true", "(= rd (bvnot rm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("TST", "true", "(= nzcv (logic_nzcv (bvand rn rm)))", Some(AluOp::And), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("CMP", "true", "(= nzcv (sub_flags rn rm))", Some(AluOp::Cmp), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("CMN", "true", "(= nzcv (add_flags rn rm))", Some(AluOp::Add), MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("LSLV", "true", "(= rd (bvshl rn (bvurem rm (_ bv64 64))))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("LSRV", "true", "(= rd (bvlshr rn (bvurem rm (_ bv64 64))))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ASRV", "true", "(= rd (bvashr rn (bvurem rm (_ bv64 64))))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("RORV", "true", "(= rd (bvror rn (bvurem rm (_ bv64 64))))", Some(AluOp::Ror), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("LSL", "true", "(= rd (bvshl rn rm))", Some(AluOp::Shl), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("LSR", "true", "(= rd (bvlshr rn rm))", Some(AluOp::Shr), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ASR", "true", "(= rd (bvashr rn rm))", Some(AluOp::Sar), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ROR", "true", "(= rd (bvror rn rm))", Some(AluOp::Ror), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MUL", "true", "(= rd (bvmul rn rm))", Some(AluOp::Mul), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MADD", "true", "(= rd (bvadd ra (bvmul rn rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MSUB", "true", "(= rd (bvsub ra (bvmul rn rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MNEG", "true", "(= rd (bvneg (bvmul rn rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SMULL", "true", "(= rd (bvmul ((_ sign_extend 32) wn) ((_ sign_extend 32) wm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UMULL", "true", "(= rd (bvmul ((_ zero_extend 32) wn) ((_ zero_extend 32) wm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SMULH", "true", "(= rd ((_ extract 127 64) (bvmul ((_ sign_extend 64) rn) ((_ sign_extend 64) rm))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UMULH", "true", "(= rd ((_ extract 127 64) (bvmul ((_ zero_extend 64) rn) ((_ zero_extend 64) rm))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SDIV", "true", "(= rd (ite (= rm (_ bv0 64)) (_ bv0 64) (bvsdiv rn rm)))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UDIV", "true", "(= rd (ite (= rm (_ bv0 64)) (_ bv0 64) (bvudiv rn rm)))", Some(AluOp::Div), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CLS", "true", "(= rd (cls rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CLZ", "true", "(= rd (clz rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("RBIT", "true", "(= rd (rbit64 rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("REV", "true", "(= rd (bswap64 rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("REV16", "true", "(= rd (rev16 rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("REV32", "true", "(= rd (rev32 rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CSEL", "true", "(= rd (ite cond rn rm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CSINC", "true", "(= rd (ite cond rn (bvadd rm (_ bv1 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CSINV", "true", "(= rd (ite cond rn (bvnot rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CSNEG", "true", "(= rd (ite cond rn (bvneg rm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CSET", "true", "(= rd (ite cond (_ bv1 64) (_ bv0 64)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("EXTR", "true", "(= rd (extr rn rm lsb))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 2. Data-Processing Immediate & Bitfield (12 rows)
    // =========================================================================
    arm_row!("MOV", "true", "(= rd rm)", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MOVZ", "true", "(= rd (bvshl imm16 shift))", Some(AluOp::Mov), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MOVN", "true", "(= rd (bvnot (bvshl imm16 shift)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MOVK", "true", "(= rd (movk rd imm16 shift))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADR", "true", "(= rd (bvadd pc imm21))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADRP", "true", "(= rd (bvadd (bvand pc (_ bv18446744073709547520 64)) (bvshl imm21 (_ bv12 64))))", Some(AluOp::Add), MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BFM", "true", "(= rd (bfm rd rn immr imms))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SBFM", "true", "(= rd (sbfm rn immr imms))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UBFM", "true", "(= rd (ubfm rn immr imms))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SXTB", "true", "(= rd ((_ sign_extend 56) ((_ extract 7 0) rn)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SXTH", "true", "(= rd ((_ sign_extend 48) ((_ extract 15 0) rn)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SXTW", "true", "(= rd ((_ sign_extend 32) ((_ extract 31 0) rn)))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 3. Load / Store / Pair / Exclusive / LSE Atomics (34 rows)
    // =========================================================================
    arm_row!("LDR", "(aligned addr 8)", "(= rt (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("STR", "(aligned addr 8)", "(= (mem64 addr) rt)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDRB", "true", "(= rt ((_ zero_extend 56) (mem8 addr)))", None, MemoryEffect::Load { addr: "addr", width: 8 }, SideEffect::None, &[]),
    arm_row!("STRB", "true", "(= (mem8 addr) ((_ extract 7 0) rt))", None, MemoryEffect::Store { addr: "addr", width: 8 }, SideEffect::None, &[]),
    arm_row!("LDRH", "(aligned addr 2)", "(= rt ((_ zero_extend 48) (mem16 addr)))", None, MemoryEffect::Load { addr: "addr", width: 16 }, SideEffect::None, &[]),
    arm_row!("STRH", "(aligned addr 2)", "(= (mem16 addr) ((_ extract 15 0) rt))", None, MemoryEffect::Store { addr: "addr", width: 16 }, SideEffect::None, &[]),
    arm_row!("LDRW", "(aligned addr 4)", "(= rt ((_ zero_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None, &[]),
    arm_row!("STRW", "(aligned addr 4)", "(= (mem32 addr) ((_ extract 31 0) rt))", None, MemoryEffect::Store { addr: "addr", width: 32 }, SideEffect::None, &[]),
    arm_row!("LDRSB", "true", "(= rt ((_ sign_extend 56) (mem8 addr)))", None, MemoryEffect::Load { addr: "addr", width: 8 }, SideEffect::None, &[]),
    arm_row!("LDRSH", "(aligned addr 2)", "(= rt ((_ sign_extend 48) (mem16 addr)))", None, MemoryEffect::Load { addr: "addr", width: 16 }, SideEffect::None, &[]),
    arm_row!("LDRSW", "(aligned addr 4)", "(= rt ((_ sign_extend 32) (mem32 addr)))", None, MemoryEffect::Load { addr: "addr", width: 32 }, SideEffect::None, &[]),
    arm_row!("LDP", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= rt2 (mem64 (bvadd addr (_ bv8 64)))))", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("STP", "(aligned addr 8)", "(and (= (mem64 addr) rt) (= (mem64 (bvadd addr (_ bv8 64))) rt2))", None, MemoryEffect::Store { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("LDUR", "true", "(= rt (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("STUR", "true", "(= (mem64 addr) rt)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDXR", "(aligned addr 8)", "(= rt (mem64 addr))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("STXR", "(aligned addr 8)", "(= (mem64 addr) rt)", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDAXR", "(aligned addr 8)", "(= rt (mem64 addr))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::Fence, &[]),
    arm_row!("STLXR", "(aligned addr 8)", "(= (mem64 addr) rt)", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::Fence, &[]),
    arm_row!("LDAR", "(aligned addr 8)", "(= rt (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::Fence, &[]),
    arm_row!("STLR", "(aligned addr 8)", "(= (mem64 addr) rt)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::Fence, &[]),
    arm_row!("LDADD", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= (mem64 addr) (bvadd (mem64 addr) rs)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDCLR", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= (mem64 addr) (bvand (mem64 addr) (bvnot rs))))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDEOR", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= (mem64 addr) (bvxor (mem64 addr) rs)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDSET", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= (mem64 addr) (bvor (mem64 addr) rs)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("SWP", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= (mem64 addr) rs))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("CAS", "(aligned addr 8)", "(ite (= rs (mem64 addr)) (= (mem64 addr) rt) (= rs (mem64 addr)))", None, MemoryEffect::Atomic { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("CASP", "(aligned addr 16)", "(= (mem128 addr) (ite (= rs_pair (mem128 addr)) rt_pair (mem128 addr)))", None, MemoryEffect::Atomic { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("PRFM", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("LDNP", "(aligned addr 8)", "(and (= rt (mem64 addr)) (= rt2 (mem64 (bvadd addr (_ bv8 64)))))", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("STNP", "(aligned addr 8)", "(and (= (mem64 addr) rt) (= (mem64 (bvadd addr (_ bv8 64))) rt2))", None, MemoryEffect::Store { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("LDTR", "true", "(= rt (mem64 addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("STTR", "true", "(= (mem64 addr) rt)", None, MemoryEffect::Store { addr: "addr", width: 64 }, SideEffect::None, &[]),
    arm_row!("LDG", "(aligned addr 16)", "(= rt (mte_tag_load addr))", None, MemoryEffect::Load { addr: "addr", width: 64 }, SideEffect::None, &[]),

    // =========================================================================
    // 4. Branches & Control Flow (14 rows)
    // =========================================================================
    arm_row!("B", "true", "(= pc target)", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BL", "true", "(and (= x30 (bvadd pc (_ bv4 64))) (= pc_next target))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BR", "true", "(= pc_next rn)", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BLR", "true", "(and (= x30 (bvadd pc (_ bv4 64))) (= pc_next rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("RET", "true", "(= pc_next x30)", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CBZ", "true", "(= pc_next (ite (= rt (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CBNZ", "true", "(= pc_next (ite (distinct rt (_ bv0 64)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("TBZ", "true", "(= pc_next (ite (= (bit_test rt imm6) false) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("TBNZ", "true", "(= pc_next (ite (= (bit_test rt imm6) true) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("B.EQ", "true", "(= pc_next (ite z target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("B.NE", "true", "(= pc_next (ite (not z) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("B.LT", "true", "(= pc_next (ite (distinct n v) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("B.GE", "true", "(= pc_next (ite (= n v) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("B.GT", "true", "(= pc_next (ite (and (not z) (= n v)) target (bvadd pc (_ bv4 64))))", None, MemoryEffect::None, SideEffect::None, &[]),

    // =========================================================================
    // 5. System, Barriers, Exceptions, Cache/TLB Maintenance (18 rows)
    // =========================================================================
    arm_row!("DMB", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    arm_row!("DSB", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    arm_row!("ISB", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("NOP", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("YIELD", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("WFE", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("WFI", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("SEV", "true", "true", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SVC", "true", "(= el_next (_ bv1 2))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("HVC", "true", "(= el_next (_ bv2 2))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("SMC", "true", "(= el_next (_ bv3 2))", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("ERET", "true", "(and (= pc_next ELR_EL1) (= pstate SPSR_EL1))", None, MemoryEffect::None, SideEffect::Serializing, NZCV),
    arm_row!("MRS", "true", "(= rt sys_reg)", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MSR", "true", "(= sys_reg rt)", None, MemoryEffect::None, SideEffect::CsrWrite("SYSREG"), &[]),
    arm_row!("SYS", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("TLBI", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),
    arm_row!("DC", "true", "true", None, MemoryEffect::None, SideEffect::Fence, &[]),
    arm_row!("IC", "true", "true", None, MemoryEffect::None, SideEffect::Serializing, &[]),

    // =========================================================================
    // 6. Floating-Point & NEON / SVE2 SIMD (60 rows)
    // =========================================================================
    arm_row!("FADD", "true", "(= vd (fp.add RNE vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FSUB", "true", "(= vd (fp.sub RNE vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMUL", "true", "(= vd (fp.mul RNE vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FDIV", "true", "(= vd (fp.div RNE vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FSQRT", "true", "(= vd (fp.sqrt RNE vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMADD", "true", "(= vd (fp.fma RNE vn vm va))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMSUB", "true", "(= vd (fp.fma RNE (fp.neg vn) vm va))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMIN", "true", "(= vd (fp.min vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMAX", "true", "(= vd (fp.max vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FABS", "true", "(= vd (fp.abs vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FNEG", "true", "(= vd (fp.neg vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FCMP", "true", "(= nzcv (fp_cmp_nzcv vn vm))", None, MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("FCMPE", "true", "(= nzcv (fp_cmp_nzcv vn vm))", None, MemoryEffect::None, SideEffect::Flags, NZCV),
    arm_row!("FCSEL", "true", "(= vd (ite cond vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FMOV", "true", "(= vd vn)", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FCVT", "true", "(= vd (fp_convert vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FCVTZS", "true", "(= rd ((_ fp.to_sbv 64) RTZ vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("FCVTZU", "true", "(= rd ((_ fp.to_ubv 64) RTZ vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SCVTF", "true", "(= vd ((_ to_fp 11 53) RNE rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UCVTF", "true", "(= vd ((_ to_fp_unsigned 11 53) RNE rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADD_V", "true", "(= vd (bvadd.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SUB_V", "true", "(= vd (bvsub.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MUL_V", "true", "(= vd (bvmul.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MLA_V", "true", "(= vd (bvadd.lanes vd (bvmul.lanes vn vm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("MLS_V", "true", "(= vd (bvsub.lanes vd (bvmul.lanes vn vm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("AND_V", "true", "(= vd (bvand vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ORR_V", "true", "(= vd (bvor vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("EOR_V", "true", "(= vd (bvxor vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BIC_V", "true", "(= vd (bvand vn (bvnot vm)))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BSL", "true", "(= vd (bvor (bvand vn vd) (bvand vm (bvnot vd))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BIT", "true", "(= vd (bvor (bvand vn vm) (bvand vd (bvnot vm))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("BIF", "true", "(= vd (bvor (bvand vd vm) (bvand vn (bvnot vm))))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("NOT_V", "true", "(= vd (bvnot vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("NEG_V", "true", "(= vd (bvneg.lanes vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ABS_V", "true", "(= vd (bvabs.lanes vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SHL_V", "true", "(= vd (bvshl.lanes vn imm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SSHR_V", "true", "(= vd (bvashr.lanes vn imm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("USHR_V", "true", "(= vd (bvlshr.lanes vn imm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CMEQ", "true", "(= vd (cmeq.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CMGT", "true", "(= vd (cmgt.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CMGE", "true", "(= vd (cmge.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CMHI", "true", "(= vd (cmhi.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("CMHS", "true", "(= vd (cmhs.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SMIN_V", "true", "(= vd (bvsmin.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SMAX_V", "true", "(= vd (bvsmax.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UMIN_V", "true", "(= vd (bvumin.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UMAX_V", "true", "(= vd (bvumax.lanes vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ADDV", "true", "(= vd (reduce_add.lanes vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SADDLV", "true", "(= vd (reduce_saddl.lanes vn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("DUP", "true", "(= vd (broadcast.lanes rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("INS", "true", "(= vd (insert_lane vd idx rn))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UMOV", "true", "(= rd (extract_lane_u vn idx))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("SMOV", "true", "(= rd (extract_lane_s vn idx))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("EXT", "true", "(= vd (neon_ext vn vm imm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("TBL", "true", "(= vd (neon_tbl vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("TRN1", "true", "(= vd (neon_trn1 vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("ZIP1", "true", "(= vd (neon_zip1 vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("UZP1", "true", "(= vd (neon_uzp1 vn vm))", None, MemoryEffect::None, SideEffect::None, &[]),
    arm_row!("LD1", "true", "(= vt (mem128 addr))", None, MemoryEffect::Load { addr: "addr", width: 128 }, SideEffect::None, &[]),
    arm_row!("ST1", "true", "(= (mem128 addr) vt)", None, MemoryEffect::Store { addr: "addr", width: 128 }, SideEffect::None, &[]),
];

/// Look up an ARMv9 semantics row by mnemonic.
pub fn row(m: &str) -> Option<&'static SemanticsRow> {
    if let Some(r) = ARM_ROWS.iter().find(|r| r.mnemonic == m) {
        return Some(r);
    }
    let up = m.to_ascii_uppercase();
    ARM_ROWS.iter().find(|r| r.mnemonic == up)
}

fn arm_reg(r: u32) -> String {
    if r == 31 {
        "sp".to_string()
    } else {
        format!("x{}", r & 31)
    }
}

/// Formal `IsaSemantics` provider for ARMv9-A (AArch64).
#[derive(Debug, Default, Clone, Copy)]
pub struct ArmV9Semantics;

impl IsaSemantics for ArmV9Semantics {
    fn target(&self) -> IsaTarget {
        IsaTarget::ArmV9A
    }

    fn spec_version(&self) -> u32 {
        1
    }

    fn spec_sha256(&self) -> [u8; 32] {
        table_spec_sha256("armv9a-v1", ARM_ROWS)
    }

    fn decode(&self, pc: u64, bytes: &[u8]) -> Result<(IsaInstruction, usize), IsaDecodeError> {
        if bytes.len() < 4 {
            return Err(IsaDecodeError::Truncated { pc });
        }
        let w = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let rd = w & 0x1f;
        let rn = (w >> 5) & 0x1f;
        let rm = (w >> 16) & 0x1f;

        let (mnemonic, operands) = if w == 0xd503_201f {
            ("NOP", vec![])
        } else if w == 0xd65f_03c0 {
            ("RET", vec![])
        } else if (w & 0xffff_f0ff) == 0xd503_30bf {
            ("DMB", vec![])
        } else if (w & 0xffff_f0ff) == 0xd503_309f {
            ("DSB", vec![])
        } else if (w & 0xffff_f0ff) == 0xd503_30df {
            ("ISB", vec![])
        } else if (w & 0xfc00_0000) == 0x1400_0000 {
            let imm26 = (((w & 0x03ff_ffff) << 6) as i32 >> 4) as i64;
            ("B", vec![IsaOperand::TargetOffset(imm26)])
        } else if (w & 0xfc00_0000) == 0x9400_0000 {
            let imm26 = (((w & 0x03ff_ffff) << 6) as i32 >> 4) as i64;
            ("BL", vec![IsaOperand::TargetOffset(imm26)])
        } else if (w & 0x7f20_0000) == 0x0b00_0000 {
            let op_s = (w >> 29) & 0x3;
            let mn = match op_s {
                0 => "ADD",
                1 => "ADDS",
                2 => "SUB",
                _ => "SUBS",
            };
            (
                mn,
                vec![
                    IsaOperand::Register(arm_reg(rd)),
                    IsaOperand::Register(arm_reg(rn)),
                    IsaOperand::Register(arm_reg(rm)),
                ],
            )
        } else if (w & 0x7f20_0000) == 0x0a00_0000 {
            let opc = (w >> 29) & 0x3;
            let mn = match opc {
                0 => "AND",
                1 => "ORR",
                2 => "EOR",
                _ => "ANDS",
            };
            (
                mn,
                vec![
                    IsaOperand::Register(arm_reg(rd)),
                    IsaOperand::Register(arm_reg(rn)),
                    IsaOperand::Register(arm_reg(rm)),
                ],
            )
        } else if (w & 0xffe0_fc00) == 0x9b00_7c00 {
            (
                "MUL",
                vec![
                    IsaOperand::Register(arm_reg(rd)),
                    IsaOperand::Register(arm_reg(rn)),
                    IsaOperand::Register(arm_reg(rm)),
                ],
            )
        } else if (w & 0xffc0_0000) == 0xf940_0000 {
            let imm12 = (((w >> 10) & 0xfff) as i64) * 8;
            (
                "LDR",
                vec![
                    IsaOperand::Register(arm_reg(rd)),
                    IsaOperand::Memory {
                        base: arm_reg(rn),
                        index: None,
                        displacement: imm12,
                        width_bytes: 8,
                    },
                ],
            )
        } else if (w & 0xffc0_0000) == 0xf900_0000 {
            let imm12 = (((w >> 10) & 0xfff) as i64) * 8;
            (
                "STR",
                vec![
                    IsaOperand::Register(arm_reg(rd)),
                    IsaOperand::Memory {
                        base: arm_reg(rn),
                        index: None,
                        displacement: imm12,
                        width_bytes: 8,
                    },
                ],
            )
        } else {
            return Err(IsaDecodeError::InvalidEncoding {
                pc,
                lead_bytes: bytes[..4].to_vec(),
            });
        };

        Ok((
            IsaInstruction {
                target: IsaTarget::ArmV9A,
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
