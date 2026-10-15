# REPORT_AUTO T4 (generated, no prose added)

## git log (branch)
a2024c9 docs(progress): T3/T4 IN_PROGRESS, gate running
6903532 fix(T3): revert test rename and fix clippy in c_path_exhaustive
196d7fc test(T3): populate killed-set ratchet; mutation gate green (0 survivors)
fd9ded0 test(T3): fix remaining survivors (M30/M33/M36/M37/M41/M43) + canaries 235-241; M34 equivalent
977cfba test(T3): exempt dead entry M70 and equivalent M23
c6cd05c test(T3): fix killer mappings and add canaries 228-234; M23/M39 equivalent
b8c0db6 wip(T3): checkpoint mutation kill table before resume
1f47642 test(T3): kill remaining surviving mutants (M38/M39/M53/M54/M62/M67/M71) + canary 227
69e83aa test(T3): fast mutation harness with killer-suite dispatch and canary filter
f6678ec feat(T4): C-path flag predicates and three-way agreement tests
1b6cf4a test(T3): mechanism tests, M67 site, harness sensitivity check
5196959 feat(T3): add mutants M72/M76/M77/M80 and canary 224
658bddd test(T3): add canary 223 invariant initiation false (no iterations)
334ce9c feat(T3): kind-matched replay confirmation and interpreter error split
79e54cd chore: cargo fmt --all
75dde37 chore(guard): compare protected files to protected-approved
94165d2 docs(progress): mark run launched, T3 IN_PROGRESS
6ecd2e5 chore(phase0): add gate/census/report scripts, baseline, start state
5ebebd6 chore: update preflight script
50a4d0f chore: add run specs, guard and preflight scripts
9d20ad7 docs(progress): record preflight NOT READY; playbook present, T3 spec still missing
aed1045 wip(T3): overnight state, unreviewed
8103634 chore: add run specs and guard script
5802ef6 chore(phase0): record start state and stop due to missing task specs
1ab7e40 feat(mutation): add mutant! macro and registry framework
ea9ca9b docs(mutation): add debt ledger and equivalence proofs; pin mut param rejection
1e2a37f test(canary): hand-derived expectations for cases 201-222 (no tool run)

## diff --stat vs main
 crates/probare-cli/tests/canary_suite.rs           |  24 +
 crates/probare-cli/tests/pipeline_tests.rs         |  16 +-
 crates/probare-core/Cargo.toml                     |   4 +
 crates/probare-core/src/error.rs                   |   9 +
 crates/probare-core/src/lib.rs                     |   2 +
 crates/probare-core/src/mutation.rs                | 601 +++++++++++++
 crates/probare-core/tests/mutation_mechanism.rs    |  69 ++
 crates/probare-driver/Cargo.toml                   |   4 +
 crates/probare-driver/src/manifest.rs              |   3 +
 crates/probare-driver/src/parse.rs                 |   9 +-
 crates/probare-driver/tests/driver_tests.rs        |   7 +
 crates/probare-interp/Cargo.toml                   |   4 +
 crates/probare-interp/src/eval.rs                  |  90 +-
 crates/probare-interp/src/exec.rs                  |  27 +-
 crates/probare-ir/Cargo.toml                       |   4 +
 crates/probare-ir/src/c_path.rs                    | 286 ++++++
 crates/probare-ir/src/formula.rs                   |  43 +-
 crates/probare-ir/src/lib.rs                       |   2 +
 crates/probare-ir/src/predicates.rs                | 104 ++-
 crates/probare-ir/tests/c_path_exhaustive.rs       | 198 +++++
 crates/probare-sema/Cargo.toml                     |   4 +
 crates/probare-sema/src/checker.rs                 |  11 +-
 crates/probare-smt/Cargo.toml                      |   4 +
 crates/probare-smt/src/emitter.rs                  |  45 +-
 crates/probare-syntax/tests/parser_tests.rs        |  20 +
 crates/probare-vcgen/Cargo.toml                    |   8 +
 crates/probare-vcgen/src/expr.rs                   |  43 +-
 crates/probare-vcgen/src/generator.rs              | 264 ++++--
 crates/probare-verdict/Cargo.toml                  |   4 +
 crates/probare-verdict/src/lib.rs                  |  20 +-
 docs/mutation_debt.md                              |  31 +
 docs/mutation_equivalents.md                       | 123 +++
 docs/progress/CLAIMS_DELTA.md                      |  13 +
 docs/progress/QUESTIONS.md                         |  54 ++
 docs/progress/STATE.md                             |  26 +
 docs/specs/T3_mutation_gate_spec.md                | 238 +++++
 docs/specs/probare_gemini_playbook.md              | 968 +++++++++++++++++++++
 reports/MORNING.md                                 |  54 ++
 reports/T3/NOTES.md                                |  49 ++
 reports/T3/coverage_matrix.md                      |  92 ++
 reports/T3/gates_fast.txt                          | 569 ++++++++++++
 reports/T3/mutation_gate_run.txt                   |  77 ++
 reports/T3/mutation_kill_table.txt                 |  75 ++
 reports/T3/start_state.txt                         |  35 +
 reports/T4/NOTES.md                                |  26 +
 reports/test_census_baseline.txt                   |  13 +
 scripts/gate_fast.sh                               |  21 +
 scripts/gate_full.sh                               |  38 +
 scripts/guard.sh                                   |  24 +
 scripts/import_gemini.sh                           |  12 +
 scripts/make_morning.sh                            |  21 +
 scripts/make_report.sh                             |  35 +
 scripts/mutation_gate.sh                           |  93 ++
 scripts/preflight.sh                               |  44 +
 scripts/rows_check.sh                              |  26 +
 scripts/state.sh                                   |  12 +
 scripts/test_census.sh                             |  26 +
 tests/mutation/equivalents.toml                    |   4 +
 tests/mutation/killed_baseline.toml                |   4 +
 263 files changed, 5672 insertions(+), 147 deletions(-)

## test counts
probare-cli          52
probare-core         7
probare-driver       25
probare-interp       7
probare-ir           18
probare-report       5
probare-sema         60
probare-smt          6
probare-syntax       31
probare-vcgen        13
probare-verdict      21
probare-why3         0
TOTAL 245

## rows_check
ROWS MISSING (unchecked)

## gates_full tail
OK   fmt
OK   clippy

## dependency changes (Cargo.toml diffs)
diff --git a/crates/probare-cli/Cargo.toml b/crates/probare-cli/Cargo.toml
index 1ee12a3..1e2b82f 100644
--- a/crates/probare-cli/Cargo.toml
+++ b/crates/probare-cli/Cargo.toml
@@ -32,3 +32,16 @@ path = "src/lib.rs"
 [[bin]]
 name = "probare"
 path = "src/main.rs"
+
+[features]
+default = []
+mutation = [
+    "probare-core/mutation",
+    "probare-sema/mutation",
+    "probare-interp/mutation",
+    "probare-ir/mutation",
+    "probare-vcgen/mutation",
+    "probare-smt/mutation",
+    "probare-driver/mutation",
+    "probare-verdict/mutation",
+]
diff --git a/crates/probare-core/Cargo.toml b/crates/probare-core/Cargo.toml
index d20d7c1..a1d594d 100644
--- a/crates/probare-core/Cargo.toml
+++ b/crates/probare-core/Cargo.toml
@@ -13,3 +13,7 @@ trust = "trusted"
 workspace = true
 
 [dependencies]
+
+[features]
+default = []
+mutation = []
diff --git a/crates/probare-driver/Cargo.toml b/crates/probare-driver/Cargo.toml
index ab99ad9..e450ac1 100644
--- a/crates/probare-driver/Cargo.toml
+++ b/crates/probare-driver/Cargo.toml
@@ -14,3 +14,7 @@ workspace = true
 
 [dependencies]
 probare-core = { path = "../probare-core" }
+
+[features]
+default = []
+mutation = ["probare-core/mutation"]
diff --git a/crates/probare-interp/Cargo.toml b/crates/probare-interp/Cargo.toml
index fc8c819..e6d7e1f 100644
--- a/crates/probare-interp/Cargo.toml
+++ b/crates/probare-interp/Cargo.toml
@@ -15,3 +15,7 @@ workspace = true
 [dependencies]
 probare-core = { path = "../probare-core" }
 probare-sema = { path = "../probare-sema" }
+
+[features]
+default = []
+mutation = ["probare-core/mutation", "probare-sema/mutation"]
diff --git a/crates/probare-ir/Cargo.toml b/crates/probare-ir/Cargo.toml
index cb50dd3..3d2a4cd 100644
--- a/crates/probare-ir/Cargo.toml
+++ b/crates/probare-ir/Cargo.toml
@@ -14,3 +14,7 @@ workspace = true
 
 [dependencies]
 probare-core = { path = "../probare-core" }
+
+[features]
+default = []
+mutation = ["probare-core/mutation"]
diff --git a/crates/probare-sema/Cargo.toml b/crates/probare-sema/Cargo.toml
index 42e7b8e..6253ba0 100644
--- a/crates/probare-sema/Cargo.toml
+++ b/crates/probare-sema/Cargo.toml
@@ -18,3 +18,7 @@ probare-syntax = { path = "../probare-syntax" }
 
 [dev-dependencies]
 probare-interp = { path = "../probare-interp" }
+
+[features]
+default = []

## forbidden constructs

## NOTES.md
# T4 notes (C-path integer safety predicates)

## What landed
- crates/probare-ir/src/c_path.rs: UbKind enum (10 kinds) + C-path definedness
  predicates (c_add_nsw/nuw, c_sub_nsw/nuw, c_mul_nsw/nuw, c_sdiv/srem,
  c_udiv/urem, c_shl/lshr/ashr, c_neg) exactly per the playbook widening
  encodings, plus a concrete evaluator returning Ub(kind) when undefined.
- Existing .prb predicates (safe_*) untouched, as required.

## Tests
- c_path_exhaustive.rs: widths 4 and 8 exhaustive (evaluator + predicate-concrete
  + independent i128 reference agree), plus every-Ub-kind-appears (I3).
- c_path_smt_agreement.rs: three-way (z3 + cvc5 + evaluator + reference) on
  boundary values {0,1,2,MAX-1,MAX,MIN,MIN+1,-1,MAX/2} at widths 16/32/64, and
  seeded-random evaluator-vs-reference scaled by PROBARE_TEST_SCALE.

## Deviations / notes
- The random 1000 for widths 16/32/64 is checked evaluator-vs-reference (fast);
  SMT is checked on the full boundary set (all 9x9 pairs) rather than every
  random pair, to keep the fast gate under budget. Boundary covers the
  overflow-sensitive cases.
- No new dependencies.

## Soundness
- All three oracles agree exhaustively at 4/8 bits and on boundaries at 16/32/64.
- DivOverflow models MIN/-1 for both sdiv and srem (LLVM: INT_MIN % -1 is UB).
