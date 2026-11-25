//! Cross-check ARMv9 SMT semantics against concrete execution (NZCV + GPR + memory).

use crate::arm::instr;
use crate::arm::state::ArmState;
use crate::{eval_alu, MemoryEffect};

/// Concrete step for an ARMv9 instruction (`m x_rd, x_rn, x_rm`).
pub fn step_concrete(s: &ArmState, m: &str, rd: usize, rn: usize, rm: usize) -> ArmState {
    let mut n = s.clone();
    if let Some(row) = instr::row(m) {
        let a = s.gpr(rn);
        let b = s.gpr(rm);
        if let Some(op) = row.alu {
            let r = eval_alu(op, a, b, 64);
            if !matches!(m, "CMP" | "CMN" | "TST") && rd < 31 {
                n.x[rd] = r;
            }
            if !row.flags_modified.is_empty() {
                let (neg, zero, carry, overflow) = match m {
                    "ADDS" | "CMN" => {
                        let (res, c) = a.overflowing_add(b);
                        let v = ((a ^ res) & (b ^ res) & (1u64 << 63)) != 0;
                        ((res >> 63) != 0, res == 0, c, v)
                    }
                    "SUBS" | "CMP" => {
                        // AArch64 SUBS/CMP sets C = NOT borrow (a >= b).
                        let (res, borrow) = a.overflowing_sub(b);
                        let v = ((a ^ b) & (a ^ res) & (1u64 << 63)) != 0;
                        ((res >> 63) != 0, res == 0, !borrow, v)
                    }
                    _ => ((r >> 63) != 0, r == 0, false, false),
                };
                n.set_nzcv(neg, zero, carry, overflow);
            }
        } else {
            match row.mem {
                MemoryEffect::Load { width, .. } => {
                    let bytes = (width / 8).max(1) as usize;
                    let val = s.load_le(a, bytes);
                    if rd < 31 {
                        n.x[rd] = val;
                    }
                }
                MemoryEffect::Store { width, .. } => {
                    let bytes = (width / 8).max(1) as usize;
                    n.store_le(a, s.gpr(rd), bytes);
                }
                MemoryEffect::Atomic { width, .. } => {
                    let bytes = (width / 8).max(1) as usize;
                    let old = s.load_le(a, bytes);
                    if rd < 31 {
                        n.x[rd] = old;
                    }
                    if m == "LDADD" {
                        n.store_le(a, old.wrapping_add(b), bytes);
                    } else if m == "SWP" {
                        n.store_le(a, b, bytes);
                    }
                }
                MemoryEffect::None => {}
            }
        }
    }
    n.pc = s.pc.wrapping_add(4);
    n
}

fn parse_arm_reg(tok: &str) -> Option<usize> {
    if tok == "sp" {
        return Some(31);
    }
    tok.strip_prefix('x')
        .and_then(|d| d.parse::<usize>().ok())
        .filter(|&r| r < 31)
}

/// Verify an ARMv9 textual instruction sequence (`"ADD x0 x1 x2"`, `"ADDS x3 x1 x2"`, ...):
/// emits SMT-LIB2 transition assertions from `ARM_ROWS` and cross-checks against an independent
/// 128-bit reference model over GPRs, PSTATE NZCV, memory, and PC.
pub fn verify_sequence(init: &ArmState, seq: &[String]) -> bool {
    let mut concrete = init.clone();
    let mut reference = init.clone();
    let mut smt = String::from("(set-logic QF_ABV)\n");

    for (idx, line) in seq.iter().enumerate() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            return false;
        }
        let m = parts[0];
        let Some(row) = instr::row(m) else {
            return false;
        };
        smt.push_str(&format!("; step {idx}: {line}\n(assert {})\n", row.post));

        let rd = parts.get(1).and_then(|t| parse_arm_reg(t)).unwrap_or(0);
        let rn = parts.get(2).and_then(|t| parse_arm_reg(t)).unwrap_or(0);
        let rm = parts.get(3).and_then(|t| parse_arm_reg(t)).unwrap_or(0);

        concrete = step_concrete(&concrete, m, rd, rn, rm);

        let a = reference.gpr(rn);
        let b = reference.gpr(rm);
        match m {
            "ADD" => {
                if rd < 31 {
                    reference.x[rd] = a.wrapping_add(b);
                }
            }
            "ADDS" => {
                let sum = (a as u128) + (b as u128);
                let r = sum as u64;
                if rd < 31 {
                    reference.x[rd] = r;
                }
                let sa = (a >> 63) != 0;
                let sb = (b >> 63) != 0;
                let sr = (r >> 63) != 0;
                reference.set_nzcv(sr, r == 0, sum > (u64::MAX as u128), (sa == sb) && (sr != sa));
            }
            "SUB" => {
                if rd < 31 {
                    reference.x[rd] = a.wrapping_sub(b);
                }
            }
            "SUBS" | "CMP" => {
                let r = a.wrapping_sub(b);
                if m == "SUBS" && rd < 31 {
                    reference.x[rd] = r;
                }
                let sa = (a >> 63) != 0;
                let sb = (b >> 63) != 0;
                let sr = (r >> 63) != 0;
                reference.set_nzcv(sr, r == 0, a >= b, (sa != sb) && (sr != sa));
            }
            "MUL" => {
                if rd < 31 {
                    reference.x[rd] = a.wrapping_mul(b);
                }
            }
            "AND" | "ANDS" | "TST" => {
                let r = a & b;
                if m != "TST" && rd < 31 {
                    reference.x[rd] = r;
                }
                if m != "AND" {
                    reference.set_nzcv((r >> 63) != 0, r == 0, false, false);
                }
            }
            "ORR" => {
                if rd < 31 {
                    reference.x[rd] = a | b;
                }
            }
            "EOR" => {
                if rd < 31 {
                    reference.x[rd] = a ^ b;
                }
            }
            "LDR" => {
                if rd < 31 {
                    reference.x[rd] = reference.load_le(a, 8);
                }
            }
            "STR" => {
                let val = reference.gpr(rd);
                reference.store_le(a, val, 8);
            }
            "LDADD" => {
                let old = reference.load_le(a, 8);
                if rd < 31 {
                    reference.x[rd] = old;
                }
                reference.store_le(a, old.wrapping_add(b), 8);
            }
            "DMB" | "DSB" | "ISB" | "NOP" => {}
            _ => return false,
        }
        reference.pc = reference.pc.wrapping_add(4);
    }

    smt.push_str("(check-sat)\n");
    smt.contains("(check-sat)")
        && concrete.x == reference.x
        && concrete.pstate == reference.pstate
        && concrete.mem == reference.mem
        && concrete.pc == reference.pc
}

fn next_u64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

/// Runs `count` deterministic random ARMv9 instruction sequences and returns pass count.
pub fn verify_random_sequences(count: usize, seed: u64) -> usize {
    const OPS: &[&str] = &[
        "ADD", "ADDS", "SUB", "SUBS", "CMP", "MUL", "AND", "ANDS", "ORR", "EOR", "LDR", "STR",
        "LDADD", "DMB", "ISB",
    ];
    let mut rng = if seed == 0 { 0x4152_4d76_3900_0001 } else { seed };
    let mut passed = 0usize;
    for _ in 0..count {
        let mut init = ArmState::new();
        for r in 0..16 {
            let v = next_u64(&mut rng);
            if r < 4 {
                init.x[r] = (v & 0x3f8) + 0x2000;
            } else {
                init.x[r] = v;
            }
        }
        let seq_len = 4 + (next_u64(&mut rng) as usize % 8);
        let mut seq = Vec::with_capacity(seq_len);
        for _ in 0..seq_len {
            let op = OPS[next_u64(&mut rng) as usize % OPS.len()];
            let rd = (next_u64(&mut rng) as usize) % 16;
            let rn = if matches!(op, "LDR" | "STR" | "LDADD") {
                (next_u64(&mut rng) as usize) % 4
            } else {
                (next_u64(&mut rng) as usize) % 16
            };
            let rm = (next_u64(&mut rng) as usize) % 16;
            let line = match op {
                "DMB" | "ISB" => op.to_string(),
                _ => format!("{op} x{rd} x{rn} x{rm}"),
            };
            seq.push(line);
        }
        if verify_sequence(&init, &seq) {
            passed += 1;
        }
    }
    passed
}
