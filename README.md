# Probare

A verification-aware toolchain: it takes a program and a specification and
returns **Proved**, **Refuted** (with a concrete failing input), or **Unknown**.
It must never say Proved when the property can fail.

Status: scaffold. Nothing verifies yet; see `ARCHITECTURE.md` for the plan and
`spec/v0/SPEC.md` for the contract.

## What Probare does not guarantee
- Anything about machine code (v0 generates none), hardware, or code it does
  not read.
- That your specification says what you meant.
- Proofs of the solvers themselves: Z3, cvc5 and Why3 are trusted (see `TRUST.md`).

## Layout
| Path | Purpose |
|---|---|
| `spec/` | Versioned, immutable language and format specifications |
| `conformance/` | Language-independent test cases any implementation can run |
| `crates/` | Rust implementation, one crate per stage |
| `lean/` | Lean 4 formalization (soundness of the VC rules) |
| `docs/adr/` | Architecture decision records |
| `tools/` | Scripts used by CI |

## Quick start
```
cargo generate-lockfile   # first time only, then commit Cargo.lock
cargo test --workspace --locked
cargo run -p probare-cli -- version
```
