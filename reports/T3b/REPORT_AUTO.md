# REPORT_AUTO T3b (generated, no prose added)

## git log (branch)
77d7465 feat(T3b): inject and kill mutants M78, M91..M95, M104..M109
c761de8 feat(T3b): inject and kill vcgen mutants M73..M75, M81..M87, M89, M90, M96, M97
c186b57 feat(T3b): inject and kill consensus/driver mutants M98..M103
ac6884e chore(T3b): initialize T3b state and baseline
03b5289 chore(L0e): LANES.md, mark QUESTIONS Q1/Q2 RESOLVED
ab382ae chore(L0b): split registry into mutation_g.rs; unified all_mutants(); gate reads both slices + killed-ratchet
f2f5ee6 chore(L0a): lane-aware scripts and per-lane state/baseline/mutation files
1d0ad30 chore(L0d): M23/M34 equivalence tests, M39 caveat, remove dead M70, mutant-off side-effect test
bb799bc chore(Q0a): honest test rename, guard rename exception, census baseline 245
a738916 docs(T4): state DONE_UNREVIEWED; MORNING.md
cea00c0 docs(T3,T4): reports and state (T3 DONE_UNREVIEWED)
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
 crates/probare-smt/src/emitter.rs                  |  76 +-
 crates/probare-smt/tests/emitter_tests.rs          |  39 +
 crates/probare-syntax/tests/parser_tests.rs        |  20 +
 crates/probare-vcgen/Cargo.toml                    |   8 +
 crates/probare-vcgen/src/expr.rs                   |  64 +-
 crates/probare-vcgen/src/generator.rs              | 373 +++++---
 crates/probare-vcgen/tests/wp_rules_handworked.rs  | 315 +++++++
 crates/probare-verdict/Cargo.toml                  |   4 +
 crates/probare-verdict/src/lib.rs                  | 101 ++-
 docs/mutation_debt.md                              |  31 +
 docs/mutation_equivalents.md                       | 133 +++
 docs/progress/CLAIMS_DELTA.md                      |  13 +
 docs/progress/LANES.md                             |   4 +
 docs/progress/QUESTIONS.md                         |  56 ++
 docs/progress/STATE.md                             |  26 +
 docs/progress/STATE_G.md                           |  12 +
 docs/progress/STATE_H.md                           |  12 +
 docs/progress/TEST_RENAMES.txt                     |   3 +
 docs/specs/T3_mutation_gate_spec.md                | 238 +++++
 docs/specs/probare_gemini_playbook.md              | 968 +++++++++++++++++++++
 reports/MORNING.md                                 |  38 +
 reports/T3/NOTES.md                                |  49 ++
 reports/T3/REPORT_AUTO.md                          | 262 ++++++
 reports/T3/coverage_matrix.md                      |  92 ++
 reports/T3/determinism.txt                         |   3 +
 reports/T3/gates_fast.txt                          | 527 +++++++++++
 reports/T3/gates_full.txt                          | 604 +++++++++++++
 reports/T3/gates_full_run.txt                      |   6 +
 reports/T3/mutation_gate_run.txt                   |  77 ++
 reports/T3/mutation_kill_table.txt                 |  75 ++
 reports/T3/start_state.txt                         |  35 +
 reports/T4/NOTES.md                                |  26 +
 reports/T4/REPORT_AUTO.md                          | 226 +++++
 reports/T4/determinism.txt                         |   3 +
 reports/T4/gates_fast.txt                          | 526 +++++++++++
 reports/T4/gates_full.txt                          | 604 +++++++++++++
 reports/T4/gates_full_run.txt                      |   6 +
 reports/T4/mutation_kill_table.txt                 |  75 ++
 reports/own/bundle.txt                             | 355 ++++++++
 reports/own/clippy.txt                             |   1 +
 reports/own/fmt.txt                                |   0
 reports/own/tests.txt                              |  81 ++
 reports/test_census_baseline_G.txt                 |  13 +
 reports/test_census_baseline_H.txt                 |  13 +
 scripts/gate_fast.sh                               |  21 +
 scripts/gate_full.sh                               |  38 +
 scripts/guard.sh                                   |  32 +
 scripts/import_gemini.sh                           |  12 +
 scripts/make_morning.sh                            |  24 +
 scripts/make_report.sh                             |  35 +
 scripts/mutation_gate.sh                           | 114 +++
 scripts/preflight.sh                               |  44 +
 scripts/rows_check.sh                              |  26 +
 scripts/state.sh                                   |  14 +
 scripts/test_census.sh                             |  28 +
 tests/mutation/equivalents_G.toml                  |   4 +
 tests/mutation/equivalents_H.toml                  |   4 +
 tests/mutation/killed_baseline_G.toml              |   5 +
 tests/mutation/killed_baseline_H.toml              |   4 +
 290 files changed, 9556 insertions(+), 226 deletions(-)

## test counts
probare-cli          52
probare-core         8
probare-driver       28
probare-interp       10
probare-ir           22
probare-report       5
probare-sema         62
probare-smt          10
probare-syntax       31
probare-vcgen        27
probare-verdict      24
probare-why3         0
TOTAL 279

## rows_check
ROWS MISSING (unchecked)

## gates_full tail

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
+        let arr = Value::Array(vec![Value::new_int(IntTy::U8, 10).unwrap()]); // len 1
+        vt_env.insert_var(VarId(0), Value::Array(vec![Value::new_int(IntTy::U8, 10).unwrap()]));
+        env.insert("x".into(), Value::new_int(IntTy::U8, 0).unwrap());
+    let val = probare_ir::eval_term(&term, &empty_env).unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let assert_vc = vcs.iter().find(|o| o.label == "assert:cond").unwrap();
+    let preserve = vcs.iter().find(|o| o.label == "loop:preserve_and_decrease").unwrap();
+    let preserve = vcs.iter().find(|o| o.label == "loop:preserve_and_decrease").unwrap();
+    let preserve = vcs.iter().find(|o| o.label == "loop:preserve_and_decrease").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();
+    let post = vcs.iter().find(|o| o.label == "ensures:post").unwrap();

## NOTES.md
(no NOTES.md)
