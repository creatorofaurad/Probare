# Task T6 Notes & Completion Summary

## Task T6: Obligation Labeling, Deduplication, and Source Mapping Hooks
- Extended `crates/probare-llvm/src/labels.rs` with `sort_and_verify_unique_labels` and `LabelError`.
- Guaranteed lexicographic ordering across obligations in all outputs for determinism.
- Collision check produces an explicit `LabelError::DuplicateLabel` (never a silent rename).
- Emitted and verified mutant `M302` (reversing label sort order), registered in `crates/probare-core/src/mutation_g.rs` and killed in `crates/probare-llvm/tests/g_t6_labels.rs`.
- Total workspace test census increased to **334** tests (100% green).
- Full mutation gate green with **0 survivors** across 109 killed mutants.
