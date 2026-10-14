# Case 207: call in branch bad postcondition

Callee `inc(x: u8)` requires `x < 255` and ensures `result == x + 1`.
Caller `branch_call_bad(flag: bool, x: u8)` ensures `flag ==> result == x`.
When `flag == true`, `inc(x)` returns `x + 1`, and `out == x + 1`.
The postcondition claims `x + 1 == x`, which is false for all `x`.
Outcome: refuted, exit 10.
