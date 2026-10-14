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
