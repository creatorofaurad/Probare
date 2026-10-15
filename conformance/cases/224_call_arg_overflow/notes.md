# Case 224: call argument overflow (kills M77)

requires a == 255 forces the call argument `a + 1` to evaluate to 256, which
overflows u8. The call-argument safety obligation `a + 1 <= 255` is violated, so
the caller is refuted. Dropping the argument safety obligation (M77) would turn
this into a false PROVED. Hand derivation: 255 + 1 = 256 > 255 => overflow => refuted.
Outcome: refuted, exit 10.
