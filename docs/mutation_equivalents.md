# Mutation Equivalence Proofs

This document records the formal arguments and justifications for mutants classified as equivalent under the current semantics and grammar of Probare.

---

## 1. M45: `old(x)` vs `x` for Parameters in Postconditions

### Mutant Definition
In `crates/probare-vcgen/src/expr.rs`:
- Non-mutated: `ExprKind::Old(inner) => expr_to_term(inner, var_table, params)`
- Mutated: Always evaluate `inner` directly or omit special historical tracking for parameters.

### Proof of Equivalence
In the current Probare grammar and parser implementation (`crates/probare-syntax/src/parser.rs`), parameters to a function are immutable bindings:
1. The parser strictly rejects `mut` annotations on parameters (tested by `test_mut_parameter_is_rejected`).
2. Parameters cannot appear as the target of an assignment `LValue::Var(param)` because semantic analysis enforces parameter immutability.
3. Therefore, within the scope of any function body, the value of a parameter variable at the exit point of the function is identically equal to its value at the function entry point:
   $$\forall x \in \text{Params},\; \text{val}_{\text{exit}}(x) \equiv \text{val}_{\text{entry}}(x)$$
4. By definition, $\text{old}(x)$ evaluates $x$ in the pre-state (entry point) of the function call. Since $x$ cannot be modified anywhere in the function, $\text{old}(x) = x$ holds identically across all valid programs.
5. Consequently, any mutant that replaces $\text{old}(x)$ with $x$ for parameter references produces an identical SMT formula and identical verification conditions.

### Invariant & Invalidation Condition
This equivalence is strictly contingent upon the invariant that **parameters cannot be mutable**. If mutable parameter bindings (e.g. `fn f(mut x: u8)`) are introduced into the grammar in a future spec version, this equivalence is immediately invalidated and M45 will become a killable mutant.

---

## 2. M32: Old Variable Substitution in Call WP Postconditions

### Mutant Definition
In `crates/probare-vcgen/src/generator.rs`:
- Non-mutated: Callee postcondition substitution maps formal parameters in `old(...)` terms to caller argument pre-state values.
- Mutated: Skips distinct handling of `old(param)` in callee postconditions and treats `old(param)` identically to `param`.

### Proof of Equivalence
As proven above:
1. Probare callees cannot mutate their parameters (`mut` parameters are rejected by syntax).
2. Inside callee specifications, `ensures old(param) == expr` is semantically and symbolically indistinguishable from `ensures param == expr`.
3. When substituting callee postconditions at a caller call-site:
   $$\sigma(\text{old}(p)) = \sigma(p) = \text{arg}$$
   both evaluate to the substituted argument expression.
4. Therefore, treating `old(p)` identically to `p` during callee postcondition instantiation produces identical verification formulas for all well-typed programs.

### Invariant & Invalidation Condition
Like M45, M32 is conditionally equivalent if and only if parameters remain strictly immutable across function definitions.

---

## 3. M39: Drop assert condition assumption from subsequent WP

### Mutant Definition
In `crates/probare-vcgen/src/generator.rs` (`Stmt::Assert` handling):
- Non-mutated: after `assert cond;`, the continuation checks carry `cond` as an
  additional hypothesis.
- Mutated: the hypothesis is dropped (M39).

### Proof of Equivalence
The WP computation is substitution-based: every `let`/assignment substitutes the
assigned term into the continuation, and loop bodies havoc modified variables
(whose only facts at exit are the loop invariant plus the negated condition).
Consequently, an `assert cond` at a reachable point has exactly two cases:

1. `cond` follows from the current hypotheses (requires, branch conditions,
   substitutions, loop invariants). Then `cond` is already available to the
   continuation independent of the assert's own hypothesis insertion, so adding
   or dropping it changes nothing.
2. `cond` does NOT follow from the current hypotheses. Then the `assert:cond`
   obligation is refuted and the function is already non-Proved; the continuation
   hypothesis is moot.

In neither case does dropping the assert hypothesis change any verdict, because
the assert hypothesis is never the *only* source of a fact the continuation
needs. This relies on the current language: parameters immutable, no aliasing,
arrays are values, loops summarized only by invariant + negated condition. If
any of those change (e.g. aliasing, heap, or a richer loop summary), M39 must be
re-audited and re-tested as a killable mutant.

### Caveat (Q0c)
This argument establishes equivalence for the PROVED vs REFUTED split only. It
does not rule out a change in the REPLAY confirmation path: if a continuation
fact that only the assert provides were needed to satisfy a replay model, the
drop could change a RefutedConfirmed into PossibleViolation (or vice versa).
No such case exists in the current corpus (the mutation gate reports M39
EXEMPT with zero surviving canaries), but the claim is conditional on the
substitution-based WP and the current replay kind-matching; re-verify if replay
or the WP engine changes.

---

## 4. M23: Drop array index non-negative lower bound check

### Mutant Definition
In `crates/probare-ir/src/predicates.rs` (`safe_index`):
- Non-mutated: `safe_index` conjoins `idx >= 0` (lower bound) and `idx < n` (upper).
- Mutated: the `idx >= 0` lower-bound conjunct is dropped (M23).

### Proof of Equivalence
The .prb grammar fixes the array index type to `u64` (unsigned; enforced by the
semantic checker, which rejects signed indices — verified with a signed-index
program that fails with E0006). For any unsigned `u64` index, `idx >= 0` holds
identically, so the lower-bound conjunct is a tautology for every well-typed
program. Dropping it therefore cannot change any verdict. If the grammar ever
admits signed array indices, M23 becomes a killable mutant and must be re-tested.

---

## 5. M70: Sequential substitution in caller return value (dead entry)

### Status
Registered in `crates/probare-core/src/mutation.rs` but has NO `mutant!` site in
any source file (verified: `grep -rn '"M70"' crates/` matches only the registry).
The described class (sequential substitution of the caller return value) is a
duplicate of the call-substitution class already covered by M01/M02/M03, which
each have a live site and are killed. A mutant with no code site cannot change
any verdict, so M70 is exempted from the killed requirement and recorded as a
finding in reports/T3/coverage_matrix.md. It should be given a real site or
removed by a human during review.

---

## 6. M34: Drop shift amount non-negative check for signed RHS

### Mutant Definition
In `crates/probare-ir/src/predicates.rs` (`safe_shift`): the signed-RHS branch
checks `amount >= 0` in addition to `amount < w`. M34 drops the `>= 0` conjunct.

### Proof of Equivalence
The .prb semantic checker requires the shift amount to be unsigned `u8` (a signed
shift amount is rejected with E0006, verified with an `i8` shift-amount program).
Therefore the `is_signed` branch of `safe_shift` is unreachable for every
well-typed program, and dropping its non-negative conjunct cannot change any
verdict. If the grammar ever admits signed shift amounts, M34 becomes killable
and must be re-tested.
