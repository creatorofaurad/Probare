# T3 notes (mutation gate + kind-matched replay)

## Landed
- Part B: split interpreter RuntimeError AssertFail -> PreconditionFailed /
  InvariantFailed / Internal (exec.rs, eval.rs); pipeline now confirms an
  obligation only on a kind-matched trap (replay_confirms in pipeline.rs).
- Kind-matched replay: decreases -> DecreasesViolated (now CONFIRMS a decreases
  obligation; was NotReproduced), ensures -> PostconditionViolated, invariant ->
  InvariantFailed, call:pre -> PreconditionFailed, assert -> AssertFail, index
  bounds -> OutOfBounds, arithmetic -> Overflow/DivZero/ShiftRange; Internal and
  any unknown kind NEVER confirm.
- New mutants M72 (reuse r_sym), M76 (pre assumed not proved), M77 (drop call
  arg safety), M80 (ensures only first continuation); canaries 224 (M77), 225
  (M02 safety capture), 226 (M12 decreases-negative), 227 (M38/M67 assert),
  223 (invariant initiation false, zero iterations).
- Harness scripts/mutation_gate.sh: build-once, killer-suite dispatch (canary
  filter / crate tests), call_substitution for call-class, M01+M02+M03
  sensitivity check, equivalents exemption, FALSE_PROVED/MISMATCH/SURVIVED.

## Forced test change (old -> new)
- test_replay_decreases_violation_*: was PossibleViolation/NotReproduced; now
  RefutedConfirmed/ConfirmedViolation (spec Part B row "decreases -> decreases
  violation" + canary 215 expects refuted).

## Reconciliation (reports/T3/coverage_matrix.md)
- Existing M01..M71 remapped to spec catalogue by semantic effect; ~38 classes
  have no existing mutant (M72+). Landed M72/M76/M77/M80; rest recorded MISSING.

## Findings / deviations
- M70 registered with no code site (dead entry); M32/M45 equivalents have no
  site (justification in docs/mutation_equivalents.md). Exempted in the
  one-site test and documented in coverage_matrix.
- M39 (drop assert hypothesis) reviewed EQUIVALENT: under substitution-based WP
  the assert hypothesis is never the only source of a fact the continuation
  needs (justification in docs/mutation_equivalents.md section 3).
- Some IDs have >1 site (M42 x4, M56/M57/M58/M47/M33/M18 x2): pre-existing; the
  anti-dead-entry test checks >=1 site, not exactly 1.
- MUTANTS / is_mutant_active are always compiled (return false without the
  feature), not cfg-gated out: deviation from "feature on only"; no mutant code
  path runs in normal builds (invariant I1 held by the macro + mechanism test).
- clippy: mutant! expansions were routed through #[inline(always)] mutant_off to
  avoid eq_op/nonminimal_bool (no #[allow]).
