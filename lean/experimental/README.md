# Experimental Lean 4 Mechanization Scaffolds

The Lean 4 files in this directory (`Forge.lean`, `Forge/Basic.lean`, and `ProbareSoundness.lean`) are **experimental mechanization scaffolds** and are **not** part of Probare's production Trusted Computing Base (TCB).

## Status

- `Forge/Basic.lean` and `ProbareSoundness.lean` outline the intended types and theorem signatures for future formal mechanization of LLVM-to-QF_ABV lowering (`PC` and `Def` preservation).
- They currently contain placeholder definitions and trivial scaffold proofs rather than completed machine-checked proofs of the Rust lowering pass.

## Production Soundness Guarantee

Probare's production soundness guarantee does **not** rely on these Lean files. Instead, every `PROVED` verdict relies on:
1. Unforgeable `ProvedToken` construction inside `crates/probare-verdict` (`#![forbid(unsafe_code)]`).
2. Approved dual-solver `UNSAT` consensus (`z3` + `cvc5`).
3. Deterministic concrete IR model replay (`crates/probare-interp` / `crates/probare-ir::eval`) required before any `SAT` counterexample is elevated to `REFUTED`.

See [SOUNDNESS.md](../../SOUNDNESS.md) and [ARCHITECTURE.md](../../ARCHITECTURE.md) for the complete TCB specification.
