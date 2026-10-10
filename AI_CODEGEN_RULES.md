# Rules for AI-generated code (give this to the code generator every time)

1. Implement exactly `spec/v0/SPEC.md`. If something is unspecified, stop and
   ask. Do not invent semantics.
2. Work on ONE module at a time, in this order: M3 interpreter, M1 parser,
   M2 sema, M4 vcgen, M5 emitters, M6 driver, M7 verdict wiring, M8 CLI.
3. Never weaken, skip, or stub a check to make a test pass. Never treat
   `unknown`, a timeout, a crash, or a parse failure as success.
4. Every change includes tests. Do not edit an existing test or conformance
   case to make new code pass without stating why.
5. No new dependency without: name, exact version, license, reason, and an ADR.
6. Trusted crates (see TRUST.md) get extra care: no `unwrap`, no `expect`, no
   panics on user input, no `unsafe`.
7. Do not merge stages or add cross-crate dependencies not in ARCHITECTURE.md.
8. Changes touching spec sections 1, 4 or 6, or `probare-verdict`, need human
   review before merging.
9. Before finishing, run: `cargo fmt --all`, `cargo clippy --workspace
   --all-targets -- -D warnings`, `cargo test --workspace`, and
   `tools/run-conformance.sh`.
