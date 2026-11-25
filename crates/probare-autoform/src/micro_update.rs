//! Micro-update / SER (Security-Relevant Memory Subset): trace accessed bytes,
//! abstract all irrelevant memory bytes to a single symbolic byte `ser_abs`.
//! Target 2–21× formula-size reduction (BENCHMARK, not a correctness assumption).

use probare_ir::{MemoryState, Term};
use std::collections::HashSet;

/// SER abstraction result.
#[derive(Debug, Clone)]
pub struct SerAbstraction {
    /// Concrete byte offsets touched by security-relevant operations.
    pub relevant: HashSet<u64>,
    /// Name of the single symbolic byte representing abstracted irrelevant memory.
    pub symbolic_byte: String,
    /// Emitted SMT-LIB2 abstraction constraint.
    pub smt: String,
    /// Total byte span of the original memory region.
    pub original_bytes: u64,
    /// Number of security-relevant bytes retained.
    pub abstracted_bytes: u64,
}

/// Compute the security-relevant subset directly from a `probare_ir::MemoryState`.
pub fn compute_ser_from_memory(mem: &MemoryState, total_bytes: u64) -> SerAbstraction {
    let mut relevant = HashSet::new();
    for (_is_write, addr_term, width) in &mem.accesses {
        let base = match addr_term {
            Term::BitVecLit(v, _) => *v as u64,
            _ => 0,
        };
        let w = u64::from((*width).max(1));
        for off in 0..w {
            relevant.insert(base.saturating_add(off));
        }
    }
    let total = total_bytes.max(relevant.len() as u64);
    build_ser(relevant, total)
}

/// Compute the security-relevant subset from a textual IR/source memory trace.
pub fn compute_ser(src: &str) -> SerAbstraction {
    let mut relevant = HashSet::new();
    let mut line_bytes = 0u64;
    let mut explicit_region: Option<u64> = None;
    for line in src.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("load") || lower.contains("store") || lower.contains("gep") {
            let base = parse_offset_hint(&lower).unwrap_or(0);
            let width = parse_width_hint(&lower).unwrap_or(8);
            for off in 0..width {
                relevant.insert(base.saturating_add(off));
            }
        }
        if let Some(sz) = parse_region_size(&lower) {
            explicit_region = Some(explicit_region.map_or(sz, |prev| prev.max(sz)));
        } else {
            line_bytes += 1;
        }
    }
    let original_bytes = explicit_region.unwrap_or(line_bytes);
    build_ser(relevant, original_bytes)
}

fn build_ser(relevant: HashSet<u64>, original_bytes: u64) -> SerAbstraction {
    let symbolic_byte = String::from("ser_abs");
    let abstracted_bytes = relevant.len() as u64;
    let mut smt = String::from("; SER abstraction\n(declare-const ser_abs (_ BitVec 8))\n");
    smt.push_str(
        "(assert (forall ((a (_ BitVec 64))) (=> (not (relevant a)) (= (mem a) ser_abs))))\n",
    );
    smt.push_str(&format!(
        "; relevant bytes: {abstracted_bytes} / {original_bytes}\n"
    ));
    SerAbstraction {
        relevant,
        symbolic_byte,
        smt,
        original_bytes,
        abstracted_bytes,
    }
}

fn parse_offset_hint(line: &str) -> Option<u64> {
    for tok in line.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']')) {
        if let Some(hex) = tok.strip_prefix("0x") {
            if let Ok(v) = u64::from_str_radix(hex, 16) {
                return Some(v);
            }
        } else if let Some(off) = tok.strip_prefix('+') {
            if let Ok(v) = off.parse::<u64>() {
                return Some(v);
            }
        }
    }
    None
}

fn parse_width_hint(line: &str) -> Option<u64> {
    if line.contains("i8") {
        Some(1)
    } else if line.contains("i16") {
        Some(2)
    } else if line.contains("i32") {
        Some(4)
    } else if line.contains("i64") {
        Some(8)
    } else {
        None
    }
}

fn parse_region_size(line: &str) -> Option<u64> {
    let rest = line.split("region_bytes=").nth(1)?;
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num.parse::<u64>().ok()
}

impl SerAbstraction {
    /// Reduction factor (`original / abstracted`), guarded against div-by-zero.
    pub fn reduction(&self) -> f64 {
        if self.abstracted_bytes == 0 {
            1.0
        } else {
            self.original_bytes as f64 / self.abstracted_bytes as f64
        }
    }
}
