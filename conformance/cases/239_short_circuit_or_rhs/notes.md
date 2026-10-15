# Case 239: || RHS safety guard (kills M41)

a == 0 || 100/a > 1: the RHS 100/a is only evaluated when a != 0 (short-circuit),
so its safety (a != 0) is guarded and the program is proved. M41 drops the ||
RHS guard, making 100/a unsafe (a can be 0) => refuted.
