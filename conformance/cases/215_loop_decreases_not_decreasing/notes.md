# Case 215: loop decreases expression not decreasing

The loop decreases clause is specified as `decreases i;`.
In the loop body, `i` is incremented: `i' = i + 1`.
The termination obligation requires that the decreases metric strictly decreases: `metric' < metric`.
Here, `i + 1 < i` is FALSE for all `i`.
Therefore, the loop variant obligation fails.
Outcome: refuted, exit 10.
