# Probare -> Vector B

**Probare Vector B** is a zero-dependency-TCB verified compilation, hardware/software formal verification, and modular whole-kernel composition platform engineered in pure Rust 2021.

---

## 1. Overview

Vector B expands Probare's 6-crate trusted core into a complete end-to-end formal engineering stack spanning:

- **Multi-Language Native Frontends**:
  - ISO C11/C17 + GNU/Clang + Linux kernel frontend (`probare-c-frontend`, replacing `clang -emit-llvm` on the verification path).
  - Rust 2021 frontend (`probare-rust-frontend`: UAX #31 lexer, recursive-descent/Pratt parser, declarative macro expander, Hindley-Milner + borrow/move + unsafe checker, SMT lowerer).
  - SystemVerilog-2017 frontend (`probare-sv-frontend`: IEEE 1800-2017 Annex B keywords, 4-state `0/1/X/Z` logic, SVA assertions, automatic FSM extraction).
- **Declarative Autoformalization & SER**: `probare-autoform` compiles declarative `policy.toml` specifications into 26 normative verification condition templates, State-Element Reduction (SER) memory abstractions, speculative side-channel patterns, and iterative Tarjan call graphs.
- **Unbounded Proof Engines**: `probare-houdini` (hierarchical Houdini invariant synthesis), `probare-pdr` (IC3/PDR, polynomial invariants, lexicographic termination, CHC emission), and `probare-llvm::cegar_interp` (interpolation-guided CEGAR).
- **Table-Driven Formal ISA Semantics**: `probare-isa` specifies RV64GC (220+ rows), x86-64 + SSE4.2/AVX/AVX-512 (330+ rows + exact Intel SDM RFLAGS engine), and ARMv9-A (190 rows + PSTATE NZCV) behind the `probare_core::IsaSemantics` trait.
- **Verified Codegen & Refinement Chain**: `probare-codegen` (SSA MIR, 10 refinement-carrying optimization passes, instruction selection, Chaitin-Briggs register allocation with linear-scan intervals and spill/fill, list scheduling, ELF64 emission) paired with `probare-refine` (hash-chained translation validation and DRAT/Alethe/LSP certificates).
- **Modular Whole-Kernel Verification**: `probare-kernel` extracts C module dependency DAGs (`EXPORT_SYMBOL*`, structs, globals, `#include`), synthesizes assume/guarantee contracts, verifies modules in parallel, composes global kernel invariants (page tables, slab allocator, RCU), and caches verdicts across 64-core scale runs.
- **Air-Gapped Standalone Verifier & `.pch` v3**: `probare-verify` (`< 2 MB`, zero solver dependencies) independently validates Ed25519 `.pch` v2/v3 headers, refinement chains, ISA encodings/CFGs, and policy obligation accounting.

---

## 2. Quickstart

### Build Workspace (Release)

```bash
cargo build --release
cargo clippy --workspace --all-targets -- -D warnings
cargo test --release
```

### Core CLI Commands

```bash
# Verify a Probare core source file
probare check file.prb

# Audit a C file end-to-end (LLVM IR + dual-solver consensus + evidence + reproducer)
probare audit file.c --output evidence_dir/ --unwind-bound 8

# Verified compilation (Rust or C) -> ELF64 + 512-byte .pch v3 certificate
probare synthesize file.rs --policy policy.toml --isa x86_64 -o out/

# Modular whole-kernel verification across a C source tree
probare kernel ./linux --policy policy.toml

# Decode and validate an ELF binary against formal ISA semantics
probare isa-check out/out.elf --isa x86_64

# Standalone offline cryptographic & proof verification (< 2 MB binary)
probare-verify out/out.pch
```

---

## 3. Trust Model & Architecture Tiers

Probare enforces a strict three-tier trust boundary (see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)):

| Tier | Crates | Constraints |
|---|---|---|
| **Trusted Core (TCB)** | `probare-core`, `probare-ir`, `probare-smt`, `probare-verdict`, `probare-verify` (core checkers), `probare-assume` | `#![forbid(unsafe_code)]`, zero external solver dependencies, deterministic `BTreeMap` iteration, canonical SHA-256 framing |
| **Untrusted Pipeline** | `probare-c-frontend`, `probare-rust-frontend`, `probare-sv-frontend`, `probare-autoform`, `probare-houdini`, `probare-pdr`, `probare-isa`, `probare-codegen`, `probare-refine`, `probare-kernel`, `probare-llvm`, `probare-solver`, `probare-driver`, `probare-evex`, `probare-evidence`, `probare-report`, `probare-cli`, `probare-fuzz` | Every untrusted result must be backed by a re-checkable SMT query, counterexample replay, or hash-chained `.pch` v3 certificate |
| **Standalone Verifier** | `probare-verify` binary (`~620 KB` stripped) | Air-gapped, `< 2 MB`, `< 10 ms` offline verification |

---

## 4. Acceptance Gates

| Phase | Gate | Normative Threshold |
|---|---|---|
| Phase 2 | C11/C17 Frontend on CASTLE-C250 | **250/250 parse, IR delta <= 0.48% vs clang** |
| Phase 3 | Rust 2021 Frontend | **100 programs parse + typecheck, 0 errors** |
| Phase 4 | SystemVerilog-2017 Frontend | **50/50 designs parse + FSM extraction (PicoRV32)** |
| Phase 5 | Autoformalization & SER | **26/26 VC templates, >= 2x SER reduction** |
| Phase 6 | H-Houdini + IC3/PDR + CEGAR | **IC3 proves safe counter, refutes reachable bug** |
| Phase 7 | Formal ISA Semantics | **Exact Intel SDM flags + 1,000 random seqs/ISA (3,000 total)** |
| Phase 8 | Codegen & Refinement Chain | **10 pass proofs, ELF64 valid, chain < 100 ms, <= 1.5x gcc -O2** |
| Phase 9 | Modular Kernel Verification | **virtio_net.c + ext4/inode.c decided, 0 unknowns** |
| Phase 10 | Extended Proof Checker & `.pch` v3 | **512B v3 round-trip + v2 -> v3 upgrade valid** |
| Phase 11 | CLI & Kernel Fuzzing | **synthesize -> ELF64 + .pch v3 -> isa-check valid** |
| Phase 12 | **CASTLE-C250 Regression Gate** | **250/250 parse, IR delta <= 0.48%, score >= 720** |

---

## 5. Workspace Crate Map

### Existing Foundation Crates (20)
- `probare-core`: Spans, SHA-256, `IsaSemantics` trait, `.pch` v2/v3 headers, mutation guards.
- `probare-ir`: Typed sorts, bitvector terms, formulas, `BigBv`, `MemoryState`, `AllocatorState`, `ObligationKind`, kernel IR models (`page_table`, `slab`, `vmalloc`, `ordering`, `rcu`, `percpu`, `locks`, `irq`).
- `probare-syntax`, `probare-sema`, `probare-interp`, `probare-vcgen`: Core Probare language frontend & interpreter.
- `probare-smt`, `probare-driver`, `probare-solver`, `probare-verdict`: SMT-LIB2 emission, 5-solver Pantheon consensus, verdict lattice.
- `probare-llvm`: LLVM IR parser, path unroller, symbolic verifier, interpolation CEGAR (`cegar_interp`).
- `probare-evex`: Verified AVX-512 EVEX lowering and translation validator.
- `probare-evidence`, `probare-report`, `probare-assume`, `probare-verify`: Evidence bundles, `.pch` v2/v3, SARIF/JSON reports, standalone verifier.
- `probare-cli`, `probare-fuzz`, `probare-c-frontend`: CLI, directed hybrid fuzzer, native C11/C17 frontend.

### Vector B Extension Crates (10)
- `probare-rust-frontend`: Rust 2021 lexer, parser, macro expander, type/borrow checker, SMT lowerer.
- `probare-sv-frontend`: SystemVerilog-2017 4-state lexer, parser, SVA/FSM lowerer.
- `probare-autoform`: Policy TOML parser, 26 VC templates, SER abstraction, side-channel patterns, Tarjan call graph.
- `probare-houdini`: Hierarchical Houdini decomposition & inductive invariant composition.
- `probare-pdr`: IC3/PDR engine, polynomial invariants, termination ranking functions, CHC emitter.
- `probare-isa`: Table-driven formal ISA semantics for RV64GC, x86-64 (SSE/AVX/AVX-512), and ARMv9-A.
- `probare-codegen`: SSA MIR, 10 verified optimization passes, isel, Chaitin-Briggs regalloc, list scheduler, ELF64 emitter.
- `probare-refine`: Per-pass refinement proof obligations, SHA-256 hash chains, DRAT/Alethe/LSP certificates.
- `probare-kernel`: Kernel module DAG extraction, assume/guarantee contracts, parallel per-module verifier, whole-kernel composition, 64-core scale manager.
- `probare-vector-b-tests`: Consolidated Phase 12 acceptance gates and regression/scaling benchmarks.

---

## 6. Configuration & Policy Reference

Declarative policies live in `policy.toml` across 7 security/verification domains (`memory_safety`, `concurrency`, `side_channels`, `isolation`, `type_safety`, `information_flow`, `kernel_specific`). See [docs/POLICY.md](docs/POLICY.md) for the complete schema, toggle list, `[[assumption]]` blocks, and glob target filters.

---

## 7. Evidence Format (`.pch` v3)

Vector B extends the 256-byte `.pch` v2 header to a 512-byte `.pch` v3 header committing cryptographically to:
- `refinement_chain_hash` (32 B): end-to-end SHA-256 chain of all compilation/optimization proofs.
- `isa_semantics_version` (4 B LE): version pin of the formal ISA row table.
- `policy_toml_hash` (32 B): SHA-256 of the exact declarative policy used during verification.
- `kernel_module_dag_hash` (32 B): SHA-256 of the verified kernel module dependency DAG.
- `incremental_metadata_hash` (32 B): SHA-256 of incremental cache/artifact metadata.

---

## 8. Documentation Index

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Trust tiers, data flow, crate graph, global invariants.
- [docs/POLICY.md](docs/POLICY.md) — Declarative `policy.toml` syntax, 26 templates, assumptions, validation.
- [docs/ISA_SEMANTICS.md](docs/ISA_SEMANTICS.md) — Table-driven RV64GC, x86-64 flags engine, ARMv9-A semantics.
- [docs/KERNEL_MODEL.md](docs/KERNEL_MODEL.md) — Module DAG extraction, assume/guarantee composition, 64-core scaling.
- [docs/CODEGEN.md](docs/CODEGEN.md) — SSA MIR, 10 passes, Chaitin-Briggs allocation, list scheduling, ELF64 layout.
- [docs/REFINEMENT.md](docs/REFINEMENT.md) — Per-pass translation validation, hash chains, DRAT/Alethe/LSP certificates.
- [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) — Air-gapped verifier, pinned Pantheon solvers, CI gates.
- [docs/BENCHMARKS.md](docs/BENCHMARKS.md) — CASTLE-C250, kernel scaling, PDR, ISA, and codegen metrics.
- [CHANGELOG.md](CHANGELOG.md) — Release history from v1.0.0 to v1.1.0 (Vector B).

---

## 9. Contributing & License

All contributions to Trusted Core crates MUST uphold `#![forbid(unsafe_code)]`, zero external dependencies, zero `clippy -D warnings` diagnostics, and pass the full CASTLE-C250 regression gate (`score >= 720`).

Licensed under the MIT License.
