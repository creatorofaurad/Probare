# Case 213: loop invariant consecution violated

Initial condition: `i = 0`, satisfies invariant `i == 0` on initiation.
Loop body executes: `i' = i + 1`.
Since `i == 0`, `i' = 1`.
Consecution requires `i' == 0`, but `1 == 0` is FALSE.
The invariant consecution obligation is violated.
Outcome: refuted, exit 10.
