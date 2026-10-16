# Mutation Debt Ledger (Tier 2)

This ledger tracks verified architectural limitations, deferred mutant classifications, and intentional grammar constraints that affect mutation coverage.

---

## 1. Mutable Parameters (`mut` on function arguments)
- **Status:** Syntax Error / Forbidden by Grammar.
- **Affected Mutants:** M32, M45.
- **Rationale:** Allowing `mut` parameters requires formalizing copy-in semantics or pass-by-value shadowing in SSA generation. Until then, parameters are immutable.
- **Remediation Trigger:** If grammar adds `mut` parameter support, update `docs/mutation_equivalents.md` and implement dedicated canaries killing M32 and M45.

---

## 2. Dynamic Heap Allocation
- **Status:** Forbidden (0 bytes dynamic allocation in silicon kernel).
- **Invariants:** All buffers, tensors, and solver streams are statically bounded or stack-allocated.

---

## 3. Simultaneous Solver Differential Timeouts
- **Status:** Subprocess timeout bounded at 5s per solver invocation.
- **Affected Mutants:** M56, M57, M58 (solver result aggregation and fallback logic).
- **Killer Suites:** Covered by unit tests in `probare-verdict` and integration tests with synthetic backend mocks.

---

## 4. Replay Fuel Exhaustion on Deep Loops
- **Status:** Fuel bound is `DEFAULT_REPLAY_FUEL = 1_000_000`.
- **Affected Mutants:** Replay step limits and fuel decrement checks.
- **Remediation:** Loops with large bounds will yield `PossibleViolation(NotAttempted)` if fuel expires before counterexample reproduction.

---

## 5. T5 LLVM IR frontend lowering mutants (M110..M114)

- **Mechanism:** `mutant!` wrappers in `crates/probare-llvm/src/lower.rs`.
- **Killer suite:** `tests:probare-llvm` (C-path conformance, `conformance-c/cases/34x_*`).
- **Mutants:** M110 (drop AddNsw), M111 (drop DivZero for sdiv), M112 (drop
  ShiftRange for shl), M113 (drop NegMin), M114 (drop predecessor path
  condition from edge conditions).
- **Status:** All killed by the spike canaries (341/343/345/347 refuted, and
  342/344/346 proved, flip when the corresponding mutant is active). No
  equivalent mutants.

## 6. T7 loop unwinding mutants (M115..M117)

- **Mechanism:** `mutant!` wrappers in `crates/probare-llvm/src/lower.rs` (Unwind
  obligation) and `crates/probare-llvm/src/verify.rs` (bound_insufficient cap).
- **Killer suite:** `tests:probare-llvm` (C-path conformance `348_loop` and the
  `unroll_tests` I1 property both flip a parameter loop to PROVED / REFUTED).
- **Mutants:** M115 (drop the Unwind obligation), M116 (Unwind goal `True`),
  M117 (drop the bound_insufficient cap for an unproved Unwind).
- **Status:** All killed. No equivalent mutants.

## 7. T8 memory-model mutants (M118..M120)

- **Mechanism:** `mutant!` wrappers in `crates/probare-llvm/src/lower.rs`
  (Oob on load/store, Uninit on load, OobGep on inbounds gep).
- **Killer suite:** `tests:probare-llvm` (conformance-c 460/462 flip a
  refuted case to PROVED when the obligation is dropped).
- **Mutants:** M118 (drop Oob), M119 (drop Uninit), M120 (drop OobGep).
- **Status:** All killed. No equivalent mutants.

## 8. Lane G Feature Mutants (M300..M303)

- **M300:** `crates/probare-evidence/src/lib.rs` (skip writing results.json). Killed in `crates/probare-cli/tests/g_t13_evidence.rs`.
- **M301:** `crates/probare-assume/src/lib.rs` (bypass min > max range check). Killed in `crates/probare-cli/tests/g_t10_assumptions.rs`.
- **M302:** `crates/probare-llvm/src/labels.rs` (reverse sorting order of obligation labels). Killed in `crates/probare-llvm/tests/g_t6_labels.rs`.
- **M303:** `crates/probare-llvm/src/debuginfo.rs` (fabricate fake location when missing). Killed in `crates/probare-llvm/tests/g_t11_debuginfo.rs`.
- **Status:** All killed, 0 survivors.

