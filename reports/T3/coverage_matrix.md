# T3 coverage matrix: spec catalogue vs existing registry

Spec = docs/specs/T3_mutation_gate_spec.md section 3 (authoritative catalogue).
Registry = crates/probare-core/src/mutation.rs (existing M01..M71, pre-existing).

Rule applied: never renumber existing IDs. A spec class matched by an existing
mutant (by SEMANTIC effect, not by ID number) is mapped to that ID. A spec class
with no existing mutant is MISSING (implemented as M72+). An existing mutant that
matches no spec class is EXTRA (kept; harmless extra coverage).

| Spec class | Existing ID | Effect / note |
|---|---|---|
| M01 call seq-subst PRECONDITION | M03 | generator.rs:232 (precondition) |
| M02 call seq-subst ENSURES | M01 | generator.rs:215 (ensures) |
| M03 call seq-subst precondition SAFETY | M02 | generator.rs:242 (pre_safe) |
| M04 drop call:pre | M06 | generator.rs:235 (req_f := True) |
| M05 wrap goal in forall r_sym | M08 | generator.rs:222 (forall over r_sym) |
| M06 reuse same r_sym name | MISSING | -> M72 |
| M07 drop callee ensures assumption | M07 | generator.rs:230 (ensures := True) |
| M08 assign wrong variable | MISSING | -> M73 |
| M09 drop safe(e) division | M24/M25/M26/M27 | predicates.rs:104,125,108,129 |
| M10 drop add/sub/mul overflow | M28/M29/M30/M31 | predicates.rs:30,50,75,138 |
| M11 index < becomes <= | M22 | predicates.rs:169 |
| M12 drop index bounds obligation | M21/M23 | generator.rs:340, predicates.rs:168 |
| M13 postcondition not subst with result | MISSING | (M44 drops post entirely; not same) -> M74 |
| M14 requires omitted from hypotheses | M18 | generator.rs:770 |
| M15 requires added to GOAL | MISSING | -> M75 |
| M16 if-condition inverted | M19 | generator.rs:390 |
| M17 else-branch dropped | M20 | generator.rs:398 |
| M18 invariant initiation omitted | M10 (M09=invert) | generator.rs:600 |
| M19 invariant consecution omitted | M11 | generator.rs:675 |
| M20 invariant not assumed at exit | M15 | generator.rs:685 |
| M21 decreases strict-decrease omitted | M13 | generator.rs:670 |
| M22 decreases non-negative omitted | M12 | generator.rs:652 |
| M23 modified set missing one var | M17 | generator.rs:680 |
| M24 signed compare for unsigned | M42 | expr.rs:245 |
| M25 VC not negated | M48 | emitter.rs:175 |
| M26 short-circuit RHS guard dropped | M40/M41 | expr.rs:351,357 |
| M27 cast truncation omitted | M35/M36 | predicates.rs:193,192 |
| M28 shift range omitted | M33/M34 | predicates.rs:152,148 |
| M29 callee pre assumed instead of proved | MISSING | -> M76 |
| M30 call argument safety dropped | MISSING | -> M77 |
| M31 result symbol wrong width/sort | MISSING | -> M78 |
| M32 old(p) in ensures not subst | MISSING | (M32 existing = equivalent old-as-p) -> M79 |
| M33 ensures assumed only first continuation | MISSING | -> M80 |
| M34 safe(e) of RHS dropped (assign) | MISSING | -> M81 |
| M35 array store index safety dropped | M21 | generator.rs:340 |
| M36 store index/value swapped | MISSING | -> M82 |
| M37 let mut a=b shares array | M37 | generator.rs:330 |
| M38 safe(c) of if-condition dropped | MISSING | (M38 existing = invert assert) -> M83 |
| M39 then-branch path cond not conjoined | MISSING | (M39 existing = drop assert assumption) -> M84 |
| M40 invariant not assumed at consecution start | MISSING | -> M85 |
| M41 loop condition not assumed in consecution | MISSING | -> M86 |
| M42 negated loop cond not assumed at exit | M16 | generator.rs:687 |
| M43 nested-loop mod var missing | MISSING | (M43 existing = skip recursion) -> M87 |
| M44 measure comparison reversed | M14 | generator.rs:672 (weak <=; closest) |
| M45 old(x) evaluated in final state | MISSING | (M45 existing = equivalent) -> M88 |
| M46 ==> encoded as conjunction | M51 | formula.rs:65 |
| M47 implication antecedent/consequent swapped | MISSING | -> M89 |
| M48 forall upper bound inclusive | MISSING | -> M90 |
| M49 widening off by one bit | MISSING | -> M91 |
| M50 signed div uses unsigned div | MISSING | -> M92 |
| M51 ashr/lshr swapped | MISSING | -> M93 |
| M52 neg overflow wrong MIN constant | MISSING | -> M94 |
| M53 zext/sext swapped | MISSING | -> M95 |
| M54 last obligation dropped | MISSING | -> M96 |
| M55 obligation labels swapped | MISSING | -> M97 |
| M56 verdict one Unsat + non-Sat | M56 (+M57) | verdict lib.rs:214 |
| M57 verdict Missing/Unapproved moved | MISSING | (M57 existing = cvc5 half) -> M98 |
| M58 verdict UNKNOWN > POSSIBLE_VIOLATION | MISSING | (M58 existing = refuted w/o replay) -> M99 |
| M59 verdict empty obligation list PROVED | MISSING | (M59 existing = one-refuted-proved) -> M100 |
| M60 driver accepts unsat anywhere | MISSING | (M60 existing = unapproved-as-approved) -> M101 |
| M61 driver timeout -> Unsat | MISSING | (M61 existing = ignore crash) -> M102 |
| M62 driver version empty substring | MISSING | (M62 existing = Sat on timeout) -> M103 |
| M63 driver model signed/unsigned | M63 | pipeline.rs:300 |
| M64 interp overflow not trapped | M64 | eval.rs:318 |
| M65 interp postcondition timing | MISSING | (M65 existing = div-by-zero->0) -> M104 |
| M66 interp invariant not checked each iter | MISSING | (M66 existing = modulo OOB) -> M105 |
| M67 interp bounds off by one | MISSING | (M67 existing = ignore assert) -> M106 |
| M68 smt bvslt for bvult unsigned | MISSING | (M68 existing = dup decls) -> M107 |
| M69 smt literal wrong width | MISSING | (M69 existing = oob literal) -> M108 |
| M70 ir evaluator/predicate disagree | MISSING | (M70 existing = seq-subst return) -> M109 |
| M71 interp Internal -> confirming | M71 | eval.rs:125 |

EXTRA existing IDs (no matching spec class; kept):
- M04 reverse precondition args, M05 reverse postcondition args, M14 weak decrease,
  M32/M45 equivalents, M38 invert assert, M39 drop assert assumption,
  M43 skip recursion, M44 drop ensures:post, M46/M47/M49/M50/M52/M53/M54/M55
  (smt/ir misc), M57 cvc5-half, M58/M59/M60/M61/M62/M65/M66/M67/M68/M69/M70
  (pre-spec remapping semantics).

MISSING classes are implemented as M72..M109 (see NOTES.md for what was landed).
