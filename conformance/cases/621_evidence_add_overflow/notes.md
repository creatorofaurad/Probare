# 621_evidence_add_overflow

## Spec Row
T13.R001, T13.R010: Refuted verification baseline for evidence export.

## Hand Derivation
- 200 + 100 = 300 > 255 (u8 overflow).
- Solver produces counterexample model {a: 200, b: 100}.
- Replay confirms violation.
- Outcome: refuted. Exit: 10.
