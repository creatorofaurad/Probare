# Questions for the human

## BLOCKING (blocks all tasks T3..T15)

### Q1: The T3 mutation-gate spec is missing — docs/specs/T3_mutation_gate_spec.md
RESOLVED (commit 50a4d0f): docs/specs/T3_mutation_gate_spec.md now present.
RESOLVED IN PART. The playbook is now present (commit 8103634 "chore: add run
specs and guard script" added docs/specs/probare_gemini_playbook.md, 968 lines,
Part C T0..T15 present). Thank you.

STILL MISSING: `docs/specs/T3_mutation_gate_spec.md` — the FINAL VERSION of the
T3 spec. The playbook's "TASK T3: Mutation harness as a hard gate" (lines
307-354) is present, but the preflight gate requires a SEPARATE file that is
the "final version", recognized by two markers that are NOT in the playbook:

  - the string 'DECISION (from the code audit'
  - the canary name '223_invariant_initiation_false_no_iterations'

I grep'd the playbook and the whole tree: neither marker exists anywhere, and
the separate file does not exist. I cannot reconstruct a spec whose content was
never provided (it contains specific audit decisions and canary names).

EXACT QUESTION: Please provide `docs/specs/T3_mutation_gate_spec.md` (the final
version with the 'DECISION (from the code audit...' text and the
223_invariant_initiation_false_no_iterations canary). It is the authoritative
source for T3's catalogue, mechanism rules, and killer suites.

### Q2: scripts/guard.sh is missing
RESOLVED (commit 50a4d0f): scripts/guard.sh added; now honours docs/progress/TEST_RENAMES.txt.
Its content was pasted verbatim at the end of the original task prompt (the
"these are the tests ->" block), but the file is not in the repo and the
`scripts/` directory does not exist. The human's commit message said "add run
specs and guard script" but only the playbook landed.

EXACT QUESTION: Should I transcribe scripts/guard.sh from the pasted content and
commit it, or will you add it yourself?

## Other items surfaced by preflight (for your review, not mine to fix)

- Working tree is NOT clean: 12 tracked files carry uncommitted changes from an
  earlier session's T3 work (mutation framework). Preflight flags "commit WIP
  first". I have left them untouched; committing/discarding is your call.
- manifest.rs differs from tag t2-accepted by 3 insertions: a
  `mutant!("M60", true, false)` wrapper that treats an unapproved solver version
  as approved. NOTE: the preflight note says the only acceptable change is
  "mutant M62", but the actual change is M60. Per the registry in
  crates/probare-core/src/mutation.rs, M60's declared location IS
  manifest.rs:22 ("Treat unapproved solver version as approved"), while M62
  ("Return Sat on solver timeout") lives in driver.rs:100. So the manifest.rs
  change is M60, consistent with the registry, but it does not match the "M62"
  wording in the preflight note. Flagging for your review.

## Non-blocking observations

- clang and opt are not installed (WARN). Needed from T5 (fixtures) and at test
  time for T8b/T9/T11/T15. Not needed for Phase 0 / T3 / T4.
