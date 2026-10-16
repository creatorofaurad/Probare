# Task T11 Notes & Completion Summary

## Task T11: Map Obligations and Counterexamples to Source Lines
- Implemented `crates/probare-llvm/src/debuginfo.rs` with `DebugInfoTable` and `SourceLocation`.
- Parsed LLVM metadata nodes (`!dbg`, `!DILocation`, `!DIFile`, `!DISubprogram`) to associate instructions with `file:line:col`.
- Invariant enforced: missing debug metadata returns `None` / `unknown` (never fabricates a location).
- Added mutant `M303` (fabricating fake location on missing metadata), registered in `crates/probare-core/src/mutation_g.rs` and killed in `crates/probare-llvm/tests/g_t11_debuginfo.rs`.
- Total workspace test census increased to **338** tests (100% green).
- Full mutation gate green with **0 survivors** across 110 killed mutants.
