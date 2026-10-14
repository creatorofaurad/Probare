# Case 202: call same name both caller and callee

Callee `h(a: u8)` requires `a <= 250` and ensures `result == a + 1`.
Caller `k(a: u8)` requires `a <= 200` and ensures `result == a + 2`.
Caller body invokes `h(a + 1)`.
- Precondition check at call site: argument is `a + 1`. Since `a <= 200`, `a + 1 <= 201 <= 250`. Holds.
- Postcondition check of caller: `r == (a + 1) + 1 == a + 2`. Ensures `result == a + 2` holds.
All obligations hold -> proved, exit 0.
