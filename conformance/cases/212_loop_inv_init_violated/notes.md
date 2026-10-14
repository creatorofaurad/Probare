# Case 212: loop invariant initiation violated

The initial assignment sets `i = 0`.
Before entering the loop, the loop invariant `i > 0` must hold on initiation.
Evaluating `i > 0` with `i = 0` yields `0 > 0`, which is FALSE.
The invariant initiation obligation is violated.
Outcome: refuted, exit 10.
