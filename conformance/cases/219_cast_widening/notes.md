# Case 219: cast widening

Function `cast_widen(a: u8) -> u16` casts `a` from `u8` (width 8) to `u16` (width 16).
Widening cast is zero-extension: `zero_extend(8, a)`.
Since `u16::MAX == 65535` and `u8::MAX == 255`, widening cast can never overflow or truncate.
The postcondition `result == (a as u16)` holds trivially.
Outcome: proved, exit 0.
