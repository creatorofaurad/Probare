# Case 208: call in loop body

Loop counts `i` from 0 to `n` using call `inc(i)`.
1. Invariant initiation: `i = 0 <= n` holds because `n >= 0`.
2. Call precondition: callee requires `i < 255`. Since `i < n` and `n <= 100`, `i < 100 < 255` holds.
3. Invariant consecution: callee ensures `next == i + 1`. Since `i < n`, `i + 1 <= n`, so new `i <= n` holds.
4. Decreases: `(n - next) < (n - i)` because `next == i + 1`.
5. Postcondition on exit: `!(i < n)` and `i <= n` implies `i == n`, matching `result == n`.
Outcome: proved, exit 0.
