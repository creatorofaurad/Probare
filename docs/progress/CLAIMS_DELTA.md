# Claims Delta & Verification Ledger (Phase Z4)

Every claim listed is established by verified automated test suites in normal `cargo test`.

| Spec Row | Claim Description | Status | Evidence / Test Name |
|---|---|---|---|
| T3b.All | 100% Mutation Kill Coverage for T3b | ESTABLISHED | `bash scripts/mutation_gate.sh` -> 0 survivors across 110 mutants |
| T13.R001 | Content-addressed Evidence Pack Export & Check | ESTABLISHED | `crates/probare-cli/tests/g_t13_evidence.rs` (`test_t13_export_and_check_evidence_proved_case`) |
| T10.R001 | Environment Assumptions TOML Validation | ESTABLISHED | `crates/probare-cli/tests/g_t10_assumptions.rs` (`test_t10_invalid_assumption_rejected`) |
| T6.R002 | Unique Obligation Labels, Error on Collision | ESTABLISHED | `crates/probare-llvm/tests/g_t6_labels.rs` (`test_t6_collision_returns_error_never_silent_rename`) |
| T6.R003 | Lexicographic Label Ordering for Determinism | ESTABLISHED | `crates/probare-llvm/tests/g_t6_labels.rs` (`test_t6_uniqueness_and_lexicographic_ordering`) |
| T11.R001 | Parse DILocation Debug Metadata | ESTABLISHED | `crates/probare-llvm/tests/g_t11_debuginfo.rs` (`test_t11_parse_real_dilocations`) |
| T11.R003 | Missing Debug Info Yields Unknown Location | ESTABLISHED | `crates/probare-llvm/tests/g_t11_debuginfo.rs` (`test_t11_missing_debug_metadata_returns_none`) |
| T14.H1 | Dual-Solver Consensus Reaches PROVED Strictly on Both Unsat | ESTABLISHED | `crates/probare-cli/tests/g_t14_hardening.rs` (`test_t14_h1_verdict_fuzz_property`) |
| T14.H2 | Aggregator Fuzz Property | ESTABLISHED | `crates/probare-cli/tests/g_t14_hardening.rs` (`test_t14_h2_aggregation_fuzz_property`) |
| T14.H3 | LLVM Parser Never Panics on Fuzz Bytes | ESTABLISHED | `crates/probare-cli/tests/g_t14_hardening.rs` (`test_t14_h3_llvm_parser_no_panic_on_fuzz_bytes`) |
| T14.H4 | Solver Output Parser Malformed Fuzz Safety | ESTABLISHED | `crates/probare-cli/tests/g_t14_hardening.rs` (`test_t14_h4_solver_output_fuzz_property`) |
| T15.R001 | Standalone Repro Bundle Generation | ESTABLISHED | `crates/probare-cli/tests/g_t15_repro.rs` (`test_t15_repro_bundle_end_to_end_success`) |
| T15.R005 | Repro Refuses Unconfirmed Findings | ESTABLISHED | `crates/probare-cli/tests/g_t15_repro.rs` (`test_t15_repro_refuses_unconfirmed_finding`) |
| T8.All | Pointer & Array Memory Model (Lane H) | OPEN | Waiting for Hermes Task T8 |
| T12.All | Floating Point Obligations (Lane H) | OPEN | Waiting for Hermes Task T12 |
