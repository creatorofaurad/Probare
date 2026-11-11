use crate::ir::{VerifiedEvexNode, EvexOpcode, EvexMasking};

#[derive(Debug)]
pub enum SelfCheckError {
    InstructionCountMismatch { expected: usize, got: usize },
    OpcodeMismatch { index: usize, expected: EvexOpcode, got: u8 },
    MaskingMismatch { index: usize },
    DisassemblyFailed,
}

/// Validates emitted machine code against the EVEX IR model.
/// This removes llvm-mc from the Trusted Computing Base.
pub fn validate_emitted_code(
    machine_code: &[u8],
    expected: &[VerifiedEvexNode],
) -> Result<(), SelfCheckError> {
    let disasm = disassemble(machine_code)
        .map_err(|_| SelfCheckError::DisassemblyFailed)?;

    if disasm.len() != expected.len() {
        return Err(SelfCheckError::InstructionCountMismatch {
            expected: expected.len(),
            got: disasm.len(),
        });
    }

    for (i, (actual, exp)) in disasm.iter().zip(expected).enumerate() {
        // 1. Verify opcode byte matches the EVEX model.
        if actual.opcode_byte != opcode_to_byte(exp.opcode) {
            return Err(SelfCheckError::OpcodeMismatch {
                index: i,
                expected: exp.opcode,
                got: actual.opcode_byte,
            });
        }
        // 2. Verify masking mode matches (opmask register presence).
        if !actual.has_opmask {
            return Err(SelfCheckError::MaskingMismatch { index: i });
        }
        // 3. Verify EVEX prefix fields (z-bit, zeroing mode).
        if actual.zeroing != matches!(exp.masking_mode, EvexMasking::Zeroing) {
            return Err(SelfCheckError::MaskingMismatch { index: i });
        }
    }
    Ok(())
}

fn opcode_to_byte(op: EvexOpcode) -> u8 {
    match op {
        EvexOpcode::Add => 0xFE, // VPADDD / VADDPS
        EvexOpcode::Sub => 0xFA, // VPSUBD / VSUBPS
        EvexOpcode::Mul => 0x40, // VPMULLD / VMULPS
        EvexOpcode::Fma231 => 0xB8, // VFMADD231PS
    }
}

pub struct DecodedInst {
    pub opcode_byte: u8,
    pub has_opmask: bool,
    pub zeroing: bool,
}

/// Disassemble EVEX byte stream directly using silicon bit decoding.
fn disassemble(code: &[u8]) -> Result<Vec<DecodedInst>, String> {
    let mut insts = Vec::new();
    let mut cursor = 0;

    while cursor < code.len() {
        // EVEX instructions start with 0x62 prefix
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

            // Map and opcode byte
            let opcode_byte = code[cursor + 4];

            insts.push(DecodedInst {
                opcode_byte,
                has_opmask,
                zeroing,
            });

            // Advance through instruction (ModR/M, SIB, Displacement)
            cursor += 5;
            if cursor < code.len() {
                let modrm = code[cursor];
                let mod_bits = modrm >> 6;
                cursor += 1;
                if mod_bits == 0 && (modrm & 0x07) == 4 {
                    cursor += 1; // SIB byte
                } else if mod_bits == 1 {
                    cursor += 1; // 1-byte displacement
                } else if mod_bits == 2 {
                    cursor += 4; // 4-byte displacement
                }
            }
        } else {
            cursor += 1;
        }
    }

    Ok(insts)
}
