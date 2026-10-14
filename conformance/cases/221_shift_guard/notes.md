# Case 221: guarded shift

Function `shift_guard(a: u8, s: u8) -> u8` shifts `a` left by `s` bits.
Bit-vector shift safety requires that the shift amount is strictly less than the bit-width: `safe_shift` requires `s < 8`.
Because the function requires `s < 8`, the shift safety condition `bvult s 8` holds under the precondition hypothesis.
The postcondition `result == (a << s)` holds directly.
Outcome: proved, exit 0.
