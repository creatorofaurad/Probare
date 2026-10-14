# Case 218: short-circuit wrong order

Expression: `100 / a > 1 && a != 0`.
The division `100 / a` occurs on the LHS before the check `a != 0`.
When `a == 0`, evaluation of `100 / a` triggers a division by zero error before reaching the RHS guard.
The division safety obligation requires `a != 0`, which is not established.
Outcome: refuted, exit 10.
