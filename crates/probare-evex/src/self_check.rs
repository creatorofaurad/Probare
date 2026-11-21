//! Direct silicon EVEX byte-stream decoder and self-check validator.

use crate::ir::{EvexMasking, EvexOpcode, VerifiedEvexNode};

/// Errors produced when validating emitted EVEX machine code against the IR specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfCheckError {
    /// Decoded instruction count differed from expected IR instruction count.
    InstructionCountMismatch {
        /// Expected number of EVEX instructions.
        expected: usize,
        /// Actual number of EVEX instructions decoded.
        got: usize,
    },
    /// Decoded primary opcode byte did not match expected EVEX opcode.
    OpcodeMismatch {
        /// Instruction index in stream.
        index: usize,
        /// Expected EVEX opcode.
        expected: EvexOpcode,
        /// Actual opcode byte decoded from stream.
        got: u8,
    },
    /// Opmask register presence or zeroing/merging bit did not match IR specification.
    MaskingMismatch {
        /// Instruction index in stream.
        index: usize,
    },
    /// Machine code stream contained a truncated or malformed EVEX prefix.
    DisassemblyFailed,
}

/// Validates emitted machine code against the EVEX IR model.
///
/// Removes `llvm-mc` from the Trusted Computing Base by decoding EVEX prefixes directly.
pub fn validate_emitted_code(
    machine_code: &[u8],
    expected: &[VerifiedEvexNode],
) -> Result<(), SelfCheckError> {
    let disasm = disassemble(machine_code).map_err(|_| SelfCheckError::DisassemblyFailed)?;

    if disasm.len() != expected.len() {
        return Err(SelfCheckError::InstructionCountMismatch {
            expected: expected.len(),
            got: disasm.len(),
        });
    }

    for (i, (actual, exp)) in disasm.iter().zip(expected).enumerate() {
        if actual.opcode_byte != opcode_to_byte(exp.opcode) {
            return Err(SelfCheckError::OpcodeMismatch {
                index: i,
                expected: exp.opcode,
                got: actual.opcode_byte,
            });
        }
        if !actual.has_opmask {
            return Err(SelfCheckError::MaskingMismatch { index: i });
        }
        if actual.zeroing != matches!(exp.masking_mode, EvexMasking::Zeroing) {
            return Err(SelfCheckError::MaskingMismatch { index: i });
        }
    }
    Ok(())
}

fn opcode_to_byte(op: EvexOpcode) -> u8 {
    match op {
        EvexOpcode::Add => 0xFE,
        EvexOpcode::Sub => 0xFA,
        EvexOpcode::Mul => 0x40,
        EvexOpcode::Fma231 => 0xB8,
    }
}

/// Decoded EVEX instruction fields used during self-checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInst {
    /// Primary opcode byte following the 4-byte `0x62` EVEX prefix.
    pub opcode_byte: u8,
    /// True if opmask register `k1`..`k7` is active (`aaa != 0`).
    pub has_opmask: bool,
    /// True if EVEX `z`-bit selects zeroing predication (`{z}`).
    pub zeroing: bool,
}

/// Disassembles an EVEX byte stream directly using bit-level prefix decoding.
fn disassemble(code: &[u8]) -> Result<Vec<DecodedInst>, String> {
    let mut insts = Vec::new();
    let mut cursor = 0;

    while cursor < code.len() {
        if code[cursor] == 0x62 {
            if cursor + 4 >= code.len() {
                return Err("Truncated EVEX instruction".to_string());
            }
            let _p1 = code[cursor + 1];
            let _p2 = code[cursor + 2];
            let p3 = code[cursor + 3];

            let opmask = p3 & 0x07;
            let zeroing = (p3 & 0x80) != 0;
            let has_opmask = opmask != 0;
            let opcode_byte = code[cursor + 4];

            insts.push(DecodedInst {
                opcode_byte,
                has_opmask,
                zeroing,
            });

            cursor += 5;
            if cursor < code.len() {
                let modrm = code[cursor];
                let mod_bits = modrm >> 6;
                cursor += 1;
                if (mod_bits == 0 && (modrm & 0x07) == 4) || mod_bits == 1 {
                    cursor += 1;
                } else if mod_bits == 2 {
                    cursor += 4;
                }
            }
        } else {
            cursor += 1;
        }
    }

    Ok(insts)
}
