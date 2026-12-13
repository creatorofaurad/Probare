# Trusted Computing Base (Probare v1)

A `PROVED` result (exit code `0`) or an offline-verified `.pch` v2 certificate is only as trustworthy as the components listed below.

## 1. Trusted Core Crates (TCB)

All workspace crates enforce `#![forbid(unsafe_code)]`. Within the 12-crate workspace, soundness-critical invariants are isolated to three minimal TCB crates:

- **`probare-core`**: Zero workspace dependencies; canonical SHA-256 implementation and 256-byte `PchHeaderV2` binary codec.
- **`probare-verdict`**: Sole owner of private `ProvedToken(())`; enforces dual-solver consensus (`combine_dual_solver`) and conservative aggregation (`aggregate`).
- **`probare-verify`**: Air-gapped, solver-free offline verifier (`< 2 MB`, `< 10 ms`) validating Ed25519 signatures and `tar.gz` artifact SHA-256 digests with a fail-closed `--key` requirement.

## 2. External Verification Assumptions & Mitigations

Because verification executes on C/LLVM inputs via external SMT solvers, the runtime trust boundary also includes the LLVM IR front-end (`clang` / `probare-c-frontend`), `probare-llvm`, `probare-smt`, and the solver pair (`Z3` + `cvc5`). Probare mitigates risks at every layer:

- **Dual-Solver Consensus**: Both `Z3` and `cvc5` must independently return `unsat` under approved versions (`crates/probare-driver/src/manifest.rs` or `PROBARE_SOLVER_MANIFEST` with optional executable SHA-256 pinning).
- **Mandatory Concrete Replay**: Every `REFUTED` verdict requires concrete Logic-IR replay (`probare-ir::eval`) and, in `probare audit`, live native confirmation via Clang AddressSanitizer / UndefinedBehaviorSanitizer (`probare-repro`).
- **Loop Completeness Check**: Bounded loop unwinding never silently truncates execution; reaching bound `K + 1` emits an `Unwind` obligation that forces `UNKNOWN` (`bound_insufficient`) unless both solvers prove the loop terminates within `K`.
- **Conformance Regression Gate**: `conformance-c/cases/` tests known-buggy, known-safe, unknown, and unsupported C/LLVM cases against real `Z3` + `cvc5` solvers on every CI run.

## 3. Explicitly Not Covered

Probare v1 does not verify machine-code lowering below LLVM IR, hardware/CPU microarchitecture, floating-point arithmetic, inline assembly, or unmodeled external FFI calls.
