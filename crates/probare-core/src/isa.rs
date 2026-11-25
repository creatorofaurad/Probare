//! Formal ISA semantics trait and architectural state primitives in the TCB.
//!
//! Defines the zero-dependency interface shared by `probare-isa` (Phase 7),
//! `probare-codegen` (Phase 8), and `probare-verify` (Phase 10). All maps use
//! [`BTreeMap`] to guarantee byte-identical deterministic iteration order.

use std::collections::BTreeMap;
use std::fmt;

/// Target hardware instruction set architecture supported by Probare Vector B.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum IsaTarget {
    /// RISC-V 64-bit General + Compressed (RV64GC).
    RiscV64Gc = 1,
    /// x86-64 with SSE4.2 + AVX-512 extensions.
    X86_64Avx512 = 2,
    /// ARMv9 A-profile (AArch64).
    ArmV9A = 3,
}

impl IsaTarget {
    /// Canonical lowercase identifier for this ISA target.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RiscV64Gc => "riscv64gc",
            Self::X86_64Avx512 => "x86_64_avx512",
            Self::ArmV9A => "armv9a",
        }
    }

    /// Native pointer width in bits (`64` for all three Vector B ISAs).
    pub const fn pointer_width_bits(self) -> u32 {
        64
    }

    /// Number of architectural general-purpose registers.
    pub const fn gpr_count(self) -> usize {
        match self {
            Self::RiscV64Gc => 32,
            Self::X86_64Avx512 => 16,
            Self::ArmV9A => 31,
        }
    }

    /// Whether the target ISA uses little-endian byte order.
    pub const fn is_little_endian(self) -> bool {
        true
    }
}

impl fmt::Display for IsaTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Classification of an architectural register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegisterClass {
    /// General-purpose integer register.
    GeneralPurpose,
    /// IEEE-754 floating-point register.
    FloatingPoint,
    /// SIMD / vector register (XMM/YMM/ZMM, V/Z, or RVV).
    Vector,
    /// Control / status register (CSR, CR0..CR4, MSR, SCTLR_EL1).
    ControlStatus,
    /// Condition-code / flags register (RFLAGS, NZCV).
    Flags,
    /// Architectural program counter (`pc` / `rip`).
    ProgramCounter,
}

/// Typed register identifier with architectural name and bit width.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegisterId {
    /// Architectural register name (e.g. `"x1"`, `"rax"`, `"zmm0"`).
    pub name: String,
    /// Architectural encoding number.
    pub code: u16,
    /// Width in bits (`64`, `128`, `256`, `512`, etc.).
    pub width_bits: u16,
    /// Register bank classification.
    pub class: RegisterClass,
}

/// Symbolic architectural state passed to [`IsaSemantics`] pre/post-condition generators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchState {
    /// Target ISA for this architectural state.
    pub target: IsaTarget,
    /// Deterministic state epoch suffix (e.g. `"s0"`, `"s1"`).
    pub state_tag: String,
    /// Symbolic register name bindings (`arch_reg -> smt_var_name`), sorted deterministically.
    pub registers: BTreeMap<String, String>,
    /// Symbolic program counter SMT variable name.
    pub pc_var: String,
    /// Symbolic byte-addressed memory array SMT variable name.
    pub mem_var: String,
    /// Symbolic flags / status register SMT variable name.
    pub flags_var: String,
    /// Current hardware privilege ring/EL (`0` = user/EL0, `1` = supervisor/EL1/ring0).
    pub privilege_level: u8,
}

impl ArchState {
    /// Constructs a canonical tagged architectural state for `target` at epoch `state_tag`.
    pub fn tagged(target: IsaTarget, state_tag: impl Into<String>) -> Self {
        let tag = state_tag.into();
        let mut registers = BTreeMap::new();
        match target {
            IsaTarget::RiscV64Gc => {
                for i in 0..32u8 {
                    let r = format!("x{i}");
                    registers.insert(r.clone(), format!("{r}_{tag}"));
                }
            }
            IsaTarget::X86_64Avx512 => {
                let gprs = [
                    "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10",
                    "r11", "r12", "r13", "r14", "r15",
                ];
                for r in gprs {
                    registers.insert(r.to_string(), format!("{r}_{tag}"));
                }
            }
            IsaTarget::ArmV9A => {
                for i in 0..31u8 {
                    let r = format!("x{i}");
                    registers.insert(r.clone(), format!("{r}_{tag}"));
                }
                registers.insert("sp".to_string(), format!("sp_{tag}"));
            }
        }
        Self {
            target,
            pc_var: format!("pc_{tag}"),
            mem_var: format!("mem_{tag}"),
            flags_var: format!("flags_{tag}"),
            state_tag: tag,
            registers,
            privilege_level: 1,
        }
    }

    /// Looks up the SMT variable name bound to `arch_reg`, falling back to a tagged symbol.
    pub fn reg_var(&self, arch_reg: &str) -> String {
        self.registers
            .get(arch_reg)
            .cloned()
            .unwrap_or_else(|| format!("{arch_reg}_{}", self.state_tag))
    }
}

/// Operand of a decoded machine instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IsaOperand {
    /// Register operand by canonical architectural name.
    Register(String),
    /// Signed/unsigned immediate value and bit width.
    Immediate {
        /// Two's complement immediate value.
        value: i128,
        /// Bit width of the immediate field.
        width_bits: u32,
    },
    /// Base-plus-displacement memory operand.
    Memory {
        /// Base register name (e.g. `"rsp"`, `"x2"`).
        base: String,
        /// Optional scaled index register and scale factor (`1, 2, 4, 8`).
        index: Option<(String, u8)>,
        /// Signed byte displacement.
        displacement: i64,
        /// Access width in bytes.
        width_bytes: u16,
    },
    /// Symbolic jump/call target label or relative offset.
    TargetOffset(i64),
}

/// Decoded machine instruction with exact byte encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsaInstruction {
    /// Architecture that produced this instruction.
    pub target: IsaTarget,
    /// Canonical mnemonic/opcode (e.g. `"addi"`, `"movq"`, `"vaddps"`).
    pub opcode: String,
    /// Exact encoded machine instruction bytes.
    pub encoding: Vec<u8>,
    /// Ordered operands.
    pub operands: Vec<IsaOperand>,
    /// Virtual program counter where the instruction resides.
    pub pc: u64,
}

/// Lightweight, dependency-free SMT-LIB2 formula container used across TCB trait boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolicExpr {
    /// Canonical SMT-LIB2 S-expression string (must be balanced and side-effect-free).
    pub smtlib2: String,
}

impl SymbolicExpr {
    /// Wraps an SMT-LIB2 S-expression string.
    pub fn new(smtlib2: impl Into<String>) -> Self {
        Self {
            smtlib2: smtlib2.into(),
        }
    }

    /// Constant boolean `true` formula.
    pub fn bool_true() -> Self {
        Self::new("true")
    }

    /// Constant boolean `false` formula.
    pub fn bool_false() -> Self {
        Self::new("false")
    }
}

/// Kind of memory effect performed by an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryAccessKind {
    /// Instruction performs no memory access.
    None,
    /// Load from memory.
    Read,
    /// Store to memory.
    Write,
    /// Atomic read-modify-write (CAS / LR-SC / AMO / LOCK prefix).
    AtomicRmw,
    /// Memory ordering barrier / fence.
    Fence,
}

/// Hardware memory ordering strength of a memory operation or fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryOrdering {
    /// Plain relaxed access.
    Relaxed,
    /// Acquire ordering (subsequent loads/stores stay after).
    Acquire,
    /// Release ordering (prior loads/stores stay before).
    Release,
    /// Combined acquire-release ordering.
    AcqRel,
    /// Full sequentially consistent barrier.
    SeqCst,
}

/// Summary of an instruction's memory effect under a given [`ArchState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryEffect {
    /// Kind of memory operation.
    pub kind: MemoryAccessKind,
    /// Symbolic 64-bit effective address expression (if `kind` accesses memory).
    pub address_expr: Option<SymbolicExpr>,
    /// Number of bytes accessed (`0` for `None` or `Fence`).
    pub size_bytes: u32,
    /// Required natural alignment in bytes (`1` if unaligned allowed).
    pub alignment_bytes: u32,
    /// Memory ordering strength.
    pub ordering: MemoryOrdering,
}

impl MemoryEffect {
    /// Constructs a no-op [`MemoryEffect`] for register-only instructions.
    pub const fn none() -> Self {
        Self {
            kind: MemoryAccessKind::None,
            address_expr: None,
            size_bytes: 0,
            alignment_bytes: 1,
            ordering: MemoryOrdering::Relaxed,
        }
    }
}

/// Architectural side effects beyond plain GPR/memory updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideEffect {
    /// Software or hardware interrupt vector raised.
    Interrupt(u16),
    /// Synchronous architectural exception (e.g. `"divide_error"`, `"page_fault"`).
    Exception(&'static str),
    /// Modification of a specific status flag bit (e.g. `"CF"`, `"ZF"`, `"OF"`).
    FlagWrite(String),
    /// Privilege ring / exception level transition.
    PrivilegeTransition {
        /// Origin privilege level.
        from: u8,
        /// Destination privilege level.
        to: u8,
    },
    /// TLB shootdown / invalidation (`invlpg`, `sfence.vma`, `tlbi`).
    TlbFlush,
    /// Explicit architectural memory barrier instruction.
    MemoryBarrier(String),
    /// Port-mapped I/O access (`in`/`out` on x86-64).
    IoPortAccess {
        /// I/O port address.
        port: u16,
        /// `true` for write (`out`), `false` for read (`in`).
        is_write: bool,
    },
}

/// Errors encountered while decoding a raw machine instruction byte slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IsaDecodeError {
    /// Input byte slice ended before a complete instruction could be decoded.
    Truncated {
        /// Program counter where truncation occurred.
        pc: u64,
    },
    /// Byte sequence does not correspond to a valid encoding in this ISA.
    InvalidEncoding {
        /// Program counter of invalid instruction.
        pc: u64,
        /// Leading raw bytes (up to 4) for diagnostics.
        lead_bytes: Vec<u8>,
    },
    /// Instruction belongs to an unmodeled extension outside the specification boundary.
    UnsupportedInstruction {
        /// Program counter.
        pc: u64,
        /// Human-readable description.
        detail: String,
    },
}

impl fmt::Display for IsaDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { pc } => write!(f, "truncated instruction encoding at 0x{pc:x}"),
            Self::InvalidEncoding { pc, lead_bytes } => {
                write!(
                    f,
                    "invalid instruction encoding at 0x{pc:x}: {lead_bytes:02x?}"
                )
            }
            Self::UnsupportedInstruction { pc, detail } => {
                write!(f, "unsupported instruction at 0x{pc:x}: {detail}")
            }
        }
    }
}

impl std::error::Error for IsaDecodeError {}

/// Formal Instruction Set Architecture semantics trait (part of the Vector B TCB interface).
///
/// Implemented by `probare-isa` for RV64GC, x86-64 (SSE4.2 + AVX-512), and ARMv9-A,
/// and consumed by `probare-codegen`, `probare-refine`, and `probare-verify`.
pub trait IsaSemantics {
    /// Returns the target ISA handled by this semantics provider.
    fn target(&self) -> IsaTarget;

    /// Returns the monotonically increasing formal ISA specification version embedded in `.pch` v3.
    fn spec_version(&self) -> u32;

    /// Returns the canonical SHA-256 digest of the ISA semantic specification table.
    fn spec_sha256(&self) -> [u8; 32];

    /// Decodes one instruction starting at `bytes[0]` located at virtual address `pc`,
    /// returning `(instruction, byte_length)`.
    fn decode(&self, pc: u64, bytes: &[u8]) -> Result<(IsaInstruction, usize), IsaDecodeError>;

    /// Returns the SMT-LIB2 pre-condition required for `instr` to execute without trapping
    /// in architectural state `state`.
    fn pre_condition(&self, instr: &IsaInstruction, state: &ArchState) -> SymbolicExpr;

    /// Returns the SMT-LIB2 transition relation linking `state` to `next_state` for `instr`.
    fn post_condition(
        &self,
        instr: &IsaInstruction,
        state: &ArchState,
        next_state: &ArchState,
    ) -> SymbolicExpr;

    /// Describes the memory effect of `instr` in `state`.
    fn memory_effect(&self, instr: &IsaInstruction, state: &ArchState) -> MemoryEffect;

    /// Lists architectural side effects (flags, barriers, exceptions, interrupts) of `instr`.
    fn side_effects(&self, instr: &IsaInstruction) -> Vec<SideEffect>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arch_state_deterministic_registers() {
        let rv = ArchState::tagged(IsaTarget::RiscV64Gc, "s0");
        assert_eq!(rv.registers.len(), 32);
        assert_eq!(rv.reg_var("x1"), "x1_s0");
        assert_eq!(rv.pc_var, "pc_s0");

        let x86 = ArchState::tagged(IsaTarget::X86_64Avx512, "s1");
        assert_eq!(x86.registers.len(), 16);
        assert_eq!(x86.reg_var("rax"), "rax_s1");

        let arm = ArchState::tagged(IsaTarget::ArmV9A, "s2");
        assert_eq!(arm.registers.len(), 32);
        assert_eq!(arm.reg_var("sp"), "sp_s2");
    }
}
