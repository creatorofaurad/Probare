# Probare Vector B Architecture

## 1. Trust Tiers & Security Boundary

Probare Vector B partitions the entire workspace into three non-overlapping trust tiers so that soundness never relies on complex untrusted heuristics:

1. **Trusted Core (6 Crates)** — `probare-core`, `probare-ir`, `probare-smt`, `probare-verdict`, `probare-assume`, and the offline proof checkers in `probare-verify`.
   - Enforces `#![forbid(unsafe_code)]`.
   - Zero external solver or network dependencies.
   - Deterministic ordered maps (`BTreeMap` / `BTreeSet`) for byte-reproducible hashes and SMT emission.
   - Single canonical SHA-256 implementation (`probare_core::sha256` / `probare_core::Sha256`) with length-framed hashing (`update_framed`).
2. **Untrusted Pipeline** — Frontends (`probare-c-frontend`, `probare-rust-frontend`, `probare-sv-frontend`), autoformalizer (`probare-autoform`), invariant engines (`probare-houdini`, `probare-pdr`), ISA tables (`probare-isa`), code generator (`probare-codegen`), refinement composer (`probare-refine`), kernel orchestrator (`probare-kernel`), LLVM path (`probare-llvm`), Pantheon driver (`probare-solver`, `probare-driver`), fuzzer (`probare-fuzz`), and CLI (`probare-cli`).
   - Bugs in the untrusted pipeline cannot forge a valid proof: every verification claim emits checkable SMT-LIB2 obligations, concrete counterexample models, or hash-chained refinement commitments checked by the verifier.
3. **Standalone Air-Gapped Verifier** — `probare-verify` (`~620 KB` release binary, `< 2 MB` budget, `< 10 ms` runtime).
   - Validates Ed25519 `.pch` signatures, SHA-256 payload digests, refinement chains, ISA encoding/CFG bounds, and policy obligation accounting with zero solver invocations.

---

## 2. End-to-End Data Flow

```text
Source (.c / .rs / .sv)  +  policy.toml
        │
        ▼
┌──────────────────────────────────────────────────────────┐
│ Language Frontends (probare-c / rust / sv-frontend)      │
│   Lexer -> Preproc/Macro -> Parser -> Type/Borrow -> IR  │
└───────────────────────────┬──────────────────────────────┘
                            │
        ┌───────────────────┴───────────────────┐
        ▼                                       ▼
┌──────────────────────────────┐  ┌──────────────────────────────┐
│ Verification Path            │  │ Verified Compilation Path    │
│ probare-autoform (26 VCs+SER)│  │ probare-codegen (SSA MIR)    │
│ probare-houdini / probare-pdr│  │ 10 Opt Passes -> PassProofs  │
│ probare-llvm (CEGAR-interp)  │  │ Isel -> Regalloc -> Sched    │
│ probare-kernel (Module DAG)  │  │ ELF64 Machine Code Emission  │
│ probare-solver (5-Pantheon)  │  │ probare-refine (Hash Chain)  │
└──────────────┬───────────────┘  └──────────────┬───────────────┘
               └────────────────┬────────────────┘
                                ▼
               ┌─────────────────────────────────┐
               │ probare-evidence (.pch v3 512B) │
               └────────────────┬────────────────┘
                                ▼
               ┌─────────────────────────────────┐
               │ probare-verify (Air-Gapped TCB) │
               └─────────────────────────────────┘
```

---

## 3. Crate Dependency Graph

Dependency edges strictly point **inward** toward `probare-core` and `probare-ir`:

- `probare-core` <- (no workspace deps, zero external deps)
- `probare-ir` <- `probare-core`
- `probare-c-frontend`, `probare-rust-frontend`, `probare-sv-frontend` <- `probare-core`, `probare-ir`
- `probare-autoform` <- `probare-core`, `probare-ir`
- `probare-houdini`, `probare-pdr` <- `probare-core`, `probare-ir`, `probare-smt`
- `probare-isa` <- `probare-core`, `probare-ir`
- `probare-codegen` <- `probare-core`, `probare-ir`, `probare-isa`
- `probare-refine` <- `probare-core`, `probare-codegen`
- `probare-kernel` <- `probare-core`, `probare-c-frontend`, `probare-llvm`, `probare-autoform`, `probare-evidence`
- `probare-verify` <- `probare-core` (standalone verifier stays minimal and solver-free)
- `probare-cli` <- orchestrates all frontends, codegen, refinement, kernel, ISA, and verification crates.

---

## 4. Architectural Subsystems

### 4.1 Frontends
- **C11/C17 (`probare-c-frontend`)**: Full preprocessor, trigraph/digraph handling, scope-aware recursive-descent/Pratt parser, Clang `-O0`-parity LLVM IR lowerer.
- **Rust 2021 (`probare-rust-frontend`)**: In-crate UAX #31 Unicode XID tables, lifetime/borrow/move analysis, declarative macro engine, exhaustive unsafe flagging (every raw pointer deref, extern call, mutable static, union read, or inline asm produces an explicit `ObligationKind`).
- **SystemVerilog-2017 (`probare-sv-frontend`)**: 4-state `Nybble::{Zero, One, X, Z}` representation, synchronous `always_ff` clock-edge lowering, bounded SVA unrolling, and `case (state)` FSM extraction.

### 4.2 Intermediate Representations & SMT Bridge
- `probare-ir` provides strongly typed bitvectors, arbitrary-width `BigBv`, `MemoryState` load/store traces, `AllocatorState` temporal safety tracking, `ObligationKind` taxonomy, and Linux kernel models (`page_table`, `slab`, `vmalloc`, `ordering`, `rcu`, `percpu`, `locks`, `irq`).
- `probare-smt` serializes formulas into canonical `QF_ABV` / `QF_LIA` / `QF_NIA` / `HORN` scripts.

### 4.3 Unbounded Verification & CEGAR
- **H-Houdini (`probare-houdini`)**: Hierarchical module decomposition + greatest-fixpoint candidate pruning + inductive invariant composition.
- **IC3/PDR (`probare-pdr`)**: Frame-based property-directed reachability with lazy initial-state predecessor blocking, polynomial template synthesis, linear/lexicographic ranking functions, and CHC emission.
- **Interpolation CEGAR (`probare-llvm::cegar_interp`)**: Extracts Craig interpolants on spurious counterexamples to strengthen invariants, falling back cleanly to unwind-bound increments when interpolation is unavailable.

### 4.4 Codegen, ISA Semantics, and Refinement
- `probare-isa` anchors all machine-level reasoning to immutable `const` `SemanticsRow` tables and an exact Intel SDM x86-64 RFLAGS engine.
- `probare-codegen` maintains strict SSA in MIR, never eliminates side-effecting ops, lowers every MIR op to target mnemonics, performs linear-scan + Chaitin-Briggs graph coloring with explicit spill/fill insertion, schedules over the RAW/WAR/WAW DAG, and emits valid ELF64 binaries.
- `probare-refine` links every pass with a SHA-256 hash chain `acc_{i+1} = sha256(acc_i || sha256(query_i))`.

### 4.5 Whole-Kernel Scaling
- `probare-kernel` avoids host recursion via explicit workstacks during tree extraction, assigns one translation unit per `.c` file, runs per-module verification across `std::thread::scope` workers, and keys cached verdicts on `(sha256(fn_src), sha256(policy), solver_version)`.

---

## 5. System-Wide Invariants

1. **SSA & Side-Effect Preservation**: Every MIR `ValueId` is defined once; `Store`, `Free`, `Alloc`, and `Call` are never removed by DCE, CSE, LICM, or GVN.
2. **No Silent Obligation Drops**: `probare-verify::policy_check` rejects any bundle where `generated != discharged`.
3. **Every Unsafe Construct Generates an Obligation**: Rust `unsafe` blocks, raw pointer dereferences, and kernel primitives always emit explicit verification conditions.
4. **No Unverified Binary Emission**: `probare synthesize` refuses to write `out.elf` if `probare_refine::verify_chain` returns `false`.
5. **Cryptographic `.pch` v3 Sealing**: Every 512-byte `.pch` v3 header binds `refinement_chain_hash`, `isa_semantics_version`, `policy_toml_hash`, `kernel_module_dag_hash`, and `incremental_metadata_hash`.
