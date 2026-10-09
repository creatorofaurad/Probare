# Probare System Architecture & Technology Stack

**Probare** is a verification-aware compiler and formal methods framework designed to translate software specifications into machine-checkable correctness guarantees.

---

## 1. Programming Languages & Tier Allocation

| Language | Role in Probare | Tier / Priority |
| :--- | :--- | :--- |
| **Rust** | Compiler frontend, typed intermediate representations (IR), safe AST transformations, and verification-engine orchestration. | **Core Frontend / Verification Engine** |
| **Zig** | High-performance CLI, zero-heap memory arenas, SIMD-accelerated execution kernels, and native build integration. | **Core Runtime & Systems Engine** |
| **Lean 4** | Machine-checked mathematical proofs, inductive invariant certificates, and formalization of Probare's metatheory. | **Core Formal Proof Kernel** |
| **SMT-LIB 2** | Standard interchange format for communicating constraints to automated theorem provers. | **Core Solver Interface** |
| **Python (`uv`)** | Automated experiment harness, benchmark differential testing, and regression analysis. | **Core Research & Test Automation** |
| **C / C++** | LLVM C/C++ API bindings and direct foreign-function interfaces (FFI). | **As Needed (Interop)** |
| **OCaml** | Native Why3 programmatic API bindings. | **Conditional** |
| **WebAssembly** | Sandboxed execution and portable proof inspection target. | **Phase II Target** |
| **JS / TS** | Language Server Protocol (LSP) client extensions, web diagnostics, and SARIF visualization. | **Phase II Tooling** |

---

## 2. Parsing & Compiler Infrastructure

- **`chumsky`:** Expressive, type-safe parser combinator framework in Rust with zero-cost error recovery.
- **`Tree-sitter`:** Concrete syntax tree (CST) generator for real-time IDE diagnostics, incremental re-parsing, and LSP tooling.
- **`Inkwell` / `LLVM`:** Industrial-grade SSA intermediate representation, target-specific optimization passes, and native machine code generation.
- **`Cranelift`:** Ultra-fast debug-mode and JIT code generation backend.
- **`Salsa`:** Demand-driven incremental computation engine for sub-millisecond IDE query response times.
- **`Zig Standard Library`:** Cache-aligned arena allocators, direct OS syscall wrappers, and zero-overhead memory streaming.

---

## 3. Formal Verification & Automated Reasoning

```
                            ┌────────────────────────────────────────┐
                            │      Probare Typed Specification IR     │
                            └───────────────────┬────────────────────┘
                                                │
                                                ▼
                            ┌────────────────────────────────────────┐
                            │        Why3 Verification Task          │
                            │             Orchestrator               │
                            └───────┬────────────────────────┬───────┘
                                    │                        │
                 ┌──────────────────┴────────┐      ┌────────┴──────────────────┐
                 ▼                           ▼      ▼                           ▼
        ┌─────────────────┐        ┌──────────────────┐               ┌──────────────────┐
        │  Z3 SMT Solver  │        │  cvc5 SMT Solver │               │  Lean 4 Kernel   │
        │ (DPLL(T) Logic) │        │ (Theories & QF)  │               │ (Proof Checking) │
        └─────────────────┘        └──────────────────┘               └──────────────────┘
                 │                           │                                  │
                 └──────────────────┬────────┘                                  │
                                    ▼                                           ▼
                            ┌────────────────┐                        ┌──────────────────┐
                            │ Counterexample │                        │ Machine-Checked  │
                            │   Extraction   │                        │ Proof Cert (.lean│
                            └────────────────┘                        └──────────────────┘
```

- **`Z3` & `cvc5`:** Automated First-Order Logic (FOL) decision procedures for bit-vectors, linear integer arithmetic (LIA), arrays, and uninterpreted functions.
- **`Why3`:** Intermediate verification condition generator (VCG) and multi-prover task dispatcher.
- **`Lean 4`:** Inductive theorem prover generating independent, machine-checkable proof certificates.

---

## 4. Verification Baselines & Differential Oracles

To validate correctness and avoid reinventing established techniques, Probare benchmarks against:
- **`Verus`:** Automated deductive verification baseline for Rust contracts.
- **`Kani`:** Bounded model checker for Rust panics and safety invariants.
- **`Frama-C / WP`:** ACSL deductive verification baseline for C codebases.
- **`CBMC`:** Bounded model checking for C/C++ memory invariants.
- **`Alive2`:** Formal validation of LLVM IR optimization soundness.
- **`SeaHorn`:** Horn-clause-based verification platform for LLVM.

---

## 5. Testing, Fuzzing & Quality Invariants

- **Differential & Metamorphic Fuzzing:** Continuous comparison against Z3 and cvc5 across mutated ASTs.
- **Property-Based Testing:** `proptest` (Rust) and `Hypothesis` (Python).
- **Sanitizers & Dynamic Analysis:** `Miri` (Rust UB detection), `ASan`, `UBSan`, and `Valgrind`.
- **Coverage-Guided Fuzzing:** `libFuzzer` and `AFL++` for parser and solver deserialization endpoints.
- **Test Runner:** `cargo-nextest` and `zig test`.

---

## 6. Build Systems, Data Formats & Reproducibility

- **Build Orchestration:** `Cargo` (Rust workspace) + `Zig Build System` (C/C++ toolchain and native runtime).
- **Python Management:** `uv` for deterministic, sub-second virtual environments.
- **Diagnostics & Data Formats:**
  - `SMT-LIB 2` for standardized solver query logs.
  - `SARIF` (Static Analysis Results Interchange Format) for CI/CD diagnostics.
  - `JSON Lines` for streaming verification batch workloads.
- **Reproducibility Invariant:** Pinned compiler versions (`rust-toolchain.toml`, `zig` version locks), hermetic build metadata, and cryptographic proof artifact retention.
