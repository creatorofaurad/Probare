# Case 205: two chained calls bad postcondition

Callee `inc(x: u8)` requires `x < 255` and ensures `result == x + 1`.
Caller `two_calls_bad(a: u8)` requires `a < 100` and ensures `result == a + 1`.
Two calls increment `a` twice: `r == a + 2`.
The ensures clause claims `result == a + 1`, which fails because `a + 2 != a + 1`.
Outcome: refuted, exit 10.
