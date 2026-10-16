# T10 Notes & Derivation

## Overview
Task T10 implements the environment assumptions file (`probare.assume.toml`) parser, invariant checker, and entry condition injection hooks.
- Format: TOML tables with `[[assume]]` entries specifying `id`, `reason`, `function`, `param`, and optional `min`, `max`, and `points_to_bytes`.
- CLI integration: `--assume <file>` flag wired into `probare check`.
- Semantic validation:
  - Duplicate assumption IDs rejected with `AssumptionError::DuplicateId`.
  - Empty or whitespace reasons rejected with `AssumptionError::EmptyReason`.
  - Inverted bounds (`min > max`) rejected with `AssumptionError::MinGreaterThanMax`.
  - Contradictory entry assumptions on the same function and parameter detected and rejected as vacuous with `AssumptionError::Vacuous`.
  - Invalid assumption files halt execution immediately and output `assumption_file_invalid` to stderr with non-zero exit code.
- Verdict reporting:
  - Active assumptions recorded and sorted lexicographically by ID for auditability.

## Conformance Canaries
8 independent hand-derived canaries authored in range 600-619:
- `conformance/cases/600_assume_u8_bounds_proved` (REFUTED baseline without assume)
- `conformance/cases/601_assume_u8_overflow_refuted` (REFUTED)
- `conformance/cases/602_assume_i8_min_refuted` (REFUTED)
- `conformance/cases/603_assume_i8_guarded_proved` (REFUTED baseline without assume)
- `conformance/cases/604_assume_div_guarded_proved` (REFUTED baseline without assume)
- `conformance/cases/605_assume_div_zero_refuted` (REFUTED)
- `conformance/cases/606_assume_mult_guarded_proved` (REFUTED baseline without assume)
- `conformance/cases/607_assume_mult_overflow_refuted` (REFUTED)

## Mutation Testing
- Mutant `M301` injected into `crates/probare-assume/src/lib.rs` (bypasses `min > max` range validation).
- Registered in `crates/probare-core/src/mutation_g.rs`.
- Killed by test `ind_t10_oracle_m301_kill` in `crates/probare-cli/tests/g_t10_assumptions.rs`.
- Ratchet recorded in `tests/mutation/killed_baseline_G.toml`: `ids = ["M300", "M301"]`.
- Surviving mutants: 0 (71/71 killed).
