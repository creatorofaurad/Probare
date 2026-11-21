# Contributing to Probare

Thank you for contributing to Probare. Because Probare sits inside security-critical verification gates, every pull request must satisfy strict soundness, hygiene, and testing invariants.

---

## 1. Prerequisites

- **Rust Toolchain**: `1.85.0` (automatically selected via `rust-toolchain.toml`, with `rustfmt` and `clippy`).
- **Compilers**: `clang` and `gcc` (with AddressSanitizer & UndefinedBehaviorSanitizer runtime libraries).
- **Approved SMT Solvers**: `z3` (`5.1.0`) and `cvc5` (`1.4.2`) in `PATH` (see `crates/probare-driver/src/manifest.rs`).
- **Optional Fuzz Engine**: `afl-fuzz` (`AFL++`). When absent on developer workstations, `probare-fuzz` automatically builds `libprobare_mutator.so` and runs its native SMT-directed campaign engine while exercising the Unix-socket IPC protocol in tests.

---

## 2. Adding a Verification or Fuzzing Target

1. Place C source or standalone harness files under `targets/<name>/`.
2. Add a target entry in `targets/<name>/targets.toml` documenting:
   - `file`, `function`, and initial `k` bound.
   - Expected verdict (`PROVED`, `REFUTED`, or `UNKNOWN`) and expected counterexample trigger values.
3. Run a resource-bounded end-to-end audit locally:
   ```bash
   ./scripts/run_probare_fuzz_safe.sh cargo run --release -p probare-fuzz -- audit \
     --target targets/<name>/target.c \
     --func target_fn \
     --k 16 \
     --time 60 \
     --out ./audit_out
   ```
4. Verify emitted `.pch` v2 certificates:
   ```bash
   ./target/release/probare-verify ./audit_out/triage/pch_*.pch --key test_key.pub
   ```

---

## 3. Mandatory Engineering Rules

1. **No `todo!()`, `unimplemented!()`, or `.unwrap()` in production paths**: Every fallible operation must return `Result` with descriptive context.
2. **Workspace Lints**: Every crate `Cargo.toml` must declare `[lints] workspace = true` and `license.workspace = true`. `probare-verdict` enforces `#![forbid(unsafe_code)]`; no untrusted crate may construct `ProvedToken`.
3. **Documentation**: Every public struct, enum, variant, field, constant, and function requires a `///` doc comment (`missing_docs = "warn"` promoted to error via `-D warnings`).
4. **No Hardcoded Host Paths**: Scripts and tests must use relative workspace paths, CLI flags, or environment variables.

---

## 4. Pre-PR Verification Checklist

Run all gates before opening a PR (wrapped in `./scripts/run_probare_fuzz_safe.sh` to enforce a 4 GiB cgroup RAM cap):

```bash
./scripts/run_probare_fuzz_safe.sh cargo build --workspace --release
./scripts/run_probare_fuzz_safe.sh cargo test --workspace
./scripts/run_probare_fuzz_safe.sh cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
./scripts/run_probare_fuzz_safe.sh bash scripts/run_conformance.sh
./scripts/run_probare_fuzz_safe.sh bash -c 'LANE=H bash scripts/mutation_gate.sh && LANE=G bash scripts/mutation_gate.sh'
```
