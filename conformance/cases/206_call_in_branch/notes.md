# Case 206: call in branch

Callee `inc(x: u8)` requires `x < 255` and ensures `result == x + 1`.
Caller `branch_call(flag: bool, x: u8)` requires `x < 100`.
- In the then-branch (`flag == true`), `x < 100 < 255`, so callee precondition holds. `r == x + 1`, `out == x + 1`. Postcondition `flag ==> result == x + 1` holds.
- In the else-branch (`flag == false`), call is skipped, `out == x`. Postcondition `!flag ==> result == x` holds.
Outcome: proved, exit 0.
