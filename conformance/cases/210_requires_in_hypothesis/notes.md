# Case 210: requires in hypothesis

Function `req_hyp(a: u8)` requires `a < 250` and ensures `result == a + 1`.
Safety obligation: addition `a + 1` does not overflow u8.
Since `a < 250`, `a + 1 <= 250 < 255`, so overflow is impossible.
Postcondition obligation: `result == a + 1` holds identically.
Without the `requires` hypothesis, `a == 255` would cause an overflow arithmetic error.
With the hypothesis, all obligations hold.
Outcome: proved, exit 0.
