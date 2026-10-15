# Questions for the human

## BLOCKING (blocks ALL tasks T3..T15)

### Q1: The task specs are missing — where are docs/specs/?
The entire run is driven by two spec files that do not exist anywhere in the repo:

- `docs/specs/probare_gemini_playbook.md` (Part C: T4..T15, T8b) — MISSING
- `docs/specs/T3_mutation_gate_spec.md` — MISSING

The only spec-like files present are `spec/v0/SPEC.md`, `spec/CHANGELOG.md`,
`spec/README.md` (the .prb language spec), which are NOT the playbook or the
mutation-gate spec.

Per section 7 of the task document: "If docs/specs/ or scripts/guard.sh are
missing, write the question to docs/progress/QUESTIONS.md and stop: do not
invent them." The playbook contains the authoritative logic (truth tables,
state machines, flow graphs, the M01..M71 catalogue with descriptions, and the
mutation-gate mechanism rules in section 2 of the spec). I cannot reconstruct
these from memory and must not invent them, so I stopped.

EXACT QUESTION: Please provide the two spec files (or the correct path they
live at). Where should `docs/specs/probare_gemini_playbook.md` and
`docs/specs/T3_mutation_gate_spec.md` be, and what are their contents / correct
locations?

### Q2: scripts/guard.sh is missing (content was pasted in the task prompt)
The task document states "scripts/guard.sh already exists (committed by the
human); extend nothing in it." The file does not exist (the whole `scripts/`
directory is absent). The guard.sh content WAS pasted verbatim at the end of
the task prompt.

EXACT QUESTION: Should I create `scripts/guard.sh` from the pasted content, or
is it expected to be supplied by you? (Note: this is secondary — Q1 is the hard
blocker; guard.sh alone does not unblock the run.)

## Non-blocking observations (for awareness, no action needed now)

- clang and opt are not installed. These are required starting at T5 (fixture
  generation, though T5 commits .ll fixtures so unit tests don't need clang) and
  at T8b/T9/T15 (mandatory clang at test time). Does not block Phase 0 or T3/T4.
- 12 tracked files carry uncommitted changes from an earlier session's T3 work.
  I did not touch or commit them.
