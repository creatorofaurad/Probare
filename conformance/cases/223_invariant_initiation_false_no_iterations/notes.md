# Case 223: invariant initiation false, zero iterations

requires n == 0 forces the loop to run zero iterations (i = 0, condition i < n is 0 < 0 = false).
At loop entry, i = 0 but the invariant requires i == 1, so initiation fails.
The body never runs. Hand derivation: the invariant initiation obligation is refuted.
Outcome: refuted, exit 10.
