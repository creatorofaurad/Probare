# Case 203: call same name bad postcondition

Callee `h(a: u8)` ensures `result == a + 1`.
Caller `k(a: u8)` requires `a <= 200` and ensures `result == a + 1`.
Caller body returns `h(a + 1)`.
The actual return value is `(a + 1) + 1 == a + 2`.
The ensures clause claims `result == a + 1`, which fails because `a + 2 != a + 1`.
Therefore, the function postcondition obligation fails.
Outcome: refuted, exit 10.
