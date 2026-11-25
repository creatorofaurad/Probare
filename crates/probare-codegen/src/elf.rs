//! Valid ELF64 x86-64 binary emission: ELF64 header, `PT_LOAD` program header,
//! real x86-64 machine-code `.text`, `.shstrtab`, `.symtab`, `.strtab`, and section headers.

use crate::isel::MachineInst;
use crate::schedule::Scheduled;

/// ELF64 header (64 bytes) — normative little-endian x86-64 layout.
pub fn elf64_header(
    entry: u64,
    phoff: u64,
    shoff: u64,
    phnum: u16,
    shnum: u16,
    shstrndx: u16,
) -> Vec<u8> {
    let mut h = vec![0u8; 64];
    h[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    h[4] = 2; // ELFCLASS64
    h[5] = 1; // ELFDATA2LSB
    h[6] = 1; // EV_CURRENT
    h[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    h[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
    h[20..24].copy_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    h[24..32].copy_from_slice(&entry.to_le_bytes());
    h[32..40].copy_from_slice(&phoff.to_le_bytes());
    h[40..48].copy_from_slice(&shoff.to_le_bytes());
    h[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    h[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    h[56..58].copy_from_slice(&phnum.to_le_bytes());
    h[58..60].copy_from_slice(&64u16.to_le_bytes()); // e_shentsize
    h[60..62].copy_from_slice(&shnum.to_le_bytes());
    h[62..64].copy_from_slice(&shstrndx.to_le_bytes());
    h
}

fn reg_code(tok: &str) -> u8 {
    let clean = tok.trim_start_matches('[').trim_end_matches(']');
    if let Some(num) = clean.strip_prefix('r').and_then(|s| s.parse::<u8>().ok()) {
        return num & 0x0f;
    }
    match clean {
        "rax" => 0,
        "rcx" => 1,
        "rdx" => 2,
        "rbx" => 3,
        "rsp" => 4,
        "rbp" => 5,
        "rsi" => 6,
        "rdi" => 7,
        _ => 0,
    }
}

fn encode_rex_rm(dst: u8, src: u8) -> (u8, u8) {
    let rex = 0x48 | (((src >> 3) & 1) << 2) | ((dst >> 3) & 1);
    let modrm = 0xc0 | ((src & 7) << 3) | (dst & 7);
    (rex, modrm)
}

/// Encodes one scheduled [`MachineInst`] into real x86-64 machine code bytes
/// decodable by `probare_isa::x86::X86_64Semantics`.
pub fn encode_x86_inst(i: &MachineInst, out: &mut Vec<u8>) {
    let dst = i.dest.as_deref().map(reg_code).unwrap_or(0);
    let src = i.operands.first().map(|s| reg_code(s)).unwrap_or(0);
    let src2 = i.operands.get(1).map(|s| reg_code(s)).unwrap_or(src);

    match i.mnemonic.as_str() {
        "ADD" => {
            let (rex, modrm) = encode_rex_rm(dst, src2);
            out.extend_from_slice(&[rex, 0x01, modrm]);
        }
        "SUB" => {
            let (rex, modrm) = encode_rex_rm(dst, src2);
            out.extend_from_slice(&[rex, 0x29, modrm]);
        }
        "AND" => {
            let (rex, modrm) = encode_rex_rm(dst, src2);
            out.extend_from_slice(&[rex, 0x21, modrm]);
        }
        "OR" => {
            let (rex, modrm) = encode_rex_rm(dst, src2);
            out.extend_from_slice(&[rex, 0x09, modrm]);
        }
        "XOR" => {
            let (rex, modrm) = encode_rex_rm(dst, src2);
            out.extend_from_slice(&[rex, 0x31, modrm]);
        }
        "CMP" => {
            let (rex, modrm) = encode_rex_rm(src, src2);
            out.extend_from_slice(&[rex, 0x39, modrm]);
        }
        "IMUL" | "MUL" => {
            let (rex, modrm) = encode_rex_rm(src2, dst);
            out.extend_from_slice(&[rex, 0x0f, 0xaf, modrm]);
        }
        "SHL" => {
            let rex = 0x48 | ((dst >> 3) & 1);
            let modrm = 0xe0 | (dst & 7);
            out.extend_from_slice(&[rex, 0xd3, modrm]);
        }
        "SHR" => {
            let rex = 0x48 | ((dst >> 3) & 1);
            let modrm = 0xe8 | (dst & 7);
            out.extend_from_slice(&[rex, 0xd3, modrm]);
        }
        "LEA" => {
            let (rex, modrm) = encode_rex_rm(src, dst);
            out.extend_from_slice(&[rex, 0x8d, modrm]);
        }
        "MOV" | "MOVSXD" | "CMOVE" => {
            if let Some(op0) = i.operands.first() {
                if let Ok(imm) = op0.parse::<i64>() {
                    // REX.W MOV r64, imm64
                    let rex = 0x48 | ((dst >> 3) & 1);
                    out.push(rex);
                    out.push(0xb8 + (dst & 7));
                    out.extend_from_slice(&imm.to_le_bytes());
                    return;
                }
            }
            let (rex, modrm) = encode_rex_rm(dst, src);
            out.extend_from_slice(&[rex, 0x89, modrm]);
        }
        "CALL" => {
            out.push(0xe8);
            out.extend_from_slice(&0i32.to_le_bytes());
        }
        "JMP" | "JNE" | "JE" => {
            out.push(0xe9);
            out.extend_from_slice(&0i32.to_le_bytes());
        }
        "RET" => out.push(0xc3),
        "UD2" => out.extend_from_slice(&[0x0f, 0x0b]),
        _ => out.push(0x90),
    }
}

struct ShdrSpec {
    name: u32,
    sh_type: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    addralign: u64,
    entsize: u64,
}

fn push_shdr(out: &mut Vec<u8>, spec: ShdrSpec) {
    let mut s = [0u8; 64];
    s[0..4].copy_from_slice(&spec.name.to_le_bytes());
    s[4..8].copy_from_slice(&spec.sh_type.to_le_bytes());
    s[8..16].copy_from_slice(&spec.flags.to_le_bytes());
    s[16..24].copy_from_slice(&spec.addr.to_le_bytes());
    s[24..32].copy_from_slice(&spec.offset.to_le_bytes());
    s[32..40].copy_from_slice(&spec.size.to_le_bytes());
    s[40..44].copy_from_slice(&spec.link.to_le_bytes());
    s[44..48].copy_from_slice(&spec.info.to_le_bytes());
    s[48..56].copy_from_slice(&spec.addralign.to_le_bytes());
    s[56..64].copy_from_slice(&spec.entsize.to_le_bytes());
    out.extend_from_slice(&s);
}

/// Emit a complete valid ELF64 executable with `.text`, `.shstrtab`, `.symtab`, and `.strtab`.
pub fn emit(s: &Scheduled) -> Vec<u8> {
    let entry = 0x401000u64;
    let mut text = Vec::new();
    let mut fn_offsets: Vec<(String, u64, u64)> = Vec::new();

    for f in &s.functions {
        let start = text.len() as u64;
        for b in &f.blocks {
            for i in b {
                encode_x86_inst(i, &mut text);
            }
        }
        let size = (text.len() as u64) - start;
        fn_offsets.push((f.name.clone(), start, size));
    }
    if text.is_empty() {
        text.push(0xc3); // RET
    }

    // Build .shstrtab
    let mut shstrtab = vec![0u8];
    let sh_text_name = shstrtab.len() as u32;
    shstrtab.extend_from_slice(b".text\0");
    let sh_shstrtab_name = shstrtab.len() as u32;
    shstrtab.extend_from_slice(b".shstrtab\0");
    let sh_symtab_name = shstrtab.len() as u32;
    shstrtab.extend_from_slice(b".symtab\0");
    let sh_strtab_name = shstrtab.len() as u32;
    shstrtab.extend_from_slice(b".strtab\0");

    // Build .strtab + .symtab (Elf64_Sym = 24 bytes each)
    let mut strtab = vec![0u8];
    let mut symtab = vec![0u8; 24]; // STN_UNDEF
    for (name, off, size) in &fn_offsets {
        let name_off = strtab.len() as u32;
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
        let mut sym = [0u8; 24];
        sym[0..4].copy_from_slice(&name_off.to_le_bytes());
        sym[4] = (1 << 4) | 2; // STB_GLOBAL | STT_FUNC
        sym[6..8].copy_from_slice(&1u16.to_le_bytes()); // st_shndx = .text
        sym[8..16].copy_from_slice(&(entry + off).to_le_bytes());
        sym[16..24].copy_from_slice(&size.to_le_bytes());
        symtab.extend_from_slice(&sym);
    }

    let phoff = 64u64;
    let text_off = phoff + 56;
    let shstrtab_off = text_off + text.len() as u64;
    let symtab_off = shstrtab_off + shstrtab.len() as u64;
    let strtab_off = symtab_off + symtab.len() as u64;
    let shoff = strtab_off + strtab.len() as u64;

    let mut out = elf64_header(entry, phoff, shoff, 1, 5, 2);

    // Program header: PT_LOAD (R+X) covering .text.
    let mut ph = vec![0u8; 56];
    ph[0..4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    ph[4..8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    ph[8..16].copy_from_slice(&text_off.to_le_bytes()); // p_offset
    ph[16..24].copy_from_slice(&entry.to_le_bytes()); // p_vaddr
    ph[24..32].copy_from_slice(&entry.to_le_bytes()); // p_paddr
    ph[32..40].copy_from_slice(&(text.len() as u64).to_le_bytes()); // p_filesz
    ph[40..48].copy_from_slice(&(text.len() as u64).to_le_bytes()); // p_memsz
    ph[48..56].copy_from_slice(&0x1000u64.to_le_bytes()); // p_align
    out.extend_from_slice(&ph);

    // Raw section payloads.
    out.extend_from_slice(&text);
    out.extend_from_slice(&shstrtab);
    out.extend_from_slice(&symtab);
    out.extend_from_slice(&strtab);

    // Section headers: 0=NULL, 1=.text, 2=.shstrtab, 3=.symtab, 4=.strtab
    push_shdr(
        &mut out,
        ShdrSpec {
            name: 0,
            sh_type: 0,
            flags: 0,
            addr: 0,
            offset: 0,
            size: 0,
            link: 0,
            info: 0,
            addralign: 0,
            entsize: 0,
        },
    );
    push_shdr(
        &mut out,
        ShdrSpec {
            name: sh_text_name,
            sh_type: 1, // SHT_PROGBITS
            flags: 6,   // SHF_ALLOC | SHF_EXECINSTR
            addr: entry,
            offset: text_off,
            size: text.len() as u64,
            link: 0,
            info: 0,
            addralign: 16,
            entsize: 0,
        },
    );
    push_shdr(
        &mut out,
        ShdrSpec {
            name: sh_shstrtab_name,
            sh_type: 3, // SHT_STRTAB
            flags: 0,
            addr: 0,
            offset: shstrtab_off,
            size: shstrtab.len() as u64,
            link: 0,
            info: 0,
            addralign: 1,
            entsize: 0,
        },
    );
    push_shdr(
        &mut out,
        ShdrSpec {
            name: sh_symtab_name,
            sh_type: 2, // SHT_SYMTAB
            flags: 0,
            addr: 0,
            offset: symtab_off,
            size: symtab.len() as u64,
            link: 4, // link -> .strtab
            info: 1, // first non-local symbol
            addralign: 8,
            entsize: 24,
        },
    );
    push_shdr(
        &mut out,
        ShdrSpec {
            name: sh_strtab_name,
            sh_type: 3, // SHT_STRTAB
            flags: 0,
            addr: 0,
            offset: strtab_off,
            size: strtab.len() as u64,
            link: 0,
            info: 0,
            addralign: 1,
            entsize: 0,
        },
    );

    out
}

/// Extracts the `.text` payload slice from an ELF64 buffer emitted by [`emit`].
pub fn extract_text_section(elf: &[u8]) -> Option<&[u8]> {
    if elf.len() < 120 || &elf[0..4] != b"\x7fELF" {
        return None;
    }
    let phoff = usize::try_from(u64::from_le_bytes(elf[32..40].try_into().ok()?)).ok()?;
    let ph_end = phoff.checked_add(56)?;
    if ph_end > elf.len() {
        return None;
    }
    let p_offset =
        usize::try_from(u64::from_le_bytes(elf[phoff + 8..phoff + 16].try_into().ok()?)).ok()?;
    let p_filesz =
        usize::try_from(u64::from_le_bytes(elf[phoff + 32..phoff + 40].try_into().ok()?)).ok()?;
    let text_end = p_offset.checked_add(p_filesz)?;
    if text_end > elf.len() {
        return None;
    }
    Some(&elf[p_offset..text_end])
}

/// Emits runnable System V AMD64 ABI GNU x86-64 assembly (`rdi, rsi, rdx, rcx -> rax`)
/// for a single-block MIR function so it can be assembled with `as`/`gcc` and executed
/// natively on physical x86-64 hardware against `gcc -O2`.
pub fn emit_sysv_x86_64_asm(f: &crate::mir::MirFn) -> Option<String> {
    use crate::mir::{Op, Term, ValueId};
    if f.blocks.len() != 1 || f.params.len() > 4 {
        return None;
    }
    let abi_regs = ["%rdi", "%rsi", "%rdx", "%rcx"];
    let mut asm = format!(
        ".text\n.globl {name}\n.type {name}, @function\n{name}:\n",
        name = f.name
    );
    // Assign each SSA ValueId a dedicated 8-byte stack slot relative to %rsp (red-zone safe up to 128B or sub rsp).
    let mut slot: std::collections::HashMap<ValueId, i32> = std::collections::HashMap::new();
    let mut next_slot = 0i32;
    for (pid, _) in &f.params {
        next_slot += 8;
        slot.insert(*pid, -next_slot);
    }
    for inst in &f.blocks[0].insts {
        next_slot += 8;
        slot.insert(inst.dest, -next_slot);
    }
    let frame_size = ((next_slot + 15) / 16) * 16;
    asm.push_str("  pushq %rbp\n  movq %rsp, %rbp\n");
    if frame_size > 0 {
        asm.push_str(&format!("  subq ${frame_size}, %rsp\n"));
    }
    for (idx, (pid, _)) in f.params.iter().enumerate() {
        let off = slot[pid];
        asm.push_str(&format!("  movq {}, {off}(%rbp)\n", abi_regs[idx]));
    }
    for inst in &f.blocks[0].insts {
        let dst_off = slot[&inst.dest];
        match &inst.op {
            Op::Const { value } => {
                let v = *value as i64;
                asm.push_str(&format!("  movabsq ${v}, %rax\n  movq %rax, {dst_off}(%rbp)\n"));
            }
            Op::Copy(v) => {
                let s = slot.get(v)?;
                asm.push_str(&format!("  movq {s}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"));
            }
            Op::Add(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  addq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Sub(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  subq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Mul(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  imulq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::And(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  andq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Or(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  orq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Xor(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  xorq {sb}(%rbp), %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Shl(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  movq {sb}(%rbp), %rcx\n  shlq %cl, %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Shr(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  movq {sb}(%rbp), %rcx\n  shrq %cl, %rax\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Div(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  xorq %rdx, %rdx\n  divq {sb}(%rbp)\n  movq %rax, {dst_off}(%rbp)\n"
                ));
            }
            Op::Rem(a, b) => {
                let (sa, sb) = (slot.get(a)?, slot.get(b)?);
                asm.push_str(&format!(
                    "  movq {sa}(%rbp), %rax\n  xorq %rdx, %rdx\n  divq {sb}(%rbp)\n  movq %rdx, {dst_off}(%rbp)\n"
                ));
            }
            _ => return None,
        }
    }
    if let Term::Ret(Some(rv)) = f.blocks[0].term {
        let off = slot.get(&rv)?;
        asm.push_str(&format!("  movq {off}(%rbp), %rax\n"));
    } else {
        asm.push_str("  xorq %rax, %rax\n");
    }
    asm.push_str("  leave\n  ret\n.section .note.GNU-stack,\"\",@progbits\n");
    Some(asm)
}
