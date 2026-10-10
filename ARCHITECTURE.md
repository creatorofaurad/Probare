# Architecture

## Pipeline
```
source -> syntax -> sema -> vcgen -> ir -> why3 -> (z3, cvc5)
                      \                \-> smt (test-only cross-check)
                       \-> interp (reference semantics, replays models)
solver answers + replay -> verdict -> report -> cli
```

## Crates and trust tiers
| Crate | Role | Trust |
|---|---|---|
| probare-core | spans, int types, error kinds, spec version | trusted |
| probare-syntax | parser, AST | trusted |
| probare-sema | type checker, typed IR | trusted |
| probare-interp | reference interpreter and test oracle | trusted |
| probare-vcgen | wp VC generator | trusted |
| probare-verdict | result combiner; only creator of `Proved` | trusted |
| probare-ir | logic IR | untrusted |
| probare-smt | SMT-LIB emitter (cross-check) | untrusted |
| probare-why3 | WhyML emitter, Why3 driver | untrusted |
| probare-driver | subprocess runner | untrusted |
| probare-report | JSON / SARIF | untrusted |
| probare-cli | command line | untrusted |

"Untrusted" means a bug there can cause a wrong `Unknown`/`Error` or be caught
by the cross-checks, but cannot by itself produce `Proved` (the token in
`probare-verdict` cannot be forged).

## Dependency rule
Dependencies point down the pipeline only. `core` depends on nothing. A
trusted crate never depends on an untrusted one. Enforced in review and CI.

## Durability rules (so this still makes sense in ten years)
1. **Spec and conformance suite outlive the code.** Spec versions are immutable;
   conformance cases are append-only.
2. **Every external format is versioned from day one:** spec, JSON report,
   certificate format. Never change meaning in place.
3. **Public enums are `#[non_exhaustive]`;** stable string codes for errors and
   outcomes are never renamed.
4. **Tiny trusted core, no `unsafe`** (`unsafe_code = "forbid"` workspace-wide).
5. **Zero dependencies until a gate needs one;** each is pinned exactly and
   justified in an ADR.
6. **Pin everything:** Rust toolchain, Lean toolchain, solver versions
   (recorded in every report). Bump in its own commit.
7. **Decisions are recorded** in `docs/adr/`, so a future maintainer can tell
   what was deliberate.

## CLI exit codes (stable)
`0` all proved, `10` refuted, `11` unknown, `20` error, `64` usage.
