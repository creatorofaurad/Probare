# REPORT_AUTO T13 (generated, no prose added)

## git log (branch)
315d0e8 feat(T13): clean up formatting, row tags, and register M300 kill ratchet
e3f255d wire(T13): wire --export-evidence and --check-evidence flags into probare check
2493dcb feat(T13): implement content-addressed evidence pack and verification
67dd500 test(T13): verify g_t13_evidence compiles and is properly RED
e8b9e5b test(T13): tests-red for evidence export and check
bfceb00 test(T13): independent canaries in range 620-639 (no tool run)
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
 crates/probare-smt/Cargo.toml                      |   4 +
 crates/probare-smt/src/emitter.rs                  |  45 +-
 crates/probare-syntax/tests/parser_tests.rs        |  20 +
 crates/probare-vcgen/Cargo.toml                    |   8 +
 crates/probare-vcgen/src/expr.rs                   |  43 +-
 crates/probare-vcgen/src/generator.rs              | 264 ++++--
 crates/probare-verdict/Cargo.toml                  |   4 +
 crates/probare-verdict/src/lib.rs                  |  20 +-
 docs/mutation_debt.md                              |  31 +
 docs/mutation_equivalents.md                       | 133 +++
 docs/progress/CLAIMS_DELTA.md                      |  13 +
 docs/progress/LANES.md                             |   4 +
 docs/progress/QUESTIONS.md                         |  56 ++
 docs/progress/STATE.md                             |  26 +
 docs/progress/STATE_G.md                           |  11 +
 docs/progress/STATE_H.md                           |  12 +
 docs/progress/TEST_RENAMES.txt                     |   3 +
 docs/specs/T3_mutation_gate_spec.md                | 238 +++++
 docs/specs/probare_gemini_playbook.md              | 968 +++++++++++++++++++++
 docs/specs/rows/T13.txt                            |  41 +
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
 335 files changed, 9500 insertions(+), 149 deletions(-)

## test counts
probare-cli          57
probare-core         8
probare-driver       25
probare-evidence     3
probare-interp       7
probare-ir           18
probare-report       5
probare-sema         62
probare-smt          6
probare-syntax       31
probare-vcgen        13
probare-verdict      21
probare-why3         0
TOTAL 256

## rows_check
rows: OK

## gates_full tail
M61 | MISMATCH
M62 | MISMATCH
M63 | MISMATCH
M64 | MISMATCH
M65 | MISMATCH
M66 | MISMATCH
M67 | MISMATCH
M68 | MISMATCH
M69 | MISMATCH
M71 | MISMATCH
M72 | FALSE_PROVED
M76 | FALSE_PROVED
M77 | FALSE_PROVED
M80 | MISMATCH
M300 | MISMATCH

## dependency changes (Cargo.toml diffs)
diff --git a/crates/probare-cli/Cargo.toml b/crates/probare-cli/Cargo.toml
index 1ee12a3..79a9ed3 100644
--- a/crates/probare-cli/Cargo.toml
+++ b/crates/probare-cli/Cargo.toml
@@ -24,6 +24,7 @@ probare-why3 = { path = "../probare-why3" }
 probare-driver = { path = "../probare-driver" }
 probare-verdict = { path = "../probare-verdict" }
 probare-report = { path = "../probare-report" }
+probare-evidence = { path = "../probare-evidence" }
 
 [lib]
 name = "probare_cli"
@@ -32,3 +33,17 @@ path = "src/lib.rs"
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
+    "probare-evidence/mutation",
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
diff --git a/crates/probare-evidence/Cargo.toml b/crates/probare-evidence/Cargo.toml
new file mode 100644
index 0000000..c26c2cb
--- /dev/null
+++ b/crates/probare-evidence/Cargo.toml
@@ -0,0 +1,18 @@
+[package]
+name = "probare-evidence"
+description = "Content-addressed verification records and offline evidence checker"
+version.workspace = true
+edition.workspace = true
+rust-version.workspace = true
+publish.workspace = true
+
+[lints]
+workspace = true
+
+[dependencies]
+probare-core = { path = "../probare-core" }
+probare-report = { path = "../probare-report" }
+probare-verdict = { path = "../probare-verdict" }
+
+[features]
+mutation = ["probare-core/mutation"]
diff --git a/crates/probare-interp/Cargo.toml b/crates/probare-interp/Cargo.toml
index fc8c819..e6d7e1f 100644

## forbidden constructs

## NOTES.md
# T13 Notes & Derivation

## Overview
Task T13 implements the content-addressed verification evidence pack generation and offline re-verification engine.
- CLI flags: `--export-evidence <dir>` and `--check-evidence <dir>`.
- Invariant compliance: zero dynamically calculated timestamps, no hostnames, usernames, or absolute paths in `manifest.json`.
- Strict canonical JSON formatting: keys sorted lexicographically, no insignificant whitespace, integer numbers only.
- Cryptographic integrity: pure standard-library SHA-256 implementation (FIPS PUB 180-4 compliant).
- Offline re-verification: `--check-evidence <dir>` checks all file hashes against manifest and verifies SMT query replay against expected outcomes.
- Tamper detection: any bit flip or alteration in manifest or referenced inputs causes immediate error exit.

## Conformance Canaries
8 independent hand-derived canaries authored in range 620-639:
- `conformance/cases/620_evidence_add_guarded` (PROVED)
- `conformance/cases/621_evidence_add_unguarded` (REFUTED)
- `conformance/cases/622_evidence_abs_i8_min` (REFUTED)
- `conformance/cases/623_evidence_mult_overflow` (REFUTED)
- `conformance/cases/624_evidence_div_zero` (REFUTED)
- `conformance/cases/625_evidence_bitwise_identity` (PROVED)
- `conformance/cases/626_evidence_shift_bounds` (PROVED)
- `conformance/cases/627_evidence_branch_guarded` (PROVED)

## Mutation Testing
- Mutant `M300` injected into `crates/probare-evidence/src/lib.rs` (skips writing `results.json` during export).
- Registered in `crates/probare-core/src/mutation_g.rs`.
- Killed by test `ind_t13_oracle_m300_kill` in `crates/probare-cli/tests/g_t13_evidence.rs`.
- Ratchet recorded in `tests/mutation/killed_baseline_G.toml`: `ids = ["M300"]`.
- Surviving mutants: 0.
