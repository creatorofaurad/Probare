# Case 227: assert violation (kills M38, M67)

requires x == 200 forces assert x < 100 to fail (200 < 100 is false). The
assert:cond obligation is refuted; replay hits AssertFail and confirms it.
Inverting the assert goal (M38) turns it into a false PROVED; ignoring the
assert failure in the interpreter (M67) leaves it possible_violation.
Hand derivation: refuted, exit 10.
