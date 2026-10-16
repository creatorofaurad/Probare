# 623_evidence_sub_underflow

## Spec Row
T13.R010: Results record carrying solver refutation answers.

## Hand Derivation
- 10 < 20 leads to unsigned underflow.
- Solvers find SAT for underflow obligation.
- Outcome: refuted. Exit: 10.
