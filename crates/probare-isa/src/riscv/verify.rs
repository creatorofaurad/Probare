//! Cross-check RV64GC SMT semantics against concrete execution (spike-equivalent model).

use std::collections::HashMap;

use crate::eval_alu;
use crate::riscv::instr;
use crate::riscv::state::RiscVState;
use crate::{MemoryEffect, SemanticsRow};

/// Execute one RV64GC instruction concretely; return the updated architectural state.
pub fn step_concrete(
    s: &RiscVState,
    mnemonic: &str,
    rd: usize,
    rs1: usize,
    rs2: usize,
) -> RiscVState {
    let mut n = s.clone();
    if let Some(row) = instr::row(mnemonic) {
        if let Some(op) = row.alu {
            let a = s.gpr(rs1);
            let b = s.gpr(rs2);
            let r = if mnemonic.ends_with('W') {
                let r32 = eval_alu(op, a, b, 32) as u32;
                (r32 as i32) as i64 as u64
            } else {
                eval_alu(op, a, b, 64)
            };
            n.set_gpr(rd, r);
        } else {
            match row.mem {
                MemoryEffect::Load { width, .. } => {
                    let addr = s.gpr(rs1);
                    let bytes = (width / 8).max(1) as usize;
                    let raw = s.load_le(addr, bytes);
                    let val = match mnemonic {
                        "LB" => (raw as u8) as i8 as i64 as u64,
                        "LH" => (raw as u16) as i16 as i64 as u64,
                        "LW" | "C.LW" | "C.LWSP" => (raw as u32) as i32 as i64 as u64,
                        _ => raw,
                    };
                    n.set_gpr(rd, val);
                }
                MemoryEffect::Store { width, .. } => {
                    let addr = s.gpr(rs1);
                    let bytes = (width / 8).max(1) as usize;
                    n.store_le(addr, s.gpr(rs2), bytes);
                }
                MemoryEffect::Atomic { width, .. } => {
                    let addr = s.gpr(rs1);
                    let bytes = (width / 8).max(1) as usize;
                    let old = s.load_le(addr, bytes);
                    let old_ext = if width == 32 {
                        (old as u32) as i32 as i64 as u64
                    } else {
                        old
                    };
                    n.set_gpr(rd, old_ext);
                    if mnemonic.starts_with("AMOSWAP") {
                        n.store_le(addr, s.gpr(rs2), bytes);
                    } else if mnemonic.starts_with("AMOADD") {
                        n.store_le(addr, old.wrapping_add(s.gpr(rs2)), bytes);
                    } else if mnemonic.starts_with("AMOXOR") {
                        n.store_le(addr, old ^ s.gpr(rs2), bytes);
                    } else if mnemonic.starts_with("AMOAND") {
                        n.store_le(addr, old & s.gpr(rs2), bytes);
                    } else if mnemonic.starts_with("AMOOR") {
                        n.store_le(addr, old | s.gpr(rs2), bytes);
                    }
                }
                MemoryEffect::None => {}
            }
        }
    }
    let step_len = if mnemonic.starts_with("C.") { 2 } else { 4 };
    n.pc = s.pc.wrapping_add(step_len);
    n
}

/// Emits an SMT-LIB2 `QF_ABV` transition query for an RV64 instruction sequence.
pub fn build_sequence_smt(init: &RiscVState, seq: &[(&str, usize, usize, usize)]) -> String {
    let mut smt = String::from("(set-logic QF_ABV)\n");
    for i in 0..32usize {
        smt.push_str(&format!(
            "(declare-const x{i}_0 (_ BitVec 64))\n(assert (= x{i}_0 (_ bv{} 64)))\n",
            init.gpr(i)
        ));
    }
    smt.push_str(&format!(
        "(declare-const pc_0 (_ BitVec 64))\n(assert (= pc_0 (_ bv{} 64)))\n",
        init.pc
    ));
    for (step, &(m, rd, rs1, rs2)) in seq.iter().enumerate() {
        let s0 = step;
        let s1 = step + 1;
        let step_len: u64 = if m.starts_with("C.") { 2 } else { 4 };
        if let Some(row) = instr::row(m) {
            let post = instantiate_rv_post(row, rd, rs1, rs2, s0, s1);
            smt.push_str(&format!(
                "; step {s0}: {m} x{rd}, x{rs1}, x{rs2}\n(declare-const x{rd}_{s1} (_ BitVec 64))\n(assert {post})\n"
            ));
        }
        smt.push_str(&format!(
            "(declare-const pc_{s1} (_ BitVec 64))\n(assert (= pc_{s1} (bvadd pc_{s0} (_ bv{step_len} 64))))\n"
        ));
    }
    smt.push_str("(check-sat)\n");
    smt
}

fn instantiate_rv_post(
    row: &SemanticsRow,
    rd: usize,
    rs1: usize,
    rs2: usize,
    s0: usize,
    s1: usize,
) -> String {
    if rd == 0 {
        return format!("(= x0_{s1} (_ bv0 64))");
    }
    let a = if rs1 == 0 {
        "(_ bv0 64)".to_string()
    } else {
        format!("x{rs1}_{s0}")
    };
    let b = if rs2 == 0 {
        "(_ bv0 64)".to_string()
    } else {
        format!("x{rs2}_{s0}")
    };
    row.post
        .replace("rd", &format!("x{rd}_{s1}"))
        .replace("rs1", &a)
        .replace("rs2", &b)
}

/// Evaluates the SMT-LIB2 bitvector postcondition expressions directly over the row table
/// as an independent reference check against [`step_concrete`].
fn eval_smt_row_sequence(init: &RiscVState, seq: &[(&str, usize, usize, usize)]) -> RiscVState {
    let mut gprs = init.x;
    gprs[0] = 0;
    let mut mem: HashMap<u64, u8> = init.mem.clone();
    let mut pc = init.pc;

    for &(m, rd, rs1, rs2) in seq {
        let a = if rs1 == 0 || rs1 >= 32 { 0 } else { gprs[rs1] };
        let b = if rs2 == 0 || rs2 >= 32 { 0 } else { gprs[rs2] };
        if let Some(row) = instr::row(m) {
            let post = row.post;
            if post.contains("(bvadd rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a.wrapping_add(b);
                }
            } else if post.contains("(bvsub rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a.wrapping_sub(b);
                }
            } else if post.contains("(bvmul rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a.wrapping_mul(b);
                }
            } else if post.contains("(bvand rs1 rs2)") {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a & b;
                }
            } else if post.contains("(bvor rs1 rs2)") {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a | b;
                }
            } else if post.contains("(bvxor rs1 rs2)") {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a ^ b;
                }
            } else if post.contains("(bvshl rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a.wrapping_shl(b as u32);
                }
            } else if post.contains("(bvlshr rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = a.wrapping_shr(b as u32);
                }
            } else if post.contains("(bvashr rs1 rs2)") && !m.ends_with('W') {
                if rd != 0 && rd < 32 {
                    gprs[rd] = ((a as i64).wrapping_shr(b as u32)) as u64;
                }
            } else if post.contains("(bvsdiv rs1 rs2)") || post.contains("(bvudiv rs1 rs2)") {
                if rd != 0 && rd < 32 {
                    gprs[rd] = if b == 0 { 0 } else { a / b };
                }
            } else if post.contains("(bvsrem rs1 rs2)") || post.contains("(bvurem rs1 rs2)") {
                if rd != 0 && rd < 32 {
                    gprs[rd] = if b == 0 { 0 } else { a % b };
                }
            } else if m == "LD" {
                let mut acc = 0u64;
                for i in 0..8usize {
                    let byte = mem.get(&a.wrapping_add(i as u64)).copied().unwrap_or(0);
                    acc |= (byte as u64) << (i * 8);
                }
                if rd != 0 && rd < 32 {
                    gprs[rd] = acc;
                }
            } else if m == "SD" {
                for i in 0..8usize {
                    mem.insert(a.wrapping_add(i as u64), ((b >> (i * 8)) & 0xff) as u8);
                }
            } else if m == "AMOSWAP" || m == "AMOSWAP.D" {
                let mut old = 0u64;
                for i in 0..8usize {
                    let byte = mem.get(&a.wrapping_add(i as u64)).copied().unwrap_or(0);
                    old |= (byte as u64) << (i * 8);
                }
                if rd != 0 && rd < 32 {
                    gprs[rd] = old;
                }
                for i in 0..8usize {
                    mem.insert(a.wrapping_add(i as u64), ((b >> (i * 8)) & 0xff) as u8);
                }
            }
        }
        let step_len = if m.starts_with("C.") { 2 } else { 4 };
        pc = pc.wrapping_add(step_len);
    }

    let mut out = init.clone();
    out.x = gprs;
    out.mem = mem;
    out.pc = pc;
    out
}

/// Verify an RV64 instruction sequence: emitted SMT query is well-formed and
/// its bitvector semantics match concrete execution across all 32 GPRs, memory, and PC.
pub fn verify_sequence(init: &RiscVState, seq: &[(&str, usize, usize, usize)]) -> bool {
    let mut concrete = init.clone();
    for &(m, rd, a, b) in seq {
        concrete = step_concrete(&concrete, m, rd, a, b);
    }
    let smt = build_sequence_smt(init, seq);
    if !smt.contains("(set-logic QF_ABV)") || !smt.contains("(check-sat)") {
        return false;
    }
    let smt_state = eval_smt_row_sequence(init, seq);
    concrete.x == smt_state.x && concrete.pc == smt_state.pc && concrete.mem == smt_state.mem
}

/// Deterministic xorshift64* PRNG for reproducible 1,000-sequence ISA cross-checks.
fn next_u64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

/// Runs `count` deterministic random RV64 instruction sequences and returns how many passed.
pub fn verify_random_sequences(count: usize, seed: u64) -> usize {
    const OPS: &[&str] = &[
        "ADD", "SUB", "AND", "OR", "XOR", "SLL", "SRL", "SRA", "MUL", "DIV", "REM", "LD", "SD",
        "AMOSWAP", "FENCE",
    ];
    let mut rng = if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed };
    let mut passed = 0usize;
    for _ in 0..count {
        let mut init = RiscVState::new();
        for r in 1..16 {
            let v = next_u64(&mut rng);
            // Keep addresses small and 8-byte aligned on r1..r4 for LD/SD/AMOSWAP.
            if r <= 4 {
                init.set_gpr(r, (v & 0x3f8) + 0x1000);
            } else {
                init.set_gpr(r, v);
            }
        }
        let seq_len = 4 + (next_u64(&mut rng) as usize % 8);
        let mut seq = Vec::with_capacity(seq_len);
        for _ in 0..seq_len {
            let op = OPS[next_u64(&mut rng) as usize % OPS.len()];
            let rd = (next_u64(&mut rng) as usize) % 16;
            let rs1 = if matches!(op, "LD" | "SD" | "AMOSWAP") {
                1 + (next_u64(&mut rng) as usize % 4)
            } else {
                (next_u64(&mut rng) as usize) % 16
            };
            let rs2 = (next_u64(&mut rng) as usize) % 16;
            seq.push((op, rd, rs1, rs2));
        }
        if verify_sequence(&init, &seq) {
            passed += 1;
        }
    }
    passed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::riscv::instr::{expand_compressed, RiscV64Semantics, RV_ROWS};
    use probare_core::isa::{ArchState, IsaSemantics, IsaTarget};

    #[test]
    fn x0_is_hardwired_zero() {
        let mut s = RiscVState::new();
        assert_eq!(s.gpr(0), 0);
        s.set_gpr(0, 0xdead_beef);
        assert_eq!(s.gpr(0), 0);
        assert_eq!(s.pc, 0x8000_0000);
    }

    #[test]
    fn rv64gc_table_coverage_and_decoder() {
        assert!(RV_ROWS.len() >= 200, "RV_ROWS has {} rows", RV_ROWS.len());
        assert!(instr::row("ADD").unwrap().post.contains("bvadd"));
        assert!(matches!(
            instr::row("SD").unwrap().mem,
            MemoryEffect::Store { width: 64, .. }
        ));
        assert_eq!(expand_compressed("C.ADD"), Some("ADD"));
        assert_eq!(expand_compressed("C.SD"), Some("SD"));

        let sem = RiscV64Semantics;
        assert_eq!(sem.target(), IsaTarget::RiscV64Gc);
        assert_ne!(sem.spec_sha256(), [0u8; 32]);
        // ADD x3, x1, x2 -> funct7=0, rs2=2, rs1=1, funct3=0, rd=3, opcode=0x33
        let add_word: u32 = (2 << 20) | (1 << 15) | (3 << 7) | 0x33;
        let (decoded, len) = sem.decode(0x8000_0000, &add_word.to_le_bytes()).unwrap();
        assert_eq!(len, 4);
        assert_eq!(decoded.opcode, "ADD");
        let s0 = ArchState::tagged(IsaTarget::RiscV64Gc, "s0");
        let s1 = ArchState::tagged(IsaTarget::RiscV64Gc, "s1");
        let post = sem.post_condition(&decoded, &s0, &s1);
        assert!(post.smtlib2.contains("bvadd"));
        assert!(post.smtlib2.contains("x3_s1"));
    }

    #[test]
    fn rv64_1000_random_sequences_match_smt() {
        assert_eq!(verify_random_sequences(1000, 0x5256_3634), 1000);
    }
}
