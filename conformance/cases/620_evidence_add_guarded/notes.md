# 620_evidence_add_guarded

## Spec Row
T13.R001, T13.R036: Proved verification baseline for evidence export.

## Hand Derivation
- Pure addition guarded by precondition a <= 100, b <= 100.
- S(a) + S(b) <= 200 <= 255.
- Both Z3 and cvc5 return Unsat on negated postcondition and safety checks.
- Outcome: proved. Exit: 0.
