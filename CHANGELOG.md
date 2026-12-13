# Changelog

All notable changes to **Probare** are documented in this file.

## [1.0.0] — Probare v1

### Summary
Probare v1 delivers a focused, hermetic 12-crate pure-Rust (`#![forbid(unsafe_code)]`) formal verification and proof-carrying attestation pipeline for C programs:

```text
C -> probare-c-frontend / clang -> probare-llvm -> probare-smt -> Z3 + cvc5 -> probare-verdict -> probare-repro (ASan/UBSan) -> probare-evidence (.pch v2) -> probare-verify
```

### Included Components
- **Trusted Core (TCB)**: `probare-core` (canonical SHA-256 + 256-byte `LPCH` v2 codec), `probare-verdict` (unforgeable `ProvedToken(())` dual-solver consensus lattice), and `probare-verify` (air-gapped `< 2 MB` offline Ed25519 + SHA-256 `.pch` v2 verifier with fail-closed `--key` policy).
- **C / LLVM Verification Pipeline**: `probare-c-frontend`, `probare-ir` (`BigBv` bit-vectors, array memory, allocator/concurrency models, concrete evaluator), `probare-llvm` (textual SSA parser, `!dbg` source mapping, bounded natural-loop unroller, VC lowering), and `probare-smt` (canonical `QF_ABV` emission with two-pass DAG `let`-compression).
- **Dual-Solver Manifest & Driver**: `probare-driver` executing pinned `Z3` and `cvc5` binaries with hard timeouts, built-in `APPROVED_SOLVER_VERSIONS`, and `PROBARE_SOLVER_MANIFEST` binary SHA-256 pinning.
- **Empirical Reproducer Validation**: `probare-repro` counterexample extraction, standalone C reproducer synthesis, minimization, and live Clang ASan/UBSan oracle confirmation.
- **Evidence, Reporting & CLI**: `probare-evidence` (`.pch` v2 bundles), `probare-report` (JSON & SARIF 2.1.0), and `probare-cli` (`audit`, `verify-ll`).
- **Hermetic Packaging & Demo**: Multi-stage `Dockerfile` and `.github/workflows/ci.yml` pinned to Rust `1.85.0` and SHA-256-verified upstream `Z3 4.13.4` + `cvc5 1.4.2`, plus `< 60s` end-to-end `scripts/demo_v1.sh` and `scripts/run_conformance.sh`.
- **Public Disclosures**: Coordinated disclosure registry in `disclosures/ADVISORIES.md` and public Zephyr RTOS VirtIO regression harnesses + signed `.pch` v2 certificates in `targets/virtio/`.
