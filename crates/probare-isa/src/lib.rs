//! Formal ISA semantics, table-driven. One generic evaluator interprets
//! `SemanticsRow` const tables; adding an instruction = adding a row.
#![forbid(unsafe_code)]

pub mod arm;
pub mod riscv;
pub mod x86;
#[cfg(test)]
mod tests;

pub use probare_core::{ArchState, IsaSemantics};

use probare_core::isa::{
    IsaInstruction, IsaOperand, MemoryAccessKind, MemoryEffect as CoreMemoryEffect, MemoryOrdering,
    SideEffect as CoreSideEffect, SymbolicExpr,
};
use probare_core::Sha256;

/// Memory effect of an instruction row (const-compatible for static `.rodata` tables).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryEffect {
    /// No memory access.
    None,
    /// Load of `width` bits from effective address expression `addr`.
    Load { addr: &'static str, width: u32 },
    /// Store of `width` bits to effective address expression `addr`.
    Store { addr: &'static str, width: u32 },
    /// Atomic read-modify-write of `width` bits at `addr`.
    Atomic { addr: &'static str, width: u32 },
}

/// Side effect of an instruction row (flags, CSRs, serialization, barriers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideEffect {
    /// Modifies architectural condition flags.
    Flags,
    /// Writes a control/status or system register.
    CsrWrite(&'static str),
    /// Serializing / pipeline-flushing / privilege-transitioning instruction.
    Serializing,
    /// Explicit memory ordering fence / barrier.
    Fence,
    /// No non-register/non-memory side effect.
    None,
}

/// ALU operation for the generic concrete evaluator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AluOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Sar,
    Rol,
    Ror,
    Min,
    Max,
    Cmp,
    Mov,
}

/// One semantics row: the normative contract for a single machine instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticsRow {
    pub mnemonic: &'static str,
    pub pre: &'static str,
    pub post: &'static str,
    pub alu: Option<AluOp>,
    pub mem: MemoryEffect,
    pub side: SideEffect,
    pub flags_modified: &'static [&'static str],
}

/// Generic concrete evaluator for ALU rows (used by cross-check verifiers).
///
/// Total over all 64-bit inputs: division/remainder by zero returns `0` for the
/// concrete cross-check while the SMT postcondition carries the `DivZero` obligation.
pub fn eval_alu(op: AluOp, a: u64, b: u64, width: u32) -> u64 {
    let mask = if width >= 64 {
        u64::MAX
    } else if width == 0 {
        0
    } else {
        u64::MAX >> (64 - width)
    };
    let a_m = a & mask;
    let b_m = b & mask;
    let r = match op {
        AluOp::Add => a_m.wrapping_add(b_m),
        AluOp::Sub => a_m.wrapping_sub(b_m),
        AluOp::Mul => a_m.wrapping_mul(b_m),
        AluOp::Div => {
            if b_m == 0 {
                0
            } else {
                a_m / b_m
            }
        }
        AluOp::Rem => {
            if b_m == 0 {
                0
            } else {
                a_m % b_m
            }
        }
        AluOp::And => a_m & b_m,
        AluOp::Or => a_m | b_m,
        AluOp::Xor => a_m ^ b_m,
        AluOp::Shl => {
            if width >= 64 {
                a_m.wrapping_shl(b_m as u32)
            } else {
                a_m.wrapping_shl((b_m as u32) & (width.saturating_sub(1)))
            }
        }
        AluOp::Shr => {
            if width >= 64 {
                a_m.wrapping_shr(b_m as u32)
            } else {
                a_m.wrapping_shr((b_m as u32) & (width.saturating_sub(1)))
            }
        }
        AluOp::Sar => {
            if width >= 64 {
                ((a_m as i64).wrapping_shr(b_m as u32)) as u64
            } else if width == 0 {
                0
            } else {
                let shift = 64 - width;
                let signed = ((a_m << shift) as i64) >> shift;
                (signed.wrapping_shr((b_m as u32) & (width.saturating_sub(1)))) as u64
            }
        }
        AluOp::Rol => {
            if width >= 64 {
                a_m.rotate_left(b_m as u32)
            } else if width == 0 {
                0
            } else {
                let c = (b_m as u32) % width;
                if c == 0 {
                    a_m
                } else {
                    ((a_m << c) | (a_m >> (width - c))) & mask
                }
            }
        }
        AluOp::Ror => {
            if width >= 64 {
                a_m.rotate_right(b_m as u32)
            } else if width == 0 {
                0
            } else {
                let c = (b_m as u32) % width;
                if c == 0 {
                    a_m
                } else {
                    ((a_m >> c) | (a_m << (width - c))) & mask
                }
            }
        }
        AluOp::Min => a_m.min(b_m),
        AluOp::Max => a_m.max(b_m),
        AluOp::Cmp => a_m.wrapping_sub(b_m),
        AluOp::Mov => b_m,
    };
    r & mask
}

/// Computes a canonical SHA-256 digest over an ISA's semantics row table.
pub fn table_spec_sha256(arch_tag: &str, rows: &[SemanticsRow]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update_framed(arch_tag.as_bytes());
    h.update(&(rows.len() as u64).to_le_bytes());
    for r in rows {
        h.update_framed(r.mnemonic.as_bytes());
        h.update_framed(r.pre.as_bytes());
        h.update_framed(r.post.as_bytes());
        h.update(&[match r.alu {
            None => 0,
            Some(op) => (op as u8) + 1,
        }]);
        match r.mem {
            MemoryEffect::None => h.update(&[0]),
            MemoryEffect::Load { addr, width } => {
                h.update(&[1]);
                h.update_framed(addr.as_bytes());
                h.update(&width.to_le_bytes());
            }
            MemoryEffect::Store { addr, width } => {
                h.update(&[2]);
                h.update_framed(addr.as_bytes());
                h.update(&width.to_le_bytes());
            }
            MemoryEffect::Atomic { addr, width } => {
                h.update(&[3]);
                h.update_framed(addr.as_bytes());
                h.update(&width.to_le_bytes());
            }
        }
        match r.side {
            SideEffect::None => h.update(&[0]),
            SideEffect::Flags => h.update(&[1]),
            SideEffect::CsrWrite(csr) => {
                h.update(&[2]);
                h.update_framed(csr.as_bytes());
            }
            SideEffect::Serializing => h.update(&[3]),
            SideEffect::Fence => h.update(&[4]),
        }
        h.update(&(r.flags_modified.len() as u32).to_le_bytes());
        for fl in r.flags_modified {
            h.update_framed(fl.as_bytes());
        }
    }
    h.finalize()
}

/// Formats an [`IsaOperand`] as an SMT-LIB2 64-bit bitvector expression in `state`.
pub fn operand_smt(op: &IsaOperand, state: &ArchState) -> String {
    match op {
        IsaOperand::Register(r) => state.reg_var(r),
        IsaOperand::Immediate { value, width_bits } => {
            let w = (*width_bits).clamp(1, 64);
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            let v = (*value as u64) & mask;
            format!("(_ bv{v} {w})")
        }
        IsaOperand::Memory {
            base,
            index,
            displacement,
            ..
        } => {
            let mut expr = state.reg_var(base);
            if let Some((idx, scale)) = index {
                let idx_v = state.reg_var(idx);
                let scaled = if *scale <= 1 {
                    idx_v
                } else {
                    format!("(bvmul {idx_v} (_ bv{scale} 64))")
                };
                expr = format!("(bvadd {expr} {scaled})");
            }
            if *displacement != 0 {
                let d = *displacement as u64;
                expr = format!("(bvadd {expr} (_ bv{d} 64))");
            }
            expr
        }
        IsaOperand::TargetOffset(off) => {
            let d = *off as u64;
            format!("(bvadd {} (_ bv{d} 64))", state.pc_var)
        }
    }
}

/// Instantiates a row's SMT precondition template for `instr` in `state`.
pub fn row_pre_condition(
    row: &SemanticsRow,
    instr: &IsaInstruction,
    state: &ArchState,
) -> SymbolicExpr {
    if row.pre == "true" {
        return SymbolicExpr::bool_true();
    }
    let mut s = row.pre.to_string();
    if let Some(op0) = instr.operands.first() {
        let v = operand_smt(op0, state);
        s = s.replace("rd", &v).replace("dst", &v).replace("rt", &v);
    }
    if let Some(op1) = instr.operands.get(1) {
        let v = operand_smt(op1, state);
        s = s.replace("rs1", &v).replace("src1", &v).replace("rn", &v);
    }
    if let Some(op2) = instr.operands.get(2) {
        let v = operand_smt(op2, state);
        s = s.replace("rs2", &v).replace("src2", &v).replace("rm", &v);
    }
    if let Some(mem_op) = instr
        .operands
        .iter()
        .find(|o| matches!(o, IsaOperand::Memory { .. }))
    {
        let addr = operand_smt(mem_op, state);
        s = s.replace("addr", &addr);
    }
    SymbolicExpr::new(s)
}

/// Instantiates a row's SMT postcondition transition relation linking `state` to `next_state`.
pub fn row_post_condition(
    row: &SemanticsRow,
    instr: &IsaInstruction,
    state: &ArchState,
    next_state: &ArchState,
) -> SymbolicExpr {
    let pc_len = instr.encoding.len().max(1) as u64;
    let pc_clause = format!("(= {} (bvadd {} (_ bv{pc_len} 64)))", next_state.pc_var, state.pc_var);
    if row.post == "true" {
        return SymbolicExpr::new(pc_clause);
    }
    let mut body = row.post.to_string();
    if let Some(op0) = instr.operands.first() {
        let dst_v = operand_smt(op0, next_state);
        body = body
            .replace("rd", &dst_v)
            .replace("dst", &dst_v)
            .replace("rt", &dst_v)
            .replace("fd", &dst_v);
    }
    if let Some(op1) = instr.operands.get(1) {
        let v = operand_smt(op1, state);
        body = body
            .replace("rs1", &v)
            .replace("src1", &v)
            .replace("rn", &v)
            .replace("src", &v);
    }
    if let Some(op2) = instr.operands.get(2) {
        let v = operand_smt(op2, state);
        body = body
            .replace("rs2", &v)
            .replace("src2", &v)
            .replace("rm", &v)
            .replace("count", &v);
    }
    if let Some(mem_op) = instr
        .operands
        .iter()
        .find(|o| matches!(o, IsaOperand::Memory { .. }))
    {
        let addr = operand_smt(mem_op, state);
        body = body.replace("addr", &addr);
    }
    body = body
        .replace("flags", &next_state.flags_var)
        .replace("nzcv", &next_state.flags_var);
    SymbolicExpr::new(format!("(and {body} {pc_clause})"))
}

/// Converts a table [`MemoryEffect`] into the TCB [`probare_core::isa::MemoryEffect`].
pub fn row_core_memory_effect(
    row: &SemanticsRow,
    instr: &IsaInstruction,
    state: &ArchState,
) -> CoreMemoryEffect {
    let addr_expr = instr
        .operands
        .iter()
        .find(|o| matches!(o, IsaOperand::Memory { .. }))
        .map(|o| SymbolicExpr::new(operand_smt(o, state)));
    match row.mem {
        MemoryEffect::None => match row.side {
            SideEffect::Fence => CoreMemoryEffect {
                kind: MemoryAccessKind::Fence,
                address_expr: None,
                size_bytes: 0,
                alignment_bytes: 1,
                ordering: MemoryOrdering::SeqCst,
            },
            _ => CoreMemoryEffect::none(),
        },
        MemoryEffect::Load { addr, width } => {
            let bytes = (width / 8).max(1);
            CoreMemoryEffect {
                kind: MemoryAccessKind::Read,
                address_expr: Some(addr_expr.unwrap_or_else(|| SymbolicExpr::new(addr))),
                size_bytes: bytes,
                alignment_bytes: bytes,
                ordering: MemoryOrdering::Relaxed,
            }
        }
        MemoryEffect::Store { addr, width } => {
            let bytes = (width / 8).max(1);
            CoreMemoryEffect {
                kind: MemoryAccessKind::Write,
                address_expr: Some(addr_expr.unwrap_or_else(|| SymbolicExpr::new(addr))),
                size_bytes: bytes,
                alignment_bytes: bytes,
                ordering: MemoryOrdering::Relaxed,
            }
        }
        MemoryEffect::Atomic { addr, width } => {
            let bytes = (width / 8).max(1);
            CoreMemoryEffect {
                kind: MemoryAccessKind::AtomicRmw,
                address_expr: Some(addr_expr.unwrap_or_else(|| SymbolicExpr::new(addr))),
                size_bytes: bytes,
                alignment_bytes: bytes,
                ordering: MemoryOrdering::SeqCst,
            }
        }
    }
}

/// Converts a table [`SideEffect`] + `flags_modified` into TCB [`probare_core::isa::SideEffect`]s.
pub fn row_core_side_effects(row: &SemanticsRow) -> Vec<CoreSideEffect> {
    let mut out = Vec::new();
    for fl in row.flags_modified {
        out.push(CoreSideEffect::FlagWrite((*fl).to_string()));
    }
    match row.side {
        SideEffect::None | SideEffect::Flags => {}
        SideEffect::CsrWrite(csr) => out.push(CoreSideEffect::FlagWrite(format!("CSR:{csr}"))),
        SideEffect::Serializing => {
            out.push(CoreSideEffect::MemoryBarrier(row.mnemonic.to_string()));
        }
        SideEffect::Fence => {
            out.push(CoreSideEffect::MemoryBarrier(row.mnemonic.to_string()));
        }
    }
    out
}
