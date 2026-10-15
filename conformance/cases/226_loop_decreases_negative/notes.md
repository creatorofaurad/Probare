# Case 226: loop decreases metric goes negative (kills M12)

decreases i with body i = i - 1 drives the metric from 0 to -1 (negative).
The non-negative check fails (metric must be >= 0), though it is strictly
decreasing. Hand derivation: refuted, exit 10. Dropping the non-negative check
(M12) turns this into a false PROVED.
