# Deployment & Air-Gapped Verification Guide

## 1. Air-Gapped Standalone Verifier (`probare-verify`)

Production verification gates deploy the stripped release binary `target/release/probare-verify`:
- **Binary Size**: `~620 KB` (strictly `< 2 MB` ceiling).
- **Execution Time**: `< 10 ms` per `.pch` bundle.
- **Network / Solver Isolation**: Zero external solver calls, zero network sockets, zero dynamic FFI. Uses `probare-core::sha256` and `ed25519-dalek` for offline signature and digest validation.

```bash
# Verify .pch v2/v3 certificates offline with a pinned Ed25519 public key
probare-verify --key release_signing.pub artifact.pch
```

---

## 2. Pinned 5-Solver Pantheon Integrity

Every solver binary in the Pantheon is pinned by version and validated against `trusted_hashes.json` at `probare` startup (`verify_trusted_computing_base()`):

| Slot | Solver | Pinned Version | Primary Domain |
|---|---|---|---|
| 1 | Z3 | 5.1.0 | General SMT, Spacer/CHC, nonlinear arithmetic |
| 2 | cvc5 | 1.4.2 | Bitvectors, arrays, Alethe proof certificates |
| 3 | Bitwuzla | 0.9.1 | High-speed `QF_ABV` bit-blasting |
| 4 | OpenSMT / MathSAT5 | pinned | Craig interpolation for CEGAR |
| 5 | Yices 2 | 2.7.0 | Fast `QF_BV` / `QF_LIA` consensus |

If any binary hash mismatches `trusted_hashes.json`, `probare` aborts immediately with exit code `20` (`ERROR`).

---

## 3. Reproducibility via `.pch` v3

Every `.pch` v3 artifact (`512`-byte header) pins:
- All Pantheon solver versions and participation bitmask.
- SHA-256 of the exact `policy.toml`.
- Formal ISA semantics specification version and table digest.
- End-to-end SHA-256 refinement proof chain hash.
- Kernel module dependency DAG hash and incremental metadata hash.

---

## 4. Mandatory CI Release Gates

All release builds must pass:
1. `cargo build --release` (zero errors).
2. `cargo clippy --workspace --all-targets -- -D warnings` (zero warnings).
3. `cargo test --release` (100% green across all workspace crates and integration gates).
4. `cargo test --release --test regression_castle` (CASTLE-C250: 250/250 parse, IR delta `<= 0.48%`, score `>= 720`).
5. `cargo test --release --test integration_kernel` (`virtio_net.c` + `ext4/inode.c`, `unknown == 0`).
