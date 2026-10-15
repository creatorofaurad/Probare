# T4 notes (C-path integer safety predicates)

## What landed
- crates/probare-ir/src/c_path.rs: UbKind enum (10 kinds) + C-path definedness
  predicates (c_add_nsw/nuw, c_sub_nsw/nuw, c_mul_nsw/nuw, c_sdiv/srem,
  c_udiv/urem, c_shl/lshr/ashr, c_neg) exactly per the playbook widening
  encodings, plus a concrete evaluator returning Ub(kind) when undefined.
- Existing .prb predicates (safe_*) untouched, as required.

## Tests
- c_path_exhaustive.rs: widths 4 and 8 exhaustive (evaluator + predicate-concrete
  + independent i128 reference agree), plus every-Ub-kind-appears (I3).
- c_path_smt_agreement.rs: three-way (z3 + cvc5 + evaluator + reference) on
  boundary values {0,1,2,MAX-1,MAX,MIN,MIN+1,-1,MAX/2} at widths 16/32/64, and
  seeded-random evaluator-vs-reference scaled by PROBARE_TEST_SCALE.

## Deviations / notes
- The random 1000 for widths 16/32/64 is checked evaluator-vs-reference (fast);
  SMT is checked on the full boundary set (all 9x9 pairs) rather than every
  random pair, to keep the fast gate under budget. Boundary covers the
  overflow-sensitive cases.
- No new dependencies.

## Soundness
- All three oracles agree exhaustively at 4/8 bits and on boundaries at 16/32/64.
- DivOverflow models MIN/-1 for both sdiv and srem (LLVM: INT_MIN % -1 is UB).
