# Baseline Freeze and Test Reconciliation

**Date**: 2026-10-13  
**Branch**: `task/T0`  
**Git Commit**: `6457544`  
**Crates in Workspace**: 12 (`probare-core`, `probare-syntax`, `probare-sema`, `probare-ir`, `probare-vcgen`, `probare-smt`, `probare-driver`, `probare-interp`, `probare-verdict`, `probare-report`, `probare-why3`, `probare-cli`)

---

## 1. Git State

### `git status`
```
On branch task/T0
Untracked files:
  (use "git add <file>..." to include in what will be committed)
	conformance/cases/004_call_swap_capture/
	conformance/cases/005_call_precondition_capture/
	conformance/cases/006_call_postcondition_used/
	conformance/cases/007_loop_invariant_not_preserved/
	conformance/cases/008_bool_variable_assignment/
	conformance/cases/009_bool_variable_assignment_wrong/
	conformance/cases/010_short_circuit_guard/
	conformance/cases/011_short_circuit_wrong_order/
	tools/add-canaries.sh

nothing added to commit but untracked files present (use "git add" to track)
```

### `git branch -vv`
```
  chore/rename-forge-to-probare 650bfbd test(syntax): add independent adversarial parser tests
  m1/parser                     650bfbd [origin/m1/parser: ahead 2] test(syntax): add independent adversarial parser tests
  m2/sema                       0d8d035 [origin/m2/sema] docs(spec): amend SPEC.md to 0.1.2-draft with short-circuit semantics and safety rules (Rulings 11 and 12)
  main                          8d8cf49 [origin/main: behind 1] docs(adr): propose ADR 0005 for chumsky parser dependency
  overnight/build               6457544 [origin/overnight/build: ahead 8] docs(report): update passing test count to 187
  scratch/mutation-check        650bfbd test(syntax): add independent adversarial parser tests
* task/T0                       6457544 docs(report): update passing test count to 187
```

### `git log --oneline -n 15`
```
6457544 docs(report): update passing test count to 187
c0794a4 style: format newly added driver, smt, vcgen, and test code
1694fdc feat(vcgen,report): ensure >=1 obligation per function, add vacuity check with report flag
582de27 fix(driver): replace /usr/bin/kill with try_wait and child.kill, add threaded 16MiB capped reading
164d7a4 feat(driver,smt): implement two-phase SMT queries, array counterexample parsing, and strict unsat
1311a56 feat(driver,report): implement solver version manifest check and report recording
26fd0e1 fix(pipeline): map DecreasesViolated to NotReproduced, enforce complete model binding and width match
6f2249a feat(verdict,cli): [SOUNDNESS-CRITICAL] implement aggregate and NoObligations in probare-verdict, replace combine_outcomes
58fe236 docs(report): update test count and list all 3 skipped tests
1e08e94 test: make skipped real-solver tests visible on stderr for morning-check
426f607 refactor(cli): move test finite-domain engine to tests/support
8f1ef2b fix(pipeline,cli): purge unapproved fallback, restore Proved invariant, and add no-solver tests
9ee32fd docs(report): record morning verification audit results
c267aee fix(cli,syntax): build probare binary for morning-check and remove allow attributes in tests
1b02fbb test(mutation): implement Gate 3 mutation suite across showcase programs
```

---

## 2. Test Inventory by Crate and Kind (`cargo test --workspace -- --list`)

| Crate | Unit (in `src/`) | Integration (in `tests/`) | Doc-tests | Total |
|---|---|---|---|---|
| `probare-core` | 6 | 0 | 0 | 6 |
| `probare-syntax` | 0 | 30 | 0 | 30 |
| `probare-sema` | 0 | 60 | 0 | 60 |
| `probare-ir` | 0 | 12 | 0 | 12 |
| `probare-vcgen` | 0 | 13 | 0 | 13 |
| `probare-smt` | 0 | 6 | 0 | 6 |
| `probare-driver` | 0 | 23 | 0 | 23 |
| `probare-interp` | 6 | 0 | 0 | 6 |
| `probare-verdict` | 10 | 0 | 0 | 10 |
| `probare-report` | 0 | 2 | 0 | 2 |
| `probare-why3` | 0 | 0 | 0 | 0 |
| `probare-cli` | 0 | 19 | 0 | 19 |
| **Total** | **22** | **165** | **0** | **187** |

---

## 3. Test Execution and Reconciliation Table (`cargo test -p <crate>`)

Reconciliation explanation:
- Historical commit `6f2249a` had 166 passing tests before overnight additions.
- Adding tests for array parsing, strict unsat, and runner safety brought the count to 187 registered tests.
- When run individually by crate: 184 pass, 3 fail.
- When run with `cargo test --workspace` (with fail-fast by default), execution terminates on the first failing target (`probare-cli`'s `mutation_suite`), yielding 1 passed, 1 failed in that target before stopping.

| Crate | Unit | Integration | Doc | Passed | Failed |
|---|---|---|---|---|---|
| `probare-core` | 6 | 0 | 0 | 6 | 0 |
| `probare-syntax` | 0 | 30 | 0 | 30 | 0 |
| `probare-sema` | 0 | 60 | 0 | 60 | 0 |
| `probare-ir` | 0 | 12 | 0 | 12 | 0 |
| `probare-vcgen` | 0 | 13 | 0 | 13 | 0 |
| `probare-smt` | 0 | 6 | 0 | 6 | 0 |
| `probare-driver` | 0 | 23 | 0 | 21 | 2 |
| `probare-interp` | 6 | 0 | 0 | 6 | 0 |
| `probare-verdict` | 10 | 0 | 0 | 10 | 0 |
| `probare-report` | 0 | 2 | 0 | 2 | 0 |
| `probare-why3` | 0 | 0 | 0 | 0 | 0 |
| `probare-cli` | 0 | 19 | 0 | 18 | 1 |
| **Total** | **22** | **165** | **0** | **184** | **3** |

---

## 4. Failing Tests and Exact Failure Messages

There are exactly 3 failing tests across the workspace:

### 1. `probare-driver` (`tests/driver_tests.rs`)
Test: `test_real_cvc5_if_installed`
```
---- test_real_cvc5_if_installed stdout ----

thread 'test_real_cvc5_if_installed' panicked at crates/probare-driver/tests/driver_tests.rs:212:5:
assertion `left == right` failed
  left: Unknown
 right: Sat(Model { bindings: {} })
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```

### 2. `probare-driver` (`tests/driver_tests.rs`)
Test: `test_real_z3_if_installed`
```
---- test_real_z3_if_installed stdout ----

thread 'test_real_z3_if_installed' panicked at crates/probare-driver/tests/driver_tests.rs:196:5:
assertion `left == right` failed
  left: Unknown
 right: Sat(Model { bindings: {} })
```

*Note on driver failures*: `cvc5` (1.4.2) and `z3` (5.1.0) binaries exist in `~/.local/bin`, but `solver_manifest.toml` only allows Z3 `4.13.0` and cvc5 `1.2.0`. Because the installed versions are not in the allowlist, `probare-driver` returns `Unknown` (to be updated to `ERROR` with reason `solver_unavailable` in Task T1).

### 3. `probare-cli` (`tests/mutation_suite.rs`)
Test: `test_gate3_showcase_golden_cases_all_prove`
```
---- test_gate3_showcase_golden_cases_all_prove stdout ----

thread 'test_gate3_showcase_golden_cases_all_prove' panicked at crates/probare-cli/tests/mutation_suite.rs:24:5:
FATAL: Golden showcase case 'checked_add' must be Proved, got: Unknown(SolverUnknown)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```

*Note on CLI failure*: Since the solver versions are unapproved by `solver_manifest.toml`, the pipeline refuses to return `Proved`, returning `Unknown` instead. The test expected `Proved`.

---

## 5. Line Counts (`wc -l`)

Line counting performed using `wc -l` over Rust source files (`src/**/*.rs` and `tests/**/*.rs`).

| Crate | `src/` lines | `tests/` lines | Total lines |
|---|---|---|---|
| `probare-core` | 267 | 0 | 267 |
| `probare-syntax` | 2148 | 597 | 2745 |
| `probare-sema` | 2158 | 769 | 2927 |
| `probare-ir` | 1471 | 230 | 1701 |
| `probare-vcgen` | 1278 | 556 | 1834 |
| `probare-smt` | 514 | 124 | 638 |
| `probare-driver` | 778 | 375 | 1153 |
| `probare-interp` | 1369 | 0 | 1369 |
| `probare-verdict` | 436 | 0 | 436 |
| `probare-report` | 332 | 101 | 433 |
| `probare-why3` | 4 | 0 | 4 |
| `probare-cli` | 743 | 1725 | 2468 |
| **Total** | **11,498** | **4,477** | **15,975** |
