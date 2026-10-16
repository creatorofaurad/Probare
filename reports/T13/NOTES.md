# T13 Notes & Derivation

## Overview
Task T13 implements the content-addressed verification evidence pack generation and offline re-verification engine.
- CLI flags: `--export-evidence <dir>` and `--check-evidence <dir>`.
- Invariant compliance: zero dynamically calculated timestamps, no hostnames, usernames, or absolute paths in `manifest.json`.
- Strict canonical JSON formatting: keys sorted lexicographically, no insignificant whitespace, integer numbers only.
- Cryptographic integrity: pure standard-library SHA-256 implementation (FIPS PUB 180-4 compliant).
- Offline re-verification: `--check-evidence <dir>` checks all file hashes against manifest and verifies SMT query replay against expected outcomes.
- Tamper detection: any bit flip or alteration in manifest or referenced inputs causes immediate error exit.

## Conformance Canaries
8 independent hand-derived canaries authored in range 620-639:
- `conformance/cases/620_evidence_add_guarded` (PROVED)
- `conformance/cases/621_evidence_add_unguarded` (REFUTED)
- `conformance/cases/622_evidence_abs_i8_min` (REFUTED)
- `conformance/cases/623_evidence_mult_overflow` (REFUTED)
- `conformance/cases/624_evidence_div_zero` (REFUTED)
- `conformance/cases/625_evidence_bitwise_identity` (PROVED)
- `conformance/cases/626_evidence_shift_bounds` (PROVED)
- `conformance/cases/627_evidence_branch_guarded` (PROVED)

## Mutation Testing
- Mutant `M300` injected into `crates/probare-evidence/src/lib.rs` (skips writing `results.json` during export).
- Registered in `crates/probare-core/src/mutation_g.rs`.
- Killed by test `ind_t13_oracle_m300_kill` in `crates/probare-cli/tests/g_t13_evidence.rs`.
- Ratchet recorded in `tests/mutation/killed_baseline_G.toml`: `ids = ["M300"]`.
- Surviving mutants: 0.
