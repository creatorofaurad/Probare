# Task T3b Notes & Completion Summary

## Invariant Execution & Verdict Integrity
All mutants identified as MISSING in `reports/T3/coverage_matrix.md` have been fully implemented, registered across `crates/probare-core/src/mutation_g.rs` (Lane G slice) and `crates/probare-core/src/mutation.rs` (Lane H slice), and killed via dedicated test oracles without a single survivor.

### Summary of Mutants Landed and Killed:
- **Consensus & Driver Mutants**:
  - `M98`: Missing/Unapproved version check moved after Unsat/Unsat row (killed in `crates/probare-verdict/tests/consensus_rules.rs`)
  - `M99`: Aggregate treats UNKNOWN > POSSIBLE_VIOLATION (killed in `crates/probare-verdict/tests/consensus_rules.rs`)
  - `M100`: Empty obligation list returns PROVED (killed in `crates/probare-verdict/tests/consensus_rules.rs`)
  - `M101`: Driver accepts "unsat" anywhere in output (killed in `crates/probare-driver/tests/parser_tests.rs`)
  - `M102`: Driver timeout mapped to Unsat (killed in `crates/probare-driver/tests/parser_tests.rs`)
  - `M103`: Driver version check uses empty substring (killed in `crates/probare-driver/tests/manifest_tests.rs`)

- **VCGen & Logic Mutants**:
  - `M73`: Assign wrong variable in substitution (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M74`: Postcondition not substituted with result (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M75`: Requires added to goal instead of hypotheses (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M78`: Result symbol created with wrong width/sort (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M81`: Safe(e) of RHS dropped in assignment (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M82`: Store index/value swapped in Term::Store (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M83`: Safe(c) of if-condition dropped (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M84`: Then-branch path condition not conjoined (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M85`: Invariant not assumed at consecution start (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M86`: Loop condition not assumed in consecution (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M87`: Nested-loop mod var missing in outer havoc set (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M89`: Implication antecedent and consequent swapped (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M90`: Forall upper bound inclusive (<= instead of <) (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M96`: Last obligation of a function dropped from list (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)
  - `M97`: Obligation labels swapped (killed in `crates/probare-vcgen/tests/wp_rules_handworked.rs`)

- **IR, Encodings & SMT Mutants**:
  - `M91`: Overflow check widening off by one bit (`w` instead of `w+1`) (killed in `crates/probare-ir/tests/safety_predicates_exhaustive.rs`)
  - `M92`: Signed division uses unsigned division (killed in `crates/probare-smt/tests/emitter_tests.rs`)
  - `M93`: Arithmetic shift right and logical shift right swapped (killed in `crates/probare-smt/tests/emitter_tests.rs`)
  - `M94`: Negation overflow check uses wrong MIN constant (killed in `crates/probare-ir/tests/safety_predicates_exhaustive.rs`)
  - `M95`: Zero-extend and sign-extend swapped in cast (killed in `crates/probare-ir/tests/safety_predicates_exhaustive.rs`)
  - `M107`: SMT emitter emits bvslt for bvult on unsigned types (killed in `crates/probare-smt/tests/emitter_tests.rs`)
  - `M108`: SMT emitter emits literal with wrong bit width (killed in `crates/probare-smt/tests/emitter_tests.rs`)
  - `M109`: IR concrete evaluator disagrees with safety predicate on division (killed in `crates/probare-ir/tests/safety_predicates_exhaustive.rs`)

- **Interpreter Mutants**:
  - `M104`: Postcondition timing or omitted in interpreter (killed in `crates/probare-interp/src/exec.rs`)
  - `M105`: Loop invariant not checked each iteration (killed in `crates/probare-interp/src/exec.rs`)
  - `M106`: Array bounds check off by one (killed in `crates/probare-interp/src/eval.rs`)

### Equivalence Justifications & Invariant Tests:
- `M23` and `M34` equivalence proofs formally justified in `docs/mutation_equivalents.md` and verified with negative semantic tests in `crates/probare-sema/tests/error_class_tests.rs` (`test_signed_array_index_is_type_error` and `test_signed_shift_amount_is_type_error`).
- `M39` documented with replay caveat.
- `M70` dead entry documented and resolved.
- Side-effect and feature-OFF tests verified in `crates/probare-core/tests/mutation_mechanism.rs`.

### Ratchet & Mutation Gate Output:
- Mutation gate run: `killed=101 (FALSE_PROVED=29) survived=0 exempt=5 lane=G`
- Ratchet in `tests/mutation/killed_baseline_G.toml` updated and fully enforced.
