# Case 217: short-circuit RHS safety

Expression: `a != 0 && 100 / a > 1`.
The division `100 / a` has a safety obligation: divisor must not be zero (`a != 0`).
Because `&&` is short-circuiting, the RHS is only evaluated when the LHS `a != 0` is true.
Thus the division safety condition `a != 0` is guarded by the LHS condition `a != 0`.
The safety VC holds under short-circuit semantics.
Outcome: proved, exit 0.
