# Case 201: call argument expression capture

Caller `test_expr_capture(b: u8, a: u8)` requires `b == 2` and `a == 5`.
It calls `g(b + 1, a)`.
The callee `g(x, y)` requires `x >= y`.
Under caller inputs:
- argument `x` is `b + 1 = 3`.
- argument `y` is `a = 5`.
Callee precondition requires `3 >= 5`, which is FALSE.
Therefore the call site precondition obligation is violated.
The aggregate outcome is refuted with exit 10.
