# Case 220: cast narrowing overflow

Function `cast_narrow(a: u16) -> u8` casts `a` from `u16` to `u8`.
In Probare, narrowing casts require that the source value fits within the target type's range.
For target type `u8`, the valid range is `[0, 255]`.
Without a precondition restricting `a <= 255`, any `a >= 256` violates the cast safety condition `safe_cast`.
For instance, `a = 256` fails `e_ext <= 255`.
Outcome: refuted, exit 10.
