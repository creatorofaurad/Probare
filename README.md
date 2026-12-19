# probare

Bounded C and LLVM IR verifier that requires both Z3 and cvc5 to return `unsat` before proving, compiles failed checks into standalone Clang ASan/UBSan crash reproducers, and verifies Ed25519-signed `.pch` v2 proof bundles offline.

[Features](#features) · [How to use](#how-to-use) · [Integrations](#integration-with-other-tools) · [Installation](#installation) · [Configuration](#configuration) · [Troubleshooting](#troubleshooting) · [Disclosures](#disclosures) · [Goals and non-goals](#project-goals-and-non-goals)

---

## Features

### Dual-solver proofs

Probare emits standard SMT-LIB 2 (`QF_BV` / `QF_ABV`) verification conditions and dispatches each negated obligation to both Z3 and cvc5. A `PROVED` verdict (exit `0`) is produced only when both solvers return `unsat` under approved solver versions. Passing non-dual `--solver` or `--unbounded` flags fails closed with `Unsupported` (exit `20`).

### Live sanitizer crash reproducers

`probare audit` does not report a bare solver `sat` answer as a confirmed bug. When a solver finds a counterexample model, Probare evaluates it in the logic-IR concrete evaluator and compiles a standalone C harness with Clang AddressSanitizer and UndefinedBehaviorSanitizer (`-fsanitize=address,undefined -fno-sanitize-recover=all`). Models that fail to reproduce are downgraded to `possible_violation`.

### Offline signed proof bundles

A `.pch` v2 file pairs a canonical 256-byte `LPCH` header (verdict, bug class, source line, loop bound `K`, solver slots, SHA-256 digests, timestamp, and Ed25519 signature over bytes `0..192`) with a `tar.gz` trailer containing `target.ll`, `smt_trace.smt2`, `results.json`, and `exploit.c` (when refuted). The standalone `probare-verify` binary has zero solver dependencies and validates signatures and attached SHA-256 digests offline.

### Fail-closed verdicts

Timeouts, crashes, missing or unapproved solver binaries, queries over 4 MiB, unsupported LLVM IR constructs, and loops that exceed `--unwind-bound` never produce `PROVED`. They return `UNKNOWN` (exit `11`) or `ERROR` (exit `20`). A looped function is proved at bound `K` only if the loop-unwinding assertion at iteration `K + 1` is also dual-solver `unsat`.

### Small trusted core

The workspace contains 35 crates on branch `full-200k`, with a narrow trusted computing base marked `trust = "trusted"` in crate manifests: `probare-core`, `probare-verdict`, `probare-verify`, `probare-syntax`, `probare-sema`, `probare-interp`, and `probare-vcgen`. Only `probare-verdict` can construct `ProvedToken` (private `_private: ()` field, no `Default`, no `Deserialize`). Workspace lints set `unsafe_code = "deny"`; 20 crate libraries (including `probare-core`, `probare-verdict`, and `probare-verify` lib) enforce `#![forbid(unsafe_code)]`. `probare-ir` and `probare-smt` are marked `trust = "untrusted"`. The only `unsafe` block in the workspace is in `probare-solver/src/pantheon.rs` behind the opt-in `pantheon-ffi` feature (disabled by default).

---

## How to use

### Build and run in Docker

Build the image from the repository root and mount your working directory at `/work`:

```bash
docker build -t probare:local .
docker run --rm -v "$PWD:/work" -w /work probare:local verify-ll target.ll
```

> [!IMPORTANT]
> `Dockerfile` and `action/Dockerfile` use `ubuntu:24.04`, `libclang-rt-18-dev`, and SHA-256-verified Z3 `4.13.4` and cvc5 `1.4.2`, matching `APPROVED_SOLVER_VERSIONS` in `crates/probare-driver/src/manifest.rs`. `.github/workflows/ci.yml` still installs unpinned distro `z3` and unverified `cvc5 1.2.0`.

### Audit a single C file

Compiles the C file with `clang` (or `--frontend probare`), verifies the IR with Z3 and cvc5, synthesizes ASan/UBSan reproducers for SAT obligations, writes an evidence directory, and optionally seals a `.pch` v2 certificate:

```bash
probare audit driver.c --output evidence_dir/ --pch evidence_dir/artifact.pch --signing-key ./signing_key.pem
```

### Pass include paths, macros, compile databases, and loop unwind bounds

```bash
probare audit driver.c \
  -I include/ \
  -D CONFIG_FOO=1 \
  --cdb compile_commands.json \
  --func target_fn \
  --unwind-bound 16 \
  --output evidence_dir/
```

Valid `--unwind-bound` values are `1..=64` (default `8`). Additional flags include `-isystem`, `-include`, `-imacros`, `-U`, `-nostdinc`, `--max-size <bytes>`, `--assume <file.json>`, and `--assume-dwarf-sizes`.

### Seal and verify a `.pch` v2 bundle offline

Seal an existing evidence directory that contains `target.ll`, `smt_trace.smt2`, and `results.json` (plus optional `exploit.c`):

```bash
PROBARE_SIGNING_KEY=./signing_key.pem \
  probare evidence export-pch evidence_dir/ --output evidence_dir/artifact.pch
```

Verify the `.pch` v2 bundle offline with `probare-verify` (`--key` is required; pass `--allow-dev-key` only for test fixtures signed with the public dev seed):

```bash
probare-verify evidence_dir/artifact.pch --key ./signing_key.pub
```

You can also verify via the main CLI using `probare evidence verify-pch evidence_dir/artifact.pch`.

### Verify LLVM IR directly and emit JSON or SARIF

```bash
probare verify-ll target.ll --unwind-bound 8 --format json
probare verify-ll target.ll --unwind-bound 8 --format sarif > results.sarif
probare verify-ll target.ll --func target_fn --assume contracts.json --assume-dwarf-sizes
```

### Verify the bundled VirtIO proof files offline

```bash
./target/release/probare-verify targets/virtio/pch/*.pch --key test_key.pub
```

### Exit codes

From `crates/probare-cli/src/lib.rs`:

| Code | Constant | Meaning |
|---:|---|---|
| `0` | `PROVED` | Dual-solver `unsat` consensus on all obligations (or valid `PROVED` `.pch`). |
| `10` | `REFUTED` | Violation confirmed by concrete replay (or valid `REFUTED` `.pch`). |
| `11` | `UNKNOWN` | Inconclusive: timeout, `unknown`, `possible_violation`, `bound_insufficient`, or `proved_single_solver`. |
| `20` | `ERROR` | Missing or unapproved solver, solver disagreement, parse/internal error, unsupported construct, or failed `.pch` verification. |
| `64` | `USAGE` | Invalid CLI flags or missing arguments. |

In non-TTY mode, `probare audit` exits `2` and prints remediation JSON when a looped function hits `bound_insufficient`.

---

## Integration with other tools

### Docker

Run `probare`, `probare-fuzz`, or `probare-verify` without installing Rust or solvers locally:

```bash
docker run --rm -v "$PWD:/work" -w /work probare:local \
  audit path/to/file.c -I path/to/include --unwind-bound 16 --output out/
```

The container image installs `probare`, `probare-fuzz`, `probare-verify`, and `libprobare_mutator.so` under `/usr/local/bin` and `/usr/local/lib/probare`.

### GitHub Actions and SARIF

The composite action in `action/action.yml` builds `action/Dockerfile`, runs `probare-fuzz audit` over the target list, self-verifies `.pch` bundles with `probare-verify`, and optionally uploads `probare.sarif` to GitHub Code Scanning via `github/codeql-action/upload-sarif@v3`.

```yaml
- uses: ./action
  with:
    targets: "targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c:virtio_isr"
    k: "16"
    solvers: "z3,cvc5"
    fuzz-time: "60"
    fail-on: "refuted"
    emit-pch: "true"
    emit-sarif: "true"
    verify-key: "test_key.pub"
```

Outputs: `verdict`, `sarif-file`, `pch-dir`, `exit-code`. See `.github/workflows/probare-gate-example.yml` for a complete workflow file.

### CI exit-code gating

```bash
set +e
probare verify-ll build/target.ll --unwind-bound 16 --format sarif > probare.sarif
rc=$?
set -e

case "$rc" in
  0)  echo "proved" ;;
  10) echo "confirmed bug"; exit 1 ;;
  11) echo "unknown or bound insufficient" ;;
  *)  echo "verifier error ($rc)"; exit "$rc" ;;
esac
```

### Clang and custom build flags

Compile any translation unit with your project's normal flags, then pass the emitted `.ll` file to `probare verify-ll`:

```bash
clang -O0 -Xclang -disable-O0-optnone -S -emit-llvm -fno-discard-value-names -g \
  -I include/ -D MY_FLAG=1 src/module.c -o build/module.ll
probare verify-ll build/module.ll --unwind-bound 16
```

### Air-gapped offline verification

Ship only the `probare-verify` binary, the `.pch` file, and your pinned Ed25519 public key (SPKI PEM or 64-character hex file with `.pub` extension). No Z3, cvc5, Clang, or network access is required:

```bash
probare-verify release.pch --key release_signing.pub
```

---

## Installation

### Docker

```bash
docker build -t probare:local .
```

### From source

Prerequisites:

- Rust `1.85.0` with `rustfmt` and `clippy` (pinned in `rust-toolchain.toml`).
- `clang`, `llvm`, and `gcc` with ASan/UBSan runtime libraries.
- Approved SMT solvers on `PATH` (from `crates/probare-driver/src/manifest.rs`):
  - `z3`: `4.13.3`, `4.13.4`, `4.14.x`, or `5.1.0 - 64 bit`
  - `cvc5`: `1.2.0`, `1.2.1`, or `1.4.2 [git 282d5e0 on branch HEAD]`
- Optional (for 5-solver Pantheon manifest in `probare-driver`): `bitwuzla 0.9.1`, `opensmt` (SHA-256 pinned), `yices-smt2 2.7.0`, or `mathsat 5.6.8`.

Build and test:

```bash
cargo build --workspace --release
cargo test --workspace
```

Binaries are written to `target/release/probare`, `target/release/probare-fuzz`, and `target/release/probare-verify`. To build the optional AFL++ custom mutator shared object:

```bash
gcc -shared -O2 -fPIC -Wall -Wextra -Werror \
  -o crates/probare-fuzz/mutator/libprobare_mutator.so \
  crates/probare-fuzz/mutator/probare_mutator.c -lpthread
```

---

## Configuration

### `probare.toml`

`probare-fuzz` reads defaults from `probare.toml` (CLI flags override file settings):

```toml
[fuzz]
k = 16
time = 60
map_parallel = 2
fuzz_cores = 1
ram_budget = 4
smt_memory_limit = 1
solvers = ["z3", "cvc5"]
asan = true
avx512 = false
afl_path = "afl-fuzz"
mutator_path = "crates/probare-fuzz/mutator/libprobare_mutator.so"
signing_key = "test_key.pem"
```

### Signing and verifying keys

- **Signing** (`probare-evidence/src/pch_bundle.rs`): checks explicit hint, `PROBARE_SIGNING_KEY`, `PROBARE_SIGNING_KEY_HEX`, `./test_key.pem`, and falls back to `DEFAULT_DEV_SIGNING_SEED` (defined in `crates/probare-core/src/pch.rs`).
- **Verifying** (`probare-verify/src/main.rs`): pass `-k` / `--key <file|hex>` accepting SPKI PEM public keys, PKCS#8 private keys (derives the public key), or 64-character hex `.pub` files. Omitting `--key` fails closed with exit `20` unless `--allow-dev-key` is explicitly supplied.

> [!NOTE]
> `--allow-dev-key` selects the public development key derived from `DEFAULT_DEV_SIGNING_SEED` in `crates/probare-core/src/pch.rs`. Use it only for repository test fixtures, never for release or CI verification.

### Solver pinning

Approved solver version banners and SHA-256 digests are compiled into `crates/probare-driver/src/manifest.rs` (`APPROVED_SOLVER_VERSIONS` and `PINNED_PANTHEON_LOCAL`). On startup, `probare` also checks `./trusted_hashes.json` if present in the working directory for binaries found in `/usr/local/bin`, `/usr/bin`, `/bin`, or `$HOME/.local/bin`.

### Loop unwinding

Set `--unwind-bound <K>` (range `1..=64`, default `8`). Raising `K` increases path size and solver runtime linearly to exponentially on branching loops. Lowering `K` finishes faster, but any loop that can iterate more than `K` times returns `UNKNOWN` (`bound_insufficient`).

---

## Troubleshooting

- **Exit `11` (`UNKNOWN`) from `bound_insufficient` or solver timeout**: Raise `--unwind-bound <K>` (up to `64`) when `recommended_k` is reported. For timeouts, reduce branch complexity or audit a smaller helper translation unit.
- **Exit `20` (`ERROR`) from missing or unapproved solver**: Run `z3 --version` and `cvc5 --version` and compare against `APPROVED_SOLVER_VERSIONS` in `crates/probare-driver/src/manifest.rs`. Check `which z3` and `which cvc5`, and verify `./trusted_hashes.json` if running from the repository root.
- **ASan/UBSan reproducer fails to compile or run**: Install Clang's sanitizer runtime packages (`libclang-rt` / `compiler-rt` for your distribution). `probare audit` downgrades unverified SAT models to `possible_violation` rather than claiming `confirmed_bug`.
- **Verifier fails on a `.pch` file**: Confirm you passed `--key <file.pub>` (or `--allow-dev-key` for dev fixtures only) and that attached `target.ll`, `smt_trace.smt2`, `results.json`, and `exploit.c` files are all present and match the signed header SHA-256 digests. Test certificates under `targets/virtio/pch/` are signed for `test_key.pub`.
- **Unsupported C or LLVM IR construct (exit `20`)**: Probare fails closed on unmodeled instructions such as scalar floating-point ops or non-empty inline assembly. See [SOUNDNESS.md](SOUNDNESS.md) for the explicit verification boundary.
- **CI or Docker builds return exit `20` on solver mismatch**: See the version note under [How to use](#build-and-run-in-docker).

---

## Disclosures

Entries below reflect only metadata committed in [FINDINGS.md](FINDINGS.md) and `disclosures/` on this branch. Advisory files under `disclosures/` are included as repository documentation without PoC reproducers.

| ID / Package | Target | Status in repo | Offline verification |
|---|---|---|---|
| **CVE-2026-13212** | Zephyr RTOS VirtIO (`v4.4.1` / `v4.4.2`) | Public in `FINDINGS.md`; `.pch` v2 sealed | `probare-verify targets/virtio/pch/pch_cve_2026_13212_v441.pch --key test_key.pub` |
| **Zephyr #122029** | Zephyr RTOS VirtIO (`v4.4.1` & `v4.4.2`) | Public in `FINDINGS.md`; `.pch` v2 sealed | `probare-verify targets/virtio/pch/pch_zephyr_122029_dup_free.pch --key test_key.pub` |
| **Zephyr #122559 (A)** | Zephyr RTOS VirtIO (`v4.4.1` & `v4.4.2`, big-endian) | Public in `FINDINGS.md`; `.pch` v2 sealed | `probare-verify targets/virtio/pch/pch_zephyr_122559_bswap_oob.pch --key test_key.pub` |
| **Zephyr #122559 (B)** | Zephyr RTOS VirtIO (`v4.4.2`) | Public in `FINDINGS.md`; `.pch` v2 sealed | `probare-verify targets/virtio/pch/pch_zephyr_virtio_chain_oob.pch --key test_key.pub` |
| `disclosures/01_msrc_hv_confidential_vm/` | Linux `drivers/hv/` & MsQuic | Advisory + patch text in repo (no CVSS/embargo metadata in file) | — |
| `disclosures/02_apple_xnu_srp/` | XNU `xnu-12377.1.9` | Advisory + patch text in repo (no CVSS/embargo metadata in file) | — |
| `disclosures/03_linux_kernel_security/` | Linux `7.4.0-rc3` (`io_uring`, `vhost`/`vringh`) | Advisory + patch text in repo (no CVSS/embargo metadata in file) | — |
| `disclosures/04_dpdk_zephyr_freertos_cves/` | DPDK `v26.11-rc4`, Zephyr `v4.5.99`, FreeRTOS `83a45bf` | Ready-to-submit advisory package in repo (no CVSS/embargo date in file) | — |

---

## Development & Documentation

Run formatting, lints, workspace tests, conformance suites, and mutation gates:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/run_conformance.sh
cargo test -p probare-core --features mutation
LANE=H bash scripts/mutation_gate.sh
LANE=G bash scripts/mutation_gate.sh
```

`scripts/run_conformance.sh` runs `conformance/cases/` (79 `.prb` cases) and `conformance-c/cases/` (29 C/LLVM cases). The extra `conformance-c/` suites (`double_fetch`, `interprocedural`, `loop_accel`, `taint_diff`, `type_confusion`) run as part of `cargo test --workspace` under `probare-llvm`.

Documentation in this repository:

- [ARCHITECTURE.md](ARCHITECTURE.md) — system pipeline, crate tiers, and `.pch` v2 256-byte header layout.
- [SOUNDNESS.md](SOUNDNESS.md) — soundness invariant, `ProvedToken`, dual-solver consensus, and replay rules.
- [TRUST.md](TRUST.md) — legacy v0 TCB baseline.
- [FINDINGS.md](FINDINGS.md) — VirtIO findings and `.pch` v2 certificate index.
- [CHANGELOG.md](CHANGELOG.md) — v1.0.0 and v1.1.0 release notes.
- [CONTRIBUTING.md](CONTRIBUTING.md) — prerequisites, target layout, and pre-PR checks.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Vector B architecture notes.
- [docs/ARCHITECTURE_DELTA.md](docs/ARCHITECTURE_DELTA.md) — Phase Z3 CLI and crate delta.
- [docs/BASELINE.md](docs/BASELINE.md) — baseline measurements.
- [docs/BENCHMARKS.md](docs/BENCHMARKS.md) — benchmark test target list.
- [docs/CODEGEN.md](docs/CODEGEN.md) — MIR, passes, register allocation, and ELF64 emitter notes.
- [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) — deployment and solver setup notes.
- [docs/ISA_SEMANTICS.md](docs/ISA_SEMANTICS.md) — RV64GC, x86-64, and ARMv9-A semantics tables.
- [docs/KERNEL_MODEL.md](docs/KERNEL_MODEL.md) — modular kernel DAG verification notes.
- [docs/POLICY.md](docs/POLICY.md) — declarative `policy.toml` schema.
- [docs/REFINEMENT.md](docs/REFINEMENT.md) — translation-validation chain format.
- [docs/SOLVERS.md](docs/SOLVERS.md) — solver integration notes.

---

## Project goals and non-goals

Goals:

- Require independent Z3 and cvc5 `unsat` agreement before returning `PROVED`.
- Confirm solver `sat` models with concrete evaluation and ASan/UBSan C reproducers before reporting `confirmed_bug`.
- Seal verification outputs in compact Ed25519-signed `.pch` v2 bundles checkable offline without solvers.
- Fail closed (`UNKNOWN` or `ERROR`) on timeouts, missing solvers, insufficient loop bounds, and unmodeled IR.

Non-goals:

- Unbounded whole-program verification of arbitrary C kernels or multi-million-line repositories.
- Replacing general-purpose coverage-guided fuzzers (Probare pairs SMT mapping with `probare-fuzz` / AFL++).
- Modeling arbitrary non-empty inline assembly, hardware faults, or full IEEE-754 floating-point UB semantics.
- Proving properties of unmodeled constructs or trusting unverified user `--assume` bounds.

---

## License

The workspace license in `Cargo.toml` and [LICENSE](LICENSE) is **MIT**. Five Vector B crates (`probare-autoform`, `probare-houdini`, `probare-pdr`, `probare-rust-frontend`, `probare-sv-frontend`) declare `license = "Apache-2.0"` in their individual `Cargo.toml` files; no separate `LICENSE-APACHE` file exists at the repository root.
