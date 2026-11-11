//! Predicated EVEX IR node definitions for AVX-512 code generation.

use probare_ir::Formula;

/// EVEX masking semantics under AVX-512 opmask register predication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvexMasking {
    /// Merging: destination lane is preserved if mask bit is 0 (`{k1}`).
    Merging,
    /// Zeroing: destination lane is cleared to 0 if mask bit is 0 (`{k1}{z}`).
    Zeroing,
}

/// An EVEX operation supported for verified compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvexOpcode {
    /// Fused Multiply-Add: `dest = (src1 * src2) + dest` (e.g. `vfmadd231ps` / `vfmadd231d`)
    Fma231,
    /// Vector Add: `dest = src1 + src2` (e.g. `vpaddd` / `vaddps`)
    Add,
    /// Vector Multiply: `dest = src1 * src2` (e.g. `vpmulld` / `vmulps`)
    Mul,
    /// Vector Subtract: `dest = src1 - src2` (e.g. `vpsubd` / `vsubps`)
    Sub,
}

impl EvexOpcode {
    /// Canonical x86-64 EVEX assembly mnemonic.
    pub fn mnemonic(&self) -> &'static str {
        match self {
            EvexOpcode::Fma231 => "vfmadd231ps",
            EvexOpcode::Add => "vpaddd",
            EvexOpcode::Mul => "vpmulld",
            EvexOpcode::Sub => "vpsubd",
        }
    }
}

/// A verified, predicated EVEX instruction node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedEvexNode {
    /// The target EVEX instruction opcode.
    pub opcode: EvexOpcode,
    /// Destination 512-bit vector register (e.g., `"zmm0"`).
    pub dest_reg: String,
    /// First source 512-bit vector register (e.g., `"zmm1"`).
    pub src1_reg: String,
    /// Second source 512-bit vector register (e.g., `"zmm2"`).
    pub src2_reg: String,
    /// 16-bit/8-bit opmask register (e.g., `"k1"`).
    pub mask_reg: String,
    /// Masking mode (Merging `{k1}` vs Zeroing `{k1}{z}`).
    pub masking_mode: EvexMasking,
    /// The formal QF_ABV proof obligation confirming memory safety.
    pub memory_safety_proof: Formula,
}

impl VerifiedEvexNode {
    /// Emits native GNU / LLVM x86-64 assembly string for this predicated EVEX instruction.
    pub fn emit_assembly(&self) -> String {
        let mask_suffix = match self.masking_mode {
            EvexMasking::Merging => format!("{{{}}}", self.mask_reg),
            EvexMasking::Zeroing => format!("{{{}}}{{z}}", self.mask_reg),
        };
        format!(
            "{} %{}, %{}, %{}{}",
            self.opcode.mnemonic(),
            self.src2_reg,
            self.src1_reg,
            self.dest_reg,
            mask_suffix
        )
    }
}
