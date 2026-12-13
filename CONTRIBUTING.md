# Contributing to Probare

Thank you for contributing to Probare. Because Probare sits inside security-critical verification gates, every pull request must uphold strict soundness, hygiene, and reproducibility invariants.

---

## 1. Prerequisites

- **Rust Toolchain**: `1.85.0` (automatically selected via `rust-toolchain.toml`, with `rustfmt` and `clippy`).
- **Compilers**: `clang` and `gcc` with AddressSanitizer and UndefinedBehaviorSanitizer runtime libraries (`-fsanitize=address,undefined`).
- **Approved SMT Solvers**: Manifest-approved `z3` (e.g., `4.13.4` or `5.1.0`) and `cvc5` (`1.4.2`) in `PATH` — see [docs/SOLVERS.md](docs/SOLVERS.md).

---

## 2. Adding a Verification Test Case

1. Add a self-contained C file (`program.c`), LLVM IR (`program.ll`), and one-word verdict (`expected`: `proved`, `refuted`, `unknown`, or `unsupported`) under `conformance-c/cases/<id>_<name>/`.
2. Run the conformance suite and end-to-end audit locally:
   ```bash
   bash scripts/run_conformance.sh
   ./target/release/probare audit conformance-c/cases/<id>_<name>/program.c \
     --output /tmp/probare_check --pch /tmp/probare_check.pch
   ./target/release/probare-verify /tmp/probare_check.pch --key test_key.pub
   ```

---

## 3. Mandatory Engineering Rules

1. **Workspace-Wide `#![forbid(unsafe_code)]`**: Unsafe code is forbidden across all crates.
2. **No `todo!()`, `unimplemented!()`, or `.unwrap()` in production paths**: Fallible operations must return `Result` with clear context.
3. **TCB Boundary**: Trusted Core crates (`probare-core`, `probare-verdict`, `probare-verify`) must never depend on untrusted pipeline crates. No crate outside `probare-verdict` may construct `ProvedToken`.
4. **Documentation**: Public items require `///` doc comments (`missing_docs = "warn"` enforced via `-D warnings`).
5. **Zero Hardcoded Host Paths**: Scripts, tests, and docs must use relative workspace paths, CLI flags, or environment variables — never `/home/<user>` paths.

---

## 4. Pre-PR Verification Checklist

All checks below run in `.github/workflows/ci.yml` and must pass cleanly:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --release
cargo test --workspace
bash scripts/run_conformance.sh
bash scripts/demo_v1.sh
```
