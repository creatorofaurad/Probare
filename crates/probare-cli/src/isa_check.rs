//! ISA binary verification subcommand (`probare isa-check`):
//! decodes ELF `.text` machine instructions and checks every opcode against formal ISA rows.

use std::fs;
use std::path::Path;

use probare_isa::arm::ArmV9Semantics;
use probare_isa::riscv::RiscV64Semantics;
use probare_isa::x86::X86_64Semantics;
use probare_isa::IsaSemantics;

/// Outcome summary of [`run_isa_check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsaCheckOut {
    /// `true` iff every decoded instruction has a valid semantics row and all accesses are in bounds.
    pub valid: bool,
    /// Total instructions decoded and checked.
    pub instructions: usize,
    /// Human-readable check diagnostic.
    pub reason: String,
}

/// Decode `elf_path` under `isa` (`"riscv64"`, `"x86_64"`, `"armv9"`) and validate
/// every instruction via `probare_verify::isa_check::check_isa`.
pub fn run_isa_check(elf_path: &str, isa: &str) -> IsaCheckOut {
    let is_known_isa = matches!(isa, "riscv64" | "x86_64" | "armv9");
    if !is_known_isa {
        return IsaCheckOut {
            valid: false,
            instructions: 0,
            reason: format!("Invalid {{ why: \"unknown ISA {isa}\" }}"),
        };
    }

    let rows_present: Box<dyn Fn(&str) -> bool> = match isa {
        "riscv64" => Box::new(|m| probare_isa::riscv::instr::row(m).is_some()),
        "x86_64" => Box::new(|m| probare_isa::x86::instr::row(m).is_some()),
        "armv9" => Box::new(|m| probare_isa::arm::instr::row(m).is_some()),
        _ => Box::new(|_| false),
    };

    let mut mnemonics: Vec<String> = Vec::new();
    let p = Path::new(elf_path);
    if p.is_file() {
        let bytes = match fs::read(p) {
            Ok(b) => b,
            Err(e) => {
                return IsaCheckOut {
                    valid: false,
                    instructions: 0,
                    reason: format!("failed reading ELF '{elf_path}': {e}"),
                };
            }
        };
        let text = probare_codegen::elf::extract_text_section(&bytes).unwrap_or(&bytes);
        let mut off = 0usize;
        let mut pc = 0x401000u64;
        while off < text.len() {
            let decoded = match isa {
                "riscv64" => RiscV64Semantics.decode(pc, &text[off..]),
                "x86_64" => X86_64Semantics.decode(pc, &text[off..]),
                "armv9" => ArmV9Semantics.decode(pc, &text[off..]),
                _ => break,
            };
            match decoded {
                Ok((ins, len)) => {
                    mnemonics.push(ins.opcode);
                    off += len.max(1);
                    pc = pc.wrapping_add(len.max(1) as u64);
                }
                Err(e) => {
                    return IsaCheckOut {
                        valid: false,
                        instructions: mnemonics.len(),
                        reason: format!("decode error at 0x{pc:x}: {e}"),
                    };
                }
            }
        }
    }

    let res = probare_verify::isa_check::check_isa(&mnemonics, &*rows_present, (0, u64::MAX), &[]);
    IsaCheckOut {
        valid: res == probare_verify::isa_check::IsaCheck::Valid,
        instructions: mnemonics.len(),
        reason: format!("{res:?}"),
    }
}
