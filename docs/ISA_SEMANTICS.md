# Formal ISA Semantics (`probare-isa`)

`probare-isa` provides deterministic, zero-dependency, table-driven instruction semantics for three 64-bit hardware architectures behind the TCB `probare_core::IsaSemantics` trait.

---

## 1. Table-Driven Row Schema

Every architectural instruction is specified as an immutable `const SemanticsRow` stored in `.rodata` (zero heap allocation):

```rust
pub struct SemanticsRow {
    pub mnemonic: &'static str,
    pub pre: &'static str,                // SMT-LIB2 precondition template
    pub post: &'static str,               // SMT-LIB2 transition postcondition
    pub alu: Option<AluOp>,               // Concrete generic evaluator hook
    pub mem: MemoryEffect,                // None | Load | Store | Atomic
    pub side: SideEffect,                 // None | Flags | CsrWrite | Serializing | Fence
    pub flags_modified: &'static [&'static str],
}
```

One generic concrete evaluator (`eval_alu`) and four generic TCB bridge functions (`table_spec_sha256`, `row_pre_condition`, `row_post_condition`, `row_core_memory_effect`, `row_core_side_effects`) interpret all three tables uniformly. Adding an instruction requires adding a single declarative row.

### Total Evaluator vs. SMT Obligations
- `eval_alu(op, a, b, width)` is total over all 64-bit inputs (division/remainder by zero yields `0` during concrete cross-checks) while the row's SMT precondition/postcondition explicitly carries the `DivZero` and alignment obligations.
- `table_spec_sha256` hashes every field of every row using length-framed `probare_core::Sha256`, pinning the exact ISA specification into `.pch` v3 certificates.

---

## 2. RISC-V 64GC (`crates/probare-isa/src/riscv/`)

### Architectural State (`RiscVState`)
- 32 x 64-bit GPRs (`x[0..32]`, with **`x0` hardwired to `0`** — `set_gpr(0, _)` is a strict no-op).
- 32 single/double FPRs (`f`, `fd`), `pc` initialized to `0x8000_0000`.
- Full privileged/user CSR map (`mstatus`, `mie`, `mip`, `mtvec`, `mepc`, `mcause`, `satp`, `sstatus`, `stvec`, `sepc`, `scause`, `fcsr`, `cycle`, `instret`).
- Little-endian byte-addressed memory (`load_le` / `store_le`).

### Instruction Coverage (`RV_ROWS`: 220+ rows)
- **RV64I + Zicsr + Zifencei + Privileged + Pseudos**: 90+ rows (`ADD`/`SUB`/`SLL`/`SRL`/`SRA`, `*W` 32-bit sign-extending ops, `LB`..`LD`, `SB`..`SD`, branches, `JAL`/`JALR`, `FENCE`, `CSRRW`..`CSRRCI`, `ECALL`, `MRET`, `SFENCE.VMA`).
- **M Extension**: 13 rows (`MUL`, `MULH`, `MULHSU`, `MULHU`, `DIV`, `DIVU`, `REM`, `REMU`, `*W`).
- **A Extension**: 23 rows (`LR.W/D`, `SC.W/D`, `AMOSWAP`/`AMOADD`/`AMOXOR`/`AMOAND`/`AMOOR`/`AMOMIN`/`AMOMAX` 32/64-bit).
- **F & D Extensions**: 62 IEEE-754 single/double rows (`FADD`/`FSUB`/`FMUL`/`FDIV`/`FSQRT`/`FMADD`, comparisons, conversions, loads/stores).
- **C Extension**: 37 compressed 16-bit rows with `expand_compressed(m)` mapping each `C.*` mnemonic to its canonical expanded base row.
- **Decoder**: `RiscV64Semantics::decode` decodes both 16-bit compressed (`bits[1:0] != 0b11`) and 32-bit RV64GC machine words.

---

## 3. x86-64 + SSE4.2 / AVX / AVX-512 (`crates/probare-isa/src/x86/`)

### Architectural State (`X86State`)
- 16 x 64-bit GPRs (`rax..r15`), 16 x 128-bit `XMM`, 32 x 512-bit `ZMM` (`u512([u64; 8])` — pure Rust, zero unsafe), 8 x 64-bit `MMX`.
- `rflags` initialized to `0x2` (reserved bit 1 always `1`), `rip`, segments, `CR0..CR4`, `DR0..DR7`, MSR map, byte-addressed memory.

### Normative Intel SDM Flags Engine (`crates/probare-isa/src/x86/instr.rs`)
Exact bit-level boolean formulas for `CF` (bit 0), `PF` (bit 2), `AF` (bit 4), `ZF` (bit 6), `SF` (bit 7), `OF` (bit 11):
- `parity(v)`: even population count of the low byte `(v as u8).count_ones() % 2 == 0`.
- `add_flags(a, b, width)`: unsigned carry (`CF`), signed overflow `((a ^ r) & (b ^ r) & sign_bit) != 0` (`OF`), low-nibble carry `((a & 0xF) + (b & 0xF)) > 0xF` (`AF`), `ZF`, `SF`, `PF`.
- `sub_flags(a, b, width)`: unsigned borrow (`CF`), signed overflow `((a ^ b) & (a ^ r) & sign_bit) != 0` (`OF`), nibble borrow (`AF`), `ZF`, `SF`, `PF`.
- `logic_flags(r, width)`: clears `CF = OF = 0`; updates `PF`, `ZF`, `SF` from `r`.
- `shl_flags` / `shr_flags`: exact last-bit-shifted-out `CF` and count==1 `OF`.
- `apply(rflags, f)`: updates the 6 status bits while strictly preserving unmodified bits (including reserved bit 1).

### Instruction Coverage (`X86_ROWS`: 336 rows)
- ALU & BMI1/BMI2 (56 rows), Load/Store/CMOV/SETcc (48 rows), Control Flow (30 rows), FPU/SSE/SSE4.2 (58 rows), AVX/AVX2/FMA (45 rows), AVX-512 EVEX & Opmasks (64 rows), System/Privileged/Barriers (35 rows).
- `X86_64Semantics::decode` decodes REX-prefixed 1-byte and 2-byte (`0x0F`) x86-64 encodings emitted by `probare-codegen::elf`.

---

## 4. ARMv9-A / AArch64 (`crates/probare-isa/src/arm/`)

### Architectural State (`ArmState`)
- 31 x 64-bit GPRs (`x0..x30`) + `sp`, 32 x 128-bit `V` SIMD registers, `pc`, `pstate` (NZCV in bits 31..28), `fpcr`, `fpscr`, EL1 system registers (`SCTLR`, `TTBR0`, `TTBR1`, `MAIR`, `TCR`, `VBAR_EL1`, `ELR_EL1`, `SPSR_EL1`), byte memory, and L1/L2/L3 cache maps.

### Instruction Coverage (`ARM_ROWS`: 190 rows)
- Data-processing register (52 rows; flag-setting `*S` instructions explicitly modify `["N","Z","C","V"]` while non-`S` variants leave `PSTATE` untouched), Immediate/Bitfield (12 rows), Load/Store/Pair/Exclusive/LSE Atomics (34 rows), Branches (14 rows), System/Barriers (`DMB`, `DSB`, `ISB`, `SVC`, `ERET`, `TLBI`, 18 rows), Floating-Point & NEON/SVE2 SIMD (60 rows).
- `ArmV9Semantics::decode` decodes canonical 32-bit AArch64 machine words.

---

## 5. Verification Harness & Cross-Check Gate

Each ISA module implements deterministic PRNG cross-checking (`verify_random_sequences(1000, seed)`):
- **RV64GC**: 1,000 random sequences (ALU, shifts, M-ext, `LD`/`SD`/`AMOSWAP`, `x0` writes) cross-checked between `step_concrete` and independent SMT bitvector row evaluation.
- **x86-64**: 1,000 random sequences across 8/16/32/64-bit widths + 512-bit ZMM lanes cross-checked against 128-bit widened arithmetic reference flag evaluation.
- **ARMv9-A**: 1,000 random sequences (GPR, PSTATE NZCV on `ADDS`/`SUBS`/`CMP`/`ANDS`, `LDR`/`STR`/`LDADD`, barriers) cross-checked against 128-bit reference semantics.
- **Boundary**: Microarchitectural timing and speculative buffers are modeled separately in `probare-autoform::sempat` (Spectre/Meltdown templates), not inside architectural ISA rows.
