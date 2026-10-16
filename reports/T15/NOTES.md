# Task T15 Notes & Completion Summary

## Task T15: One-Command Public Repro Bundle
- Implemented `crates/probare-cli/src/repro.rs` providing `generate_repro_bundle`.
- Produces clean, self-contained reproduction directory: `README.md`, `source.c`, `harness.c`, `run.sh`, `expected.txt`.
- Refuses non-confirmed findings with `ReproError::NotRefutedConfirmed`.
- Enforces invariant I2: the tool executes `run.sh` itself in a clean environment to guarantee reproduction before declaring success.
- Verified end-to-end with Clang and UBSan in `crates/probare-cli/tests/g_t15_repro.rs`.
- Total workspace test census increased to **344** tests (100% green).
