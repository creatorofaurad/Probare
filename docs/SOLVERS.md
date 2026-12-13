# Approved Solver Manifest & Pinning

Probare enforces a strict solver version manifest in `crates/probare-driver/src/manifest.rs` before accepting any `PROVED` consensus result. Unapproved solver versions (such as ancient distro packages like Debian apt `z3 4.8.x`) are rejected and fail closed.

## 1. Built-In Approved Solver Versions

By default (`PROBARE_SOLVER_MANIFEST` unset), `probare-driver` resolves `z3` and `cvc5` from `PATH`, queries `<solver> --version`, and accepts only binaries matching `APPROVED_SOLVER_VERSIONS`:

| Solver | Approved `--version` Substrings |
| :--- | :--- |
| `z3` | `Z3 version 4.13.3`, `Z3 version 4.13.4`, `Z3 version 4.14.`, `Z3 version 5.1.0` |
| `cvc5` | `cvc5 1.2.0`, `cvc5 1.2.1`, `cvc5 1.4.2` |

> [!NOTE]
> Upstream `cvc5` 1.2.x binaries print `This is cvc5 version 1.2.x` whereas `cvc5` 1.4.2 prints `cvc5 1.4.2 [...]`. For hermetic Linux x86-64 builds (Docker and GitHub Actions CI), Probare pins **Z3 4.13.4** (`glibc 2.35+`, compatible with `debian:bookworm-slim` and `ubuntu-latest`) and **cvc5 1.4.2** (fully statically linked).

## 2. Pinned Upstream Releases (Docker & CI)

Both `Dockerfile`, `action/Dockerfile`, and `.github/workflows/ci.yml` download official upstream release archives and verify their SHA-256 digests with `sha256sum -c -` prior to extraction:

### Z3 `4.13.4` (Linux x86-64, glibc 2.35+)
- **Release URL:** `https://github.com/Z3Prover/z3/releases/download/z3-4.13.4/z3-4.13.4-x64-glibc-2.35.zip`
- **Archive SHA-256:** `93f91f9c6f4a00a041c19fc7a74adc1f441c8244ce70d486e19abcd89c6a014b`
- **Extracted Binary (`z3-4.13.4-x64-glibc-2.35/bin/z3`) SHA-256:** `e0385660ab6f1314049376c6188e70ab91692cdca4680b7b1cb42cac258ea836`
- **Version Output:** `Z3 version 4.13.4 - 64 bit`

### cvc5 `1.4.2` (Linux x86-64, static)
- **Release URL:** `https://github.com/cvc5/cvc5/releases/download/cvc5-1.4.2/cvc5-Linux-x86_64-static.zip`
- **Archive SHA-256:** `7eb18f8c814c36a46c5a7d003983e9cfbc4b0a9828d6dd596239291bd4cc61d8`
- **Extracted Binary (`cvc5-Linux-x86_64-static/bin/cvc5`) SHA-256:** `6aecddf466552b83bb5883756c7955e0c9d5ddcc6d7f45b48c2f6e06a741b102`
- **Version Output (first line):** `cvc5 1.4.2 [git 282d5e0 on branch HEAD]`

## 3. Custom Pinning & Binary SHA-256 Enforcement (`PROBARE_SOLVER_MANIFEST`)

To lock solver binaries to exact executable SHA-256 hashes (or approve custom internal builds) without recompiling Probare, set `PROBARE_SOLVER_MANIFEST=/path/to/solvers.manifest`.

### Manifest Format

One rule per non-empty, non-`#` line:

```text
# solver_name|version_substring[|optional_64_char_lowercase_sha256]
z3|Z3 version 4.13.4|e0385660ab6f1314049376c6188e70ab91692cdca4680b7b1cb42cac258ea836
cvc5|cvc5 1.4.2|6aecddf466552b83bb5883756c7955e0c9d5ddcc6d7f45b48c2f6e06a741b102
```

### Fail-Closed Semantics

- When `PROBARE_SOLVER_MANIFEST` is set, `probare-driver` bypasses the built-in list and validates live against the manifest file.
- Unreadable files, malformed lines, invalid hex digests, empty manifests, or mismatched executable SHA-256 hashes fail closed (blocking `PROVED`).
