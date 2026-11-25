# Probare Vector B Benchmarks & Acceptance Gates

All benchmark targets below distinguish **normative CI gates** (hard assertions enforced in automated tests) from **engineering scaling targets** (reported metrics, never correctness assumptions).

---

## 1. CASTLE-C250 Regression & Parity Gate (Normative)

- **Corpus**: 250 real C vulnerability/safety programs (`targets/castle-meta/datasets/CASTLE-C250`).
- **Parse Gate**: `250 / 250` files parsed cleanly through native `probare-c-frontend` (zero clang dependency).
- **Structural IR Parity Gate**: Aggregate basic-block and instruction structural delta vs. `clang -O0 -S -emit-llvm` `<= 0.48%` (Phase 2 baseline verified within `< 0.5%`).
- **Scoring Regression Gate**: `score >= 720` (CASTLE baseline: `Score = 720`, `TP = 85`, `TN = 92`, `FP = 12`, `FN = 65`, `Proved = 36`).
- **Test Commands**:
  ```bash
  cargo test --release --test integration_c_frontend
  cargo test --release --test regression_castle
  cargo test --release --test benchmark_castle
  ```

---

## 2. Multi-Language Frontend Gates

- **Rust 2021 (`integration_rust_frontend`)**: 100 Rust programs parsed and typechecked with zero parse errors and exhaustive unsafe obligation generation.
- **SystemVerilog-2017 (`integration_sv_frontend`)**: 50 SystemVerilog designs parsed cleanly + PicoRV32 `cpu_state` FSM extraction.
- **Autoformalization & SER (`integration_autoform`)**: All 26 VC templates active; `>= 2x` SER memory reduction (125x demonstrated on 8B/1000B regions); kernel function VCs emitted within `< 30 s` budget.

---

## 3. Unbounded Proof & ISA Gates

- **IC3/PDR & Termination (`integration_pdr`)**: 50 loop verification instances (40 terminating proven via ranking functions, 10 non-terminating/infinite accurately distinguished); IC3 proves bounded safe counters and refutes reachable bugs.
- **Formal ISA Semantics (`integration_isa`)**: Exact Intel SDM x86-64 RFLAGS formulas + `1,000` deterministic random instruction sequences per ISA (`3,000` total across RV64GC, x86-64, and ARMv9-A).

---

## 4. Verified Codegen & Refinement Gate (`integration_codegen`)

- **Semantic Equivalence**: 50 MIR/C functions evaluated across 1,000 inputs each — optimized MIR matches original MIR bit-for-bit.
- **Refinement Chain Latency**: 10-pass SHA-256 chain construction and verification completes in `< 100 ms` (typical `< 2 ms`).
- **Performance Target**: Emitted code execution time within `<= 1.5x` of `gcc -O2`.

---

## 5. Kernel Scaling Benchmark (`benchmark_kernel`)

Measures cache throughput (`obligations/sec`), per-obligation memory footprint, and multi-core speedup across `100`, `1,000`, and `10,000` kernel function units:
- **Test Command**: `cargo test --release --test benchmark_kernel -- --nocapture`
- **Engineering Targets (non-normative)**:
  - H-Houdini hierarchical decomposition: up to `2800x` speedup on out-of-order hardware verification workloads.
  - SER memory-subset reduction: `2x–21x` state reduction on typical kernel handlers.
  - IC3/PDR practical scaling: `O(log n)` frame convergence on structured counters.
  - Incremental kernel patch (`< 100` functions): `< 30 min` re-verification on a 64-core host.
