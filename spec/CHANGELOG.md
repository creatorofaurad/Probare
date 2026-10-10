# Spec changelog

## 0.1.3-draft
- Restored semantics and verification condition structural headings (§3, §4.2, §4.3).
- Added formal safety rules for quantifiers, old, result, and absorbing error states (§3.1, §4.1).
- Codified M2 semantic rulings into language restrictions (§2.2.2) and typing rules (§2.3).
- Formalized weakest-precondition rules, contracts, obligations, extend-and-compare safety predicates, and quantifier translations (§4.3).

## 0.1.2-draft
- Soundness-critical semantics and verification condition clarifications (Rulings 11 and 12):
  - Evaluation order and short-circuiting: `&&` and `||` short-circuit in executable code; `P ==> Q` short-circuits in specifications (evaluates `Q` only if `P` holds); other operators evaluate left-to-right.
  - Short-circuit safety condition rules:
    - `safe(a && b) = safe(a) ∧ (a ⇒ safe(b))`
    - `safe(a || b) = safe(a) ∧ (¬a ⇒ safe(b))`
    - `safe(P ==> Q) = safe(P) ∧ (P ⇒ safe(Q))`
    - Other operators retain the standard conjunction of subexpression safety.

## 0.1.1-draft
- Clarifications and syntactic decisions where the spec was silent:
  - Comments: `//` line comments only.
  - Integer literals: decimal or `0x` hex, optional type suffix (e.g. `200u8`, `5i32`); unsuffixed literals are resolved by semantic analysis.
  - Booleans: `true` and `false` literals.
  - Operator precedence and associativity: follow standard Rust conventions. Cast `as` binds tighter than binary operators. Comparisons are non-associative. Implication `==>` has lowest precedence, is right-associative, and is restricted to spec expressions.
  - Identifiers: ASCII `[A-Za-z_][A-Za-z0-9_]*`.
  - Reserved words: keywords in grammar (`fn`, `requires`, `ensures`, `let`, `mut`, `if`, `else`, `while`, `invariant`, `decreases`, `assert`, `return`, `as`, `bool`, `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`, `i64`), literals `true` and `false`, and spec keywords `result`, `old`, `forall`, `exists`, `in`.
  - Nesting depth limit: maximum 256 for expressions and blocks. Exceeding returns `SyntaxError::TooDeep`.

## 0.1.0-draft
- Initial draft of Probare-core v0 (language, semantics, VC rules, results, TCB).
