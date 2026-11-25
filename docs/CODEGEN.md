# Verified Code Generation (`probare-codegen`)

`probare-codegen` compiles SSA mid-level IR (MIR) to x86-64 ELF64 executables while generating a cryptographic translation-validation proof obligation for every optimization pass.

---

## 1. Pipeline Stages

```text
Mir (SSA)
  ├──> optimize_all()   [10 passes -> Vec<PassProof>]
  ├──> isel::select()   [24 MIR Ops -> MachineInst + Peephole]
  ├──> regalloc::allocate() [Linear-Scan Intervals + Chaitin-Briggs Coloring + Spill/Fill]
  ├──> schedule::schedule() [RAW/WAR/WAW DAG List Scheduler + Port Balance]
  └──> elf::emit()      [Real x86-64 Machine Bytes + ELF64 Headers & .symtab]
```

---

## 2. SSA Mid-Level IR (`mir.rs`)

- **Strict SSA**: Every `ValueId` is defined by at most one `Inst` across a `MirFn`; `MirFn::fresh()` generates monotonically increasing SSA IDs.
- **Type System (`MirTy`)**: `I8`, `I16`, `I32`, `I64`, `I128`, `F32`, `F64`, `Ptr`, `Vector(n, elem)`, `Struct(fields)`.
- **Explicit Memory & Side Effects**: 24 three-address operations (`Load`, `Store`, arithmetic/bitwise, `Cmp`, `Select`, `Phi`, `Call`, `Alloc`, `Free`, `GEP`, `Cast`, `VectorOp`, `Const`, `Copy`). `Op::side_effect()` guards `Store`, `Free`, `Call`, and `Alloc` from elimination.
- **SMT Encoding & Interpreter**: `encode_smt(f)` lowers SSA instructions into `QF_ABV` bitvector assertions; `eval_mir_fn` executes MIR concretely for translation-equivalence testing across arbitrary inputs.

---

## 3. Ten Refinement-Carrying Optimization Passes (`optimize.rs`)

Every pass has signature `fn(&Mir) -> (Mir, PassProof)` and emits a well-formed `QF_ABV` SMT-LIB2 refinement query hashed with `probare_core::sha256`:

1. **`const_prop`**: Folds constant arithmetic, bitwise, shift, and copy operations.
2. **`dce`**: Fixed-point backward liveness across all basic blocks; sweeps unreachable pure instructions while strictly retaining side effects.
3. **`cse`**: Per-block common subexpression elimination with operand and terminator rewriting.
4. **`licm`**: Detects loop blocks with self-backedges and hoists pure loop-invariant instructions into the function preheader.
5. **`strength_reduce`**: Replaces power-of-2 `Mul`, `Div`, and `Rem` with `Shl`, `Shr`, and `And`, materializing fresh SSA `Op::Const` shift/mask operands.
6. **`copy_prop`**: Resolves transitive `Op::Copy` chains and rewrites all instruction and terminator uses.
7. **`inline`**: Splices single-block non-recursive callees (`<= 10` instructions) with fresh SSA value remapping and parameter substitution.
8. **`vectorize`**: Detects independent 4-lane homogeneous elementwise arithmetic and lowers to `Op::VectorOp`.
9. **`dead_store_elim` (`dse`)**: Eliminates stores provably overwritten at the same address prior to any intervening `Load` or `Call`.
10. **`gvn`**: Global value numbering with commutative canonicalization (`Add`, `Mul`, `And`, `Or`, `Xor`).

---

## 4. Instruction Selection, Register Allocation & Scheduling

- **Instruction Selection (`isel.rs`)**: Covers all 24 `Op` variants plus block terminators (`Ret`, `Br`, `CondBr`, `Unreachable`), followed by a semantics-preserving peephole pass (`MOV r, r` elimination, `ADD r, 0 -> MOV`).
- **Register Allocation (`regalloc.rs`)**:
  1. Computes exact linear-scan live intervals `[first_point, last_point]` across flattened program points.
  2. Builds a deterministic `BTreeMap` interval-overlap interference graph.
  3. Runs Chaitin-Briggs simplify/select for `K_REGS = 14` usable x86-64 GPRs (`r0..r13`).
  4. Inserts explicit reload (`MOV r13, [spill_v]`) and store (`MOV [spill_v], r12`) instructions around spilled operands and definitions.
- **List Scheduling (`schedule.rs`)**: Builds the full RAW, WAR, WAW, memory, and control-barrier dependency DAG and schedules ready instructions by critical-path fanout with execution-port balancing.

---

## 5. ELF64 Binary Emission (`elf.rs`)

`elf::emit` encodes scheduled instructions into real x86-64 machine bytes (`REX.W` + opcodes `0x01`, `0x29`, `0x21`, `0x09`, `0x31`, `0x39`, `0x0F 0xAF`, `0xD3`, `0x8D`, `0x89`, `0xB8+rd`, `0xE8`, `0xE9`, `0xC3`, `0x0F 0x0B`, `0x90`) that decode cleanly through `probare_isa::x86::X86_64Semantics`.

Emitted ELF64 structure:
- 64-byte `Elf64_Ehdr` (`\x7fELF`, `ELFCLASS64`, `ELFDATA2LSB`, `ET_EXEC`, `EM_X86_64`, entry `0x401000`).
- 56-byte `PT_LOAD` (`PF_R | PF_X`) program header mapping `.text`.
- Sections: `NULL`, `.text`, `.shstrtab`, `.symtab` (one `STT_FUNC` entry per function), `.strtab`.

---

## 6. Acceptance Gate & Measured Native Parity (`diligence_codegen_live`)

- **Live Dual-Solver Translation Validation**: All 10 optimization passes emit bit-exact `QF_ABV` `(define-fun)` SSA queries discharged as **`UNSAT` by BOTH live Z3 and live Bitwuzla** (`0.42s` total); an injected 1-op bug is caught as **`SAT`** by both solvers.
- **Concrete MIR Equivalence**: 50 MIR functions × 20 inputs (1,000 checks) match bit-for-bit across all 10 passes.
- **Native x86-64 Execution Parity vs `gcc -O2`**: `elf::emit_sysv_x86_64_asm` emits runnable System V AMD64 GNU assembly linked and executed on physical host x86-64 hardware — **1,000/1,000 bit-exact parity** vs `gcc -O2`. Measured 1,000,000-iteration wall time: `8.75 ms` (stack-slot emitter) vs `2.43 ms` (`gcc -O2`, ratio **`3.60x`**); closing to `<= 1.5x` via a register-allocated native backend is the v2.1 codegen milestone.
- **End-to-End Refinement Chain**: Verifies in `< 2 ms` (`< 100 ms` budget).
