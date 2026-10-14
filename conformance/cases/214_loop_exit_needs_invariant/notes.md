# Case 214: loop exit needs invariant

Function `loop_exit_inv(n: u8)` requires `n <= 100` and ensures `result == n`.
At loop exit:
The loop condition `i < n` is false: `!(i < n) ==> i >= n`.
The loop invariant is maintained: `i <= n`.
Together, `i >= n && i <= n ==> i == n`.
Without the invariant hypothesis on loop exit, a havoced `i` could take any value, making `result == n` unprovable.
With the invariant preserved across the loop, `i == n` is provable.
Outcome: proved, exit 0.
