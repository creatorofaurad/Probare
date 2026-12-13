# Deployment & Air-Gapped Verification Guide

## 1. Air-Gapped Standalone Verifier (`probare-verify`)

Production verification gates deploy the stripped release binary `target/release/probare-verify`:

- **Binary Size**: `< 2 MB` stripped (`lto = "thin"`, `strip = "symbols"`).
- **Execution Time**: `< 10 ms` per `.pch` v2 bundle.
- **Isolation**: Zero external solver invocations, zero network access, workspace-wide `#![forbid(unsafe_code)]`. Uses `probare-core::sha256` and `ed25519-dalek` for offline signature and SHA-256 digest validation.
- **Fail-Closed Key Policy**: `probare-verify` requires an explicit `--key <file|hex>` argument and refuses to fall back to the development signing key unless `--allow-dev-key` is explicitly passed.

```bash
# Verify .pch v2 certificates offline with a pinned Ed25519 public key
probare-verify artifact.pch --key release_signing.pub
```

Exit codes match Probare's standard ABI:
- `0`: Cryptographically valid `PROVED` certificate.
- `10`: Cryptographically valid `REFUTED` certificate.
- `11`: Cryptographically valid `UNKNOWN` certificate.
- `20`: Verification failed (bad signature, tampered payload hash, malformed header, or missing key).

---

## 2. Hermetic Container Deployment

Build and execute the self-contained container image (`Dockerfile`):

```bash
docker build -t probare:v1 .

# Run the built-in < 60s 3-case end-to-end demo
docker run --rm probare:v1

# Audit a mounted C target and emit a signed .pch v2 certificate
docker run --rm -v "$PWD:/work" probare:v1 \
  audit /work/target.c --output /work/out --pch /work/out.pch

# Verify the resulting .pch v2 certificate offline
docker run --rm -v "$PWD:/work" probare:v1 \
  probare-verify /work/out.pch --key /opt/probare/test_key.pub
```

The container installs Rust `1.85`-compiled release binaries alongside SHA-256-verified upstream **Z3 `4.13.4`** and **cvc5 `1.4.2`**, plus Clang with ASan/UBSan runtimes (`-fsanitize=address,undefined`).

---

## 3. Dual-Solver Pinning in Production

For maximum supply-chain integrity, pin exact solver executable SHA-256 digests via `PROBARE_SOLVER_MANIFEST` (see [docs/SOLVERS.md](SOLVERS.md)):

```bash
export PROBARE_SOLVER_MANIFEST=/etc/probare/solvers.manifest
export PROBARE_SIGNING_KEY=/run/secrets/probare_signing.pem
probare audit target.c --output ./audit_out --pch ./audit_out/target.pch
```

Never commit private Ed25519 signing keys (`*.pem`, `*.key`) to source control; distribute only the corresponding public verifying key (`*.pub`) to downstream gates running `probare-verify`.

---

## 4. Mandatory CI Release Gates

`.github/workflows/ci.yml` enforces all release checks on Rust `1.85.0` with SHA-256-verified Z3 `4.13.4` and cvc5 `1.4.2`:

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo build --workspace --release`
4. `cargo test --workspace`
5. `bash scripts/run_conformance.sh` (`conformance-c/cases/` against `probare verify-ll`)
6. `bash scripts/demo_v1.sh` (3-case `< 60s` end-to-end audit + ASan/UBSan + `.pch` v2 verification)
7. Offline `probare-verify --key test_key.pub` check across committed `.pch` v2 certificates under `targets/`.
