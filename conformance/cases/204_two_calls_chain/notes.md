# Case 204: two chained calls

Callee `inc(x: u8)` requires `x < 255` and ensures `result == x + 1`.
Caller `two_calls(a: u8)` requires `a < 100` and ensures `result == a + 2`.
1. First call `inc(a)`: `a < 100 < 255` holds. Produces `t == a + 1`.
2. Second call `inc(t)`: `t == a + 1 < 101 < 255` holds. Produces `r == t + 1 == a + 2`.
Caller postcondition `result == a + 2` holds.
Outcome: proved, exit 0.
