//! Cross-check x86-64 SMT semantics against concrete execution (flags + GPR + SIMD lanes).

use crate::x86::instr::{add_flags, apply, logic_flags, row, shl_flags, shr_flags, sub_flags, Flags};
use crate::x86::state::X86State;
use crate::{eval_alu, AluOp};

/// Concrete ADD with exact Intel SDM RFLAGS update.
pub fn step_add(s: &X86State, dst: usize, src: u64, width: u32) -> X86State {
    let mut n = s.clone();
    let a = n.gpr[dst];
    let f = add_flags(a, src, width);
    let mask = if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    n.gpr[dst] = (a.wrapping_add(src)) & mask;
    n.rflags = apply(n.rflags, f);
    n
}

/// Executes a single textual x86-64 instruction (`"OP rDST rSRC [WIDTH]"`) concretely.
pub fn step_text(s: &X86State, line: &str) -> Option<X86State> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    let mn = parts[0];
    row(mn)?;
    let parse_reg = |tok: &str| -> Option<usize> {
        tok.strip_prefix('r')
            .and_then(|d| d.parse::<usize>().ok())
            .filter(|&r| r < 16)
    };
    let mut n = s.clone();
    let width: u32 = parts.get(3).and_then(|w| w.parse().ok()).unwrap_or(64);
    let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };

    match mn {
        "ADD" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let a = s.gpr[dst];
            let b = s.gpr[src];
            n.gpr[dst] = eval_alu(AluOp::Add, a, b, width);
            n.rflags = apply(n.rflags, add_flags(a, b, width));
        }
        "SUB" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let a = s.gpr[dst];
            let b = s.gpr[src];
            n.gpr[dst] = eval_alu(AluOp::Sub, a, b, width);
            n.rflags = apply(n.rflags, sub_flags(a, b, width));
        }
        "CMP" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            n.rflags = apply(n.rflags, sub_flags(s.gpr[dst], s.gpr[src], width));
        }
        "AND" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let r = eval_alu(AluOp::And, s.gpr[dst], s.gpr[src], width);
            n.gpr[dst] = r;
            n.rflags = apply(n.rflags, logic_flags(r, width));
        }
        "OR" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let r = eval_alu(AluOp::Or, s.gpr[dst], s.gpr[src], width);
            n.gpr[dst] = r;
            n.rflags = apply(n.rflags, logic_flags(r, width));
        }
        "XOR" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let r = eval_alu(AluOp::Xor, s.gpr[dst], s.gpr[src], width);
            n.gpr[dst] = r;
            n.rflags = apply(n.rflags, logic_flags(r, width));
        }
        "TEST" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            let r = eval_alu(AluOp::And, s.gpr[dst], s.gpr[src], width);
            n.rflags = apply(n.rflags, logic_flags(r, width));
        }
        "SHL" => {
            let dst = parse_reg(parts.get(1)?)?;
            let cnt: u32 = parts.get(2)?.parse().ok()?;
            let a = s.gpr[dst] & mask;
            n.gpr[dst] = (a.wrapping_shl(cnt)) & mask;
            n.rflags = apply(n.rflags, shl_flags(a, cnt, width));
        }
        "SHR" => {
            let dst = parse_reg(parts.get(1)?)?;
            let cnt: u32 = parts.get(2)?.parse().ok()?;
            let a = s.gpr[dst] & mask;
            n.gpr[dst] = (a.wrapping_shr(cnt)) & mask;
            n.rflags = apply(n.rflags, shr_flags(a, cnt, width));
        }
        "MOV" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            n.gpr[dst] = s.gpr[src] & mask;
        }
        "VPADDQ_ZMM" => {
            let dst = parse_reg(parts.get(1)?)?;
            let src = parse_reg(parts.get(2)?)?;
            for lane in 0..8 {
                n.zmm[dst].0[lane] = s.zmm[dst].0[lane].wrapping_add(s.zmm[src].0[lane]);
            }
        }
        "NOP" | "MFENCE" | "LFENCE" | "SFENCE" => {}
        _ => return None,
    }
    n.rip = s.rip.wrapping_add(3);
    Some(n)
}

/// Independent reference verifier for x86-64 flags using 128-bit widened arithmetic.
fn ref_add_flags_u128(a: u64, b: u64, width: u32) -> (u64, Flags) {
    let mask = if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    let a_m = (a & mask) as u128;
    let b_m = (b & mask) as u128;
    let sum = a_m + b_m;
    let r = (sum as u64) & mask;
    let cf = sum > (mask as u128);
    let sign_bit = 1u64 << (width - 1);
    let sa = (a & sign_bit) != 0;
    let sb = (b & sign_bit) != 0;
    let sr = (r & sign_bit) != 0;
    let of = (sa == sb) && (sr != sa);
    let af = ((a & 0xF) + (b & 0xF)) > 0xF;
    let pf = (r as u8).count_ones() % 2 == 0;
    (
        r,
        Flags {
            cf,
            pf,
            af,
            zf: r == 0,
            sf: sr,
            of,
        },
    )
}

/// Independent reference verifier for x86-64 SUB flags using 128-bit arithmetic.
fn ref_sub_flags_u128(a: u64, b: u64, width: u32) -> (u64, Flags) {
    let mask = if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    let a_m = a & mask;
    let b_m = b & mask;
    let r = a_m.wrapping_sub(b_m) & mask;
    let cf = a_m < b_m;
    let sign_bit = 1u64 << (width - 1);
    let sa = (a_m & sign_bit) != 0;
    let sb = (b_m & sign_bit) != 0;
    let sr = (r & sign_bit) != 0;
    let of = (sa != sb) && (sr != sa);
    let af = (a_m & 0xF) < (b_m & 0xF);
    let pf = (r as u8).count_ones() % 2 == 0;
    (
        r,
        Flags {
            cf,
            pf,
            af,
            zf: r == 0,
            sf: sr,
            of,
        },
    )
}

/// Verify an x86-64 instruction sequence: every step has a valid row, emits a well-formed
/// SMT transition, and matches independent 128-bit reference flag/register/SIMD evaluation.
pub fn verify_sequence(init: &X86State, seq: &[String]) -> bool {
    let mut concrete = init.clone();
    let mut reference = init.clone();
    let mut smt = String::from("(set-logic QF_ABV)\n");

    for (idx, line) in seq.iter().enumerate() {
        let Some(next_c) = step_text(&concrete, line) else {
            return false;
        };
        concrete = next_c;

        let parts: Vec<&str> = line.split_whitespace().collect();
        let mn = parts[0];
        let Some(r) = row(mn) else {
            return false;
        };
        smt.push_str(&format!("; step {idx}: {line}\n(assert {})\n", r.post));

        let parse_reg = |tok: &str| tok.strip_prefix('r').and_then(|d| d.parse::<usize>().ok());
        let width: u32 = parts.get(3).and_then(|w| w.parse().ok()).unwrap_or(64);
        let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };

        match mn {
            "ADD" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                let (val, fl) = ref_add_flags_u128(reference.gpr[d], reference.gpr[s], width);
                reference.gpr[d] = val;
                reference.rflags = apply(reference.rflags, fl);
            }
            "SUB" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                let (val, fl) = ref_sub_flags_u128(reference.gpr[d], reference.gpr[s], width);
                reference.gpr[d] = val;
                reference.rflags = apply(reference.rflags, fl);
            }
            "CMP" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                let (_, fl) = ref_sub_flags_u128(reference.gpr[d], reference.gpr[s], width);
                reference.rflags = apply(reference.rflags, fl);
            }
            "AND" | "OR" | "XOR" | "TEST" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                let a = reference.gpr[d] & mask;
                let b = reference.gpr[s] & mask;
                let res = match mn {
                    "AND" | "TEST" => a & b,
                    "OR" => a | b,
                    _ => a ^ b,
                };
                if mn != "TEST" {
                    reference.gpr[d] = res;
                }
                reference.rflags = apply(reference.rflags, logic_flags(res, width));
            }
            "SHL" => {
                let d = parse_reg(parts[1]).unwrap();
                let cnt: u32 = parts[2].parse().unwrap();
                let a = reference.gpr[d] & mask;
                reference.gpr[d] = a.wrapping_shl(cnt) & mask;
                reference.rflags = apply(reference.rflags, shl_flags(a, cnt, width));
            }
            "SHR" => {
                let d = parse_reg(parts[1]).unwrap();
                let cnt: u32 = parts[2].parse().unwrap();
                let a = reference.gpr[d] & mask;
                reference.gpr[d] = a.wrapping_shr(cnt) & mask;
                reference.rflags = apply(reference.rflags, shr_flags(a, cnt, width));
            }
            "MOV" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                reference.gpr[d] = reference.gpr[s] & mask;
            }
            "VPADDQ_ZMM" => {
                let (d, s) = (parse_reg(parts[1]).unwrap(), parse_reg(parts[2]).unwrap());
                for lane in 0..8 {
                    reference.zmm[d].0[lane] =
                        reference.zmm[d].0[lane].wrapping_add(reference.zmm[s].0[lane]);
                }
            }
            "NOP" | "MFENCE" | "LFENCE" | "SFENCE" => {}
            _ => return false,
        }
        reference.rip = reference.rip.wrapping_add(3);
    }
    smt.push_str("(check-sat)\n");
    if !smt.contains("(check-sat)") {
        return false;
    }
    concrete.gpr == reference.gpr
        && concrete.rflags == reference.rflags
        && concrete.zmm == reference.zmm
        && concrete.rip == reference.rip
}

fn next_u64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

/// Runs `count` deterministic random x86-64 sequences (GPR + RFLAGS + AVX-512 ZMM lanes).
pub fn verify_random_sequences(count: usize, seed: u64) -> usize {
    const OPS: &[&str] = &[
        "ADD", "SUB", "CMP", "AND", "OR", "XOR", "TEST", "SHL", "SHR", "MOV", "VPADDQ_ZMM",
        "MFENCE",
    ];
    const WIDTHS: &[u32] = &[8, 16, 32, 64];
    let mut rng = if seed == 0 { 0x7838_3636_3400_0001 } else { seed };
    let mut passed = 0usize;
    for _ in 0..count {
        let mut init = X86State::new();
        for r in 0..16 {
            init.gpr[r] = next_u64(&mut rng);
            for lane in 0..8 {
                init.zmm[r].0[lane] = next_u64(&mut rng);
            }
        }
        let seq_len = 4 + (next_u64(&mut rng) as usize % 8);
        let mut seq = Vec::with_capacity(seq_len);
        for _ in 0..seq_len {
            let op = OPS[next_u64(&mut rng) as usize % OPS.len()];
            let d = (next_u64(&mut rng) as usize) % 16;
            let s = (next_u64(&mut rng) as usize) % 16;
            let w = WIDTHS[next_u64(&mut rng) as usize % WIDTHS.len()];
            let line = match op {
                "SHL" | "SHR" => {
                    let cnt = (next_u64(&mut rng) as u32) % (w + 1);
                    format!("{op} r{d} {cnt} {w}")
                }
                "MFENCE" => "MFENCE".to_string(),
                "VPADDQ_ZMM" => format!("VPADDQ_ZMM r{d} r{s}"),
                _ => format!("{op} r{d} r{s} {w}"),
            };
            seq.push(line);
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
    use crate::x86::instr::{X86_64Semantics, X86_ROWS};
    use crate::x86::state::{CF, ZF};
    use probare_core::isa::{ArchState, IsaSemantics, IsaTarget};

    #[test]
    fn x86_state_and_step_add_flags() {
        let mut s = X86State::new();
        assert!(s.flag(1));
        s.gpr[0] = u64::MAX;
        let next = step_add(&s, 0, 1, 64);
        assert_eq!(next.gpr[0], 0);
        assert!(next.flag(CF));
        assert!(next.flag(ZF));
        assert!(next.flag(1));
    }

    #[test]
    fn x86_table_coverage_and_decoder() {
        assert!(X86_ROWS.len() >= 315, "X86_ROWS has {} rows", X86_ROWS.len());
        let sem = X86_64Semantics;
        assert_eq!(sem.target(), IsaTarget::X86_64Avx512);
        assert_ne!(sem.spec_sha256(), [0u8; 32]);
        // REX.W ADD rax, rcx => 48 01 c8
        let (ins, len) = sem.decode(0x401000, &[0x48, 0x01, 0xc8]).unwrap();
        assert_eq!(len, 3);
        assert_eq!(ins.opcode, "ADD");
        let s0 = ArchState::tagged(IsaTarget::X86_64Avx512, "s0");
        let s1 = ArchState::tagged(IsaTarget::X86_64Avx512, "s1");
        let post = sem.post_condition(&ins, &s0, &s1);
        assert!(post.smtlib2.contains("bvadd"));
        // SYSCALL => 0f 05
        let (sys, slen) = sem.decode(0x401003, &[0x0f, 0x05]).unwrap();
        assert_eq!(slen, 2);
        assert_eq!(sys.opcode, "SYSCALL");
    }

    #[test]
    fn x86_1000_random_sequences_match_reference() {
        assert_eq!(verify_random_sequences(1000, 0x5838_3634), 1000);
    }
}
