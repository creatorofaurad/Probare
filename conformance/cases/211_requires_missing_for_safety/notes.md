# Case 211: requires missing for safety

Function `req_missing(a: u8)` has no requires clause.
Expression `a + 1` requires that `a + 1 <= 255`.
For counterexample `a = 255`, `a + 1 = 256`, overflowing u8.
The arithmetic safety obligation is violated.
Outcome: refuted, exit 10.
