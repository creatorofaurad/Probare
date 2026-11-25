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
- **Performance Target (v2.1 Roadmap)**: Emitted native code execution time within `<= 1.5x` of `gcc -O2` (v2.0 measured baseline on `emit_sysv_x86_64_asm` stack-slot emitter: **1,000/1,000 bit-exact parity**, `8.75 ms` vs `2.43 ms` = **`3.60x`** across 1M calls; register-allocated native backend is scheduled for v2.1).

---

## 5. Kernel Scaling Benchmark (`benchmark_kernel`) & Live Kernel Verification (`diligence_kernel_live`)

- **Live Dual-Solver Kernel Gate (`diligence_kernel_live`)**: Runs native `probare-c-frontend` + live Z3 + cvc5 + concrete IR replay in parallel across real kernel C verification suites on disk (`25.98s` wall time, **`44.2 MB` peak RSS**):
  - `targets/linux_kernel/linux_patched.c`: **315 proved, 0 refuted, 0 unknown**
  - `targets/linux_kernel/linux_unpatched.c`: **266 proved, 4 confirmed vulnerability refutations, 6 unknown**
  - `targets/dpdk_vhost/dpdk_patched.c`: **215 proved, 0 refuted, 0 unknown**
  - `targets/freertos_kernel/freertos_patched.c`: **175 proved, 0 refuted, 0 unknown**
- **Synthetic Cache/Scale Benchmark (`benchmark_kernel`)**: Measures `ScaleManager` cache throughput and FIFO GC across `100`, `1,000`, and `10,000` synthetic function units (`cargo test --release --test benchmark_kernel -- --nocapture`).

---

## 6. v2.0 Independent External-Oracle & Self-Hosting Gates

| Test Target | External Oracle / Workload | Measured Result |
|---|---|---|
| `diligence_codegen_live` | Live **Z3 + Bitwuzla** on bit-exact `QF_ABV` SSA translation validation + native **`gcc -O2`** parity | **10/10 passes `UNSAT` on both solvers**; 1-op injected bug caught `SAT` by both; **1,000/1,000 native parity** (`0.42s`) |
| `diligence_isa_silicon` | **Physical host x86-64 CPU** (`gcc -O2` inline asm + `pushfq`) | **720/720 (100.0%)** bit-exact result + defined `RFLAGS` parity (`0.07s`) |
| `diligence_kernel_live` | Live **Z3 + cvc5 + concrete IR replay** on real Linux/DPDK/FreeRTOS C suites | **971 proved + 4 confirmed refutations**, `44.2 MB` peak RSS (`25.98s`) |
| `diligence_frontend_diff` | Native **`clang`** execution parity + live **`rustc`** differential accept/reject | **25/25 C11 native execution parity vs `clang`** + **20/20 Rust 2021 parity vs `rustc`** (`4.21s`) |
| `dogfood_probare_on_probare` | **Probare verifying Probare** (298 `.rs` files + `rustc --emit=llvm-ir` Trusted Core + 7-engine torture) | **298/298 zero lex/parse errors**, **8/8 live Z3+cvc5 Trusted Core proofs**, **0 panics/hangs** (`0.99s`) |

### Explicit v2.1 Boundaries (Not Yet Measured on This Host)
- `qemu-riscv64`, `qemu-aarch64`, `spike`, `verilator`, `yosys`, and `csmith` are not installed on this host, so external simulator/EDA cross-checks for RV64GC, ARMv9-A, SystemVerilog, and Csmith remain v2.1 gates.
- Full 40M-LoC upstream Linux Kbuild ingestion (`Makefile`/`.config` transitive kernel headers) and 64-core cluster benchmarks remain v2.1 engineering targets.
