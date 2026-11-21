# Probare Verification Service-Level Agreement (SLA)

This document defines the operational, cryptographic, and exit-code contract guaranteed by **Probare v1.0** (`probare`, `probare-fuzz`, and `probare-verify`).

---

## 1. Deterministic Exit-Code Contract

All Probare binaries (`probare`, `probare-fuzz`, `probare-verify`) enforce the same stable POSIX exit-code ABI for CI/CD gates:

| Exit Code | Verdict | Meaning | Gate Action (`fail-on: refuted`) |
|---:|---|---|---|
| `0` | `PROVED` | Dual-solver consensus (`Z3` + `cvc5`) proved every safety obligation and loop unwinding check; `.pch` v2 verified. | Pass |
| `10` | `REFUTED` | Memory-safety or invariant violation **confirmed by concrete replay**, accompanied by minimized witness, standalone C reproducer (`exploit.c`), and signed `.pch` v2 certificate. | Block PR / Fail |
| `11` | `UNKNOWN` | Unproved path (`bound_insufficient`, solver timeout, external FFI call, single-solver mode, or unconfirmed `possible_violation`). | Pass (`fail-on: refuted`) / Block (`fail-on: unknown`) |
| `20` | `ERROR` | Malformed target, compiler error, missing tool, or failed `.pch` cryptographic signature/SHA-256 verification. | Block PR / Fail |
| `64` | `USAGE` | Invalid CLI arguments or configuration (`k < 1`, `time < 60`, empty solver list). | Block PR / Fail |

---

## 2. Soundness & Zero-Noise Guarantees

1. **Zero Unconfirmed Bug Reports (`Exit 10` Precision = 100%)**:
   `probare` and `probare-fuzz` will never exit `10` unless concrete Logic-IR evaluation (`probare_ir::eval`) and/or native ASan/UBSan harness execution deterministically reproduces the fault. Every `REFUTED` triage finding ships with a standalone `exploit.c` that compiles cleanly under `gcc`/`clang`.
2. **Zero Single-Solver `PROVED` Forgery**:
   No code path outside `probare_verdict::combine_dual_solver` can construct `ProvedToken`. Single-solver queries never exit `0`.
3. **Cryptographic Tamper Rejection (`probare-verify`)**:
   Flipping any single bit in the 256-byte `LPCH` v2 header or any attached `tar.gz` payload (`exploit.c`, `results.json`, `target.ll`, `smt_trace.smt2`) causes `probare-verify` to output `✗ FAILED` and exit `20`.

---

## 3. Resource & Latency Envelopes

| Component | Target Envelope | Enforcement Mechanism |
|---|---|---|
| `probare-verify` | `< 10 ms` wall time, `< 2 MB` stripped binary | Pure Rust `probare-core` + Ed25519 + SHA-256; zero solver or network I/O |
| `probare-fuzz map` | $\Theta(|V| + |E|)$ memory (`< 256 MB` RSS), capped at `1,000` unrolled blocks | Linear-space Tseitin CFG/SSA encoding (`block_lower.rs`), per-query solver timeout (`10s`) |
| `probare-fuzz seeds` | `<= 30s` per `UNKNOWN` block, `512 MB` Z3 cap | Z3 `-memory:512` + async timeout + fallback corpus seed |
| `probare-fuzz triage` | `<= 1,000` concrete `eval` steps per crash | Bounded reverse byte-zeroing and tail truncation; `RLIMIT_CORE = 0` |
| Host Memory Safety | Configurable via `--ram <GB>` / `probare.toml` | Automatic `map_parallel` scaling (`ram_budget >= map_parallel * smt_memory_limit`) + cgroup-v2 wrapper `scripts/run_probare_fuzz_safe.sh` |
