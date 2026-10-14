# Case 216: unsigned compare

Function `ucmp(x: u8)` requires `x > 200`.
In signed 8-bit interpretation, values in `[128, 255]` have the high bit set and are interpreted as negative numbers in `[-128, -1]`.
Under signed comparison, `x > 200` would not hold for values like 205 (which is -51 signed), and `x > 150` would also fail.
Under correct unsigned bit-vector comparison (`bvugt`), `x > 200` implies `x > 150`, taking the then-branch where `r = 1`.
Thus `result == 1` holds.
Outcome: proved, exit 0.
