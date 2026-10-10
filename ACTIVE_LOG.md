# Probare Active Execution Log

## Current Status
- **Date/Time**: 2026-10-10
- **Operator**: Charles
- **Active Module**: M1 (`probare-syntax` / `probare-syntax`)
- **Current Trust Tier**: trusted
- **Soundness Baseline**: 100% Green, no unsafe, no unwrap in trusted paths.
- **Pending Ruling**: Dependency approval for ADR 0005 (`chumsky = "=0.9.3"`).

## Module Pipeline & State Register
| Module | Crate | Role | Trust | Status |
|---|---|---|---|---|
| Core | `probare-core` | types, bounds, errors, spans | trusted | IMPLEMENTED & VERIFIED |
| Verdict | `probare-verdict` | combine(), ProvedToken, outcome table | trusted | IMPLEMENTED & VERIFIED |
| M3 | `probare-interp` | reference interpreter, execution oracle, replay engine | trusted | IMPLEMENTED & VERIFIED (6 unit tests) |
| M2 IR | `probare-sema` | typed AST/IR definitions | trusted | IMPLEMENTED (ir.rs) |
| M1 | `probare-syntax` | parser, AST (chumsky) | trusted | STUB |
| M2 Sema | `probare-sema` | type checker, typed AST generator | trusted | STUB |
| M4 | `probare-vcgen` | weakest-precondition generator | trusted | STUB |
| M4/M5 | `probare-ir` | logic IR | untrusted | STUB |
| M5 | `probare-why3` | WhyML emitter | untrusted | STUB |
| M5 | `probare-smt` | SMT-LIB direct cross-check | untrusted | STUB |
| M6 | `probare-driver` | solver process runner (z3, cvc5) | untrusted | STUB |
| M7 | wiring | end-to-end integration | trusted/untrusted | STUB |
| M8 | `probare-report` / `probare-cli` | JSON/SARIF output, CLI check | untrusted | STUB |

## M3 (probare-interp) Architecture & Invariants
- **Spec Section**: §3 (State, Error States, Casts, Correctness, Execution).
- **Zero dynamic dependency rule**: Standard library only (ADR 0004).
- **Values (`Value`)**:
  - `Bool(bool)`
  - `Int(IntTy, i128)`: exact value checked via `IntTy::contains(v)`.
  - `Array(Vec<Value>)`: value copy semantics, non-array scalar element values.
  - `Unit`: void returns.
- **Errors (`RuntimeError`)**:
  - `Overflow`: arithmetic +, -, * out of bounds; unary `-` out of bounds; `MIN / -1`; invalid cast `e as T`.
  - `DivZero`: `/` or `%` with divisor == 0.
  - `ShiftRange`: shift operand `< 0` or `>= bit_width`.
  - `OutOfBounds`: array index `< 0` or `>= N`.
  - `AssertFail`: assertion expression evaluates to false.
- **Control Flow / Execution**:
  - Environment: lexical frames / variable bindings (`Env`).
  - Expression evaluation (`eval_expr`): supports all arithmetic, bitwise, boolean short-circuiting, casts, arrays, spec-only `result`, `old`, `==>`, `forall`, `exists`.
  - Statement execution (`exec_block`): `Let`, `Assign` (scalars & array index), `If`, `While` (with invariant checks and decreasing metric validation), `Assert`, `Return`.
  - Model replay (`replay_fn`): Replay entry environment against function contracts (`requires`, `ensures`), returning `ReplayOutcome` (`Success`, `PreconditionViolated`, `PostconditionViolated`, `Error(RuntimeError)`, `DecreasesViolated`).
- **Unit Verification**:
  - `arithmetic_overflow_and_div_zero`: verified `255u8 + 1`, `5 / 0`, and `i8::MIN / -1`.
  - `shift_range_error`: verified `1u8 << 8`.
  - `test_add_guarded_conformance_replay`: verified valid inputs (120) and precondition rejection.
  - `test_add_unguarded_counterexample_overflow`: verified counterexample model triggering `Overflow`.
  - `test_abs_i8_min_counterexample_overflow`: verified `abs(-128)` triggering `Overflow`.

## Verification Trail
- `cargo fmt --all`: PASS
- `cargo clippy --workspace --all-targets -- -D warnings`: PASS
- `cargo test --workspace`: PASS (18 tests green)
- `tools/check-lean-clean.sh`: PASS

## Step S0a: Spec Structure Restoration
- **Status**: IMPLEMENTED, tests pass, UNREVIEWED.
- **Changes**:
  - `crates/probare-core/src/lib.rs`: Bump `SPEC_VERSION` to `0.1.3-draft`.
  - `spec/CHANGELOG.md`: Added `0.1.3-draft` header.
  - `spec/v0/SPEC.md`: Restored `## 3. Semantics` heading, added `### 4.2 Weakest-precondition rules` and `### 4.3 Obligations and contracts`.
- **Decisions**: Structural alignment with Charles's approved spec layout.
- **OPEN QUESTIONS**: None for S0a.

## Step S0b: Safety Rules Amendments
- **Status**: IMPLEMENTED, tests pass, UNREVIEWED.
- **Changes**:
  - `spec/v0/SPEC.md`: Added safety conditions for `forall` and `exists` bounded ranges, `old(e)`, `result`, and absorbing evaluation error semantics in §3.1 and §4.1.
  - `spec/CHANGELOG.md`: Documented S0b changes.
- **Decisions**: Preserved soundness-critical pre-approved definitions verbatim.
- **OPEN QUESTIONS**: None for S0b.

## Step S0c: M2 Rulings Codification
- **Status**: IMPLEMENTED, tests pass, UNREVIEWED.
- **Changes**:
  - `spec/v0/SPEC.md`: Codified Rulings 1, 2, 4, 8, 9 into §2.3, and Rulings 3, 5, 6, 7, 10, 13, 14 into §2.2.
  - `spec/CHANGELOG.md`: Documented S0c changes.
- **Decisions**: Preserved rulings verbatim per Charles's specification.
- **OPEN QUESTIONS**: None for S0c.

## Step S0d: Obligations and Contracts Specification
- **Status**: IMPLEMENTED, tests pass, UNREVIEWED.
- **Changes**:
  - `spec/v0/SPEC.md`: Added §4.3 covering Pre_f, Post_f, Q_end, wp rules, calls with Assume_g, loop obligations with fresh v0, obligation labeling, extend-and-compare safety predicates, and quantifier translations.
  - `spec/CHANGELOG.md`: Documented S0d changes.
- **Decisions**: Soundness-critical pre-approved definitions incorporated verbatim.
- **OPEN QUESTIONS**: None for S0d.
