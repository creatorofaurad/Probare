# probare

bounded C and LLVM IR verifier for systems engineers who want real crash reproducers and offline proof files.

probare checks C and LLVM IR for memory and integer bugs using both Z3 and cvc5.
failing checks turn into standalone C programs compiled with Clang ASan and UBSan.

passing runs seal into Ed25519-signed `.pch` v2 files.
all 12 Rust crates forbid `unsafe` code.

## why

static analyzers drown teams in false positives.

formal verifiers cut that noise, though a bug in one SMT solver can still mark broken C as safe.
probare forces both Z3 and cvc5 to return `unsat` before reporting `PROVED`.

when a check fails, it compiles the counterexample into a live sanitizer crash so you never chase a phantom bug.

## quick start

run the Docker demo first. it finishes in under a minute.

```bash
docker build -t probare:v1 . && docker run --rm probare:v1
```

with no arguments, the container runs `scripts/demo_v1.sh` on unguarded and guarded C files from `conformance-c/`.
it then checks each signed `.pch` v2 output offline with `probare-verify`.

to audit your own C file through the container:

```bash
docker run --rm -v "$PWD:/work" probare:v1 audit /work/target.c --output /work/out --pch /work/out.pch
```

to run locally instead, install Rust `1.85.0`, `clang` with ASan/UBSan runtimes, and approved `z3` and `cvc5` binaries (see [solvers](docs/SOLVERS.md)):

```bash
cargo test --workspace
./scripts/demo_v1.sh
```

## how it works

```text
C source (.c)
  -> probare-c-frontend / clang (emits LLVM IR)
  -> probare-llvm     (parses SSA, unrolls loops, lowers to VC form)
  -> probare-smt      (emits QF_ABV SMT-LIB2 queries)
  -> Z3 + cvc5        (runs both solvers via probare-driver)
  -> probare-verdict  (combines solver results into a verdict)
  -> probare-repro    (writes C reproducers and runs Clang ASan/UBSan)
  -> probare-evidence (writes 256-byte .pch v2 header + Ed25519 + tar.gz)
  -> probare-verify   (checks .pch v2 signatures and hashes offline)
```

`PROVED` (exit `0`) requires both approved solvers to return `unsat` on every safety check and loop bound.

`REFUTED` (exit `10`) requires concrete replay confirmation.
timeouts, missing solvers, unmodeled IR, and insufficient loop bounds fail closed to `UNKNOWN` (exit `11`) or `ERROR` (exit `20`).

## trusted computing base

all 12 workspace crates enforce `#![forbid(unsafe_code)]`.
trust is restricted to three small crates:

| tier | crates | guarantee |
| :--- | :--- | :--- |
| trusted core | `probare-core`, `probare-verdict`, `probare-verify` | `ProvedToken` is private and only `probare-verdict` can build it. no solver deps in the verifier. |
| untrusted pipeline | `probare-c-frontend`, `probare-ir`, `probare-llvm`, `probare-smt`, `probare-driver`, `probare-repro`, `probare-evidence`, `probare-report`, `probare-cli` | cannot mint `ProvedToken` directly; bugs in lowering or emission affect soundness (see [soundness](SOUNDNESS.md)), while refutation bugs are caught by concrete ASan/UBSan replay. |

## cli

| command | flags | purpose |
| :--- | :--- | :--- |
| `probare audit <file.c>` | `--output <dir>`, `--pch <out.pch>`, `--signing-key <file\|hex>`, `--frontend clang\|probare`, `--unwind-bound <1..=64>`, `-I <dir>`, `-D <def>` | compile C, verify with Z3 and cvc5, run ASan/UBSan reproducers, and write `.pch` v2 bundles. |
| `probare verify-ll <file.ll>` | `--format text\|json\|sarif`, `--unwind-bound <1..=64>` | verify LLVM IR directly. |
| `probare-verify <file.pch>...` | `--key <file\|hex>`, `--allow-dev-key` | check `.pch` v2 Ed25519 signatures and archive SHA-256 hashes offline. |

## exit codes

| code | verdict | meaning |
| ---: | :--- | :--- |
| `0` | `PROVED` | both Z3 and cvc5 proved every check and loop bound, or `.pch` v2 verified as proved. |
| `10` | `REFUTED` | replay confirmed a violation (and ASan/UBSan crashed for `probare audit`). |
| `11` | `UNKNOWN` | timeout, insufficient loop bound, or unconfirmed counterexample. |
| `20` | `ERROR` | bad input, unsupported IR, solver split, missing/unapproved solver, or failed `.pch` check. |
| `64` | `USAGE` | bad CLI flags. |

## disclosures

public metadata lives in [advisories](disclosures/ADVISORIES.md):

| project | findings | status |
| :--- | :--- | :--- |
| DPDK | 3 vendor-validated vulnerabilities (CVSS `7.5`, `6.5`, `4.5`) | under embargo until `2027-01-11`. no technical details or PoCs published yet. |
| AOSP Trusty TEE | 1 confirmed VirtIO report | Google Issue `575234286` (duplicate of `508734168`). |
| Zephyr RTOS VirtIO | `CVE-2026-13212` (fixed in `v4.4.2`), issues `#122029` and `#122559` | public harnesses and `.pch` v2 files in [targets/virtio/](targets/virtio/) (`probare-verify targets/virtio/pch/*.pch --key test_key.pub`). |

## docs

- [architecture](ARCHITECTURE.md): crate layout, trust tiers, and `.pch` v2 header layout.
- [soundness](SOUNDNESS.md): soundness boundary and explicit non-goals.
- [trust](TRUST.md): TCB scope and mitigations.
- [solvers](docs/SOLVERS.md): approved Z3/cvc5 versions and `PROBARE_SOLVER_MANIFEST`.
- [deployment](docs/DEPLOYMENT.md): Docker, CI, and offline verification setup.
- [advisories](disclosures/ADVISORIES.md): public disclosure registry.
- [changelog](CHANGELOG.md): release history.

## license

dual-licensed under MIT or Apache-2.0 ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
