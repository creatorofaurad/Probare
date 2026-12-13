# Probare-core v0 Specification (Gate 1)

Status: draft for implementation (0.1.3-draft). Everything here is a requirement on the implementation; nothing in it may be "improved" by the implementer without the spec being changed first.

## 0. Scope

**In v0:** a tiny imperative language with contracts, a reference interpreter, a verification-condition (VC) generator, a Why3 backend dispatching to Z3 and cvc5, a result combiner, a CLI.

**Not in v0:** pointers, heap, floats, strings, concurrency, recursion, code generation, LLVM/Cranelift/Wasm, Zig runtime, IDE/LSP, real Rust/C input (Rust front end comes after Gate 5).

## 1. Soundness contract

The one guarantee: **Probare never reports `Proved` for a program that can violate its specification or reach an error state.** It may report `Unknown` freely.

Rules that follow from it (all mandatory):

1. Exactly four outcomes: `Proved`, `Refuted`, `Unknown`, `Error`. Only `Proved` means success.
2. Solver timeout, `unknown`, crash, or malformed output is `Unknown` or `Error`, never `Proved`.
3. `Proved` requires **both** Z3 and cvc5 to report the negated VC unsatisfiable.
4. `Refuted` requires a concrete execution, replayed in the reference interpreter from a state satisfying `requires`, that reaches an error state or violates `ensures`. A solver model alone is never enough.
5. No Lean file used by Probare may contain `sorry` or any axiom outside the whitelist in §8.

## 2. Language

### 2.1 Types
`bool`, `u8 u16 u32 u64`, `i8 i16 i32 i64`, fixed arrays `[T; N]` (N an integer literal, T a non-array scalar type in v0). Arrays are values: assignment and parameter passing copy. No aliasing exists.

### 2.2 Grammar (EBNF)

```
program     = { fn_decl } ;
fn_decl     = "fn" IDENT "(" [ params ] ")" [ "->" type ]
              { "requires" spec ";" } { "ensures" spec ";" } block ;
params      = IDENT ":" type { "," IDENT ":" type } ;
block       = "{" { stmt } "}" ;
stmt        = "let" [ "mut" ] IDENT ":" type "=" expr ";"
            | lvalue "=" expr ";"
            | IDENT "(" [ args ] ")" ";"
            | "if" expr block [ "else" block ]
            | "while" expr { "invariant" spec ";" } "decreases" expr ";" block
            | "assert" spec ";"
            | "return" [ expr ] ";" ;
lvalue      = IDENT | IDENT "[" expr "]" ;
expr        = literal | IDENT | expr "[" expr "]" | IDENT "(" [ args ] ")"
            | unop expr | expr binop expr | expr "as" type | "(" expr ")" ;
unop        = "-" | "!" | "~" ;
binop       = "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
            | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" ;
spec        = expr | "result" | "old(" expr ")" | spec "==>" spec
            | "forall" IDENT "in" expr ".." expr ":" spec
            | "exists" IDENT "in" expr ".." expr ":" spec ;
```

#### 2.2.2 Restrictions and Well-Formedness
- **Mutability and Copies**: Variables and parameters are immutable unless declared with `let mut`. Array element assignment (`a[i] = e;`) requires `a` to be a mutable variable. Arrays are values and copy on assignment and parameter passing (Ruling 3).
- **Definite Return**: A function with a return type must definitely return on every path (a block returns if any statement in it does; `if` with `else` returns if both sides do; `while` never counts); a void function cannot return a value (Ruling 5).
- **Scoping and Functions**: Variables are block-scoped; shadowing in nested scopes is allowed. Calls are permitted only to earlier-declared functions in the same file (acyclic call graph, no recursion). Duplicate function or parameter names are errors (Ruling 6).
- **Specification Variables**: `result` has the return type and is an error in a void function; `result` and `old` are errors in `requires`, `invariant`, and `assert`; spec expressions in `requires`, `ensures`, `invariant`, and `assert` must be `bool`; quantifier bounds have the same integer type, the bound variable has that type, and the quantifier body is `bool` (Ruling 7).
- **Function Calls**: A call to a void function is valid only as a statement (Ruling 10).
- **Forbidden Call Positions**: Calls are not allowed in `while` conditions, `decreases`, `invariant`, or any spec expression (Ruling 14).
- *Implementation Note (Ruling 13)*: A call inside the right operand of `&&` or `||` is lowered with control flow (`let t = a; if t { hoisted calls; t = e'; }` for `&&`, `if !t` for `||`); other calls hoist before the statement, left to right.

### 2.2.1 Lexical and Syntactic Details (0.1.1-draft)
- **Comments**: `//` single-line comments only; discarded during lexing.
- **Integer Literals**: Decimal digits or `0x` followed by hex digits (either upper or lower case). Underscores (`_`) are not allowed. May be optionally suffixed with a fixed-width integer type name (e.g., `200u8`, `5i32`, `0xFFu64`, `0x1a`). Unsuffixed integer literals are assigned a concrete type during type checking.
- **Boolean Literals**: `true` and `false`.
- **Identifiers**: ASCII regex `[A-Za-z_][A-Za-z0-9_]*`.
- **Reserved Words**: The full list of reserved words is:
  `assert`, `as`, `bool`, `decreases`, `else`, `ensures`, `exists`, `false`, `fn`, `forall`, `i16`, `i32`, `i64`, `i8`, `if`, `in`, `invariant`, `let`, `mut`, `old`, `requires`, `result`, `return`, `true`, `u16`, `u32`, `u64`, `u8`, `while`.
- **Operator Precedence & Associativity**: 
  From highest to lowest precedence. Operators in the same row have the same precedence.
  | Precedence | Operators | Associativity | Notes |
  | --- | --- | --- | --- |
  | 1 | `[ ]`, `( )`, `as` | Left | Postfix array indexing, function calls, casts |
  | 2 | `-`, `!`, `~` | Right | Unary minus, logical NOT, bitwise NOT |
  | 3 | `*`, `/`, `%` | Left | Multiplicative |
  | 4 | `+`, `-` | Left | Additive |
  | 5 | `<<`, `>>` | Left | Shift |
  | 6 | `&` | Left | Bitwise AND |
  | 7 | `^` | Left | Bitwise XOR |
  | 8 | `|` | Left | Bitwise OR |
  | 9 | `==`, `!=`, `<`, `<=`, `>`, `>=` | None | Comparison (non-associative, `a < b < c` is a syntax error) |
  | 10 | `&&` | Left | Logical AND |
  | 11 | `||` | Left | Logical OR |
  | 12 | `==>` | Right | Spec implication (lowest, right-associative, only in spec exprs) |
- **Nesting Depth Limit**: Expressions and statement blocks enforce a maximum nesting depth of 128. Exceeding this limit returns `SyntaxError::TooDeep`.

### 2.3 Typing
- **Literals**: Unsuffixed literals take their type from context (sibling operand, assignment target, let type, parameter type, return type, cast target, quantifier-bound partner); no context is an error; a literal must fit its type; a unary minus applied directly to a literal counts as a negative literal for the fit check (Ruling 1).
- **Unary Operators**: Unary minus needs a signed integer type; `~` needs an integer; `!` needs `bool` (Ruling 2).
- **Casts**: `as` converts between integer types only; whether the value fits is a runtime `Overflow` error (Ruling 4).
- **Loop Measures**: `decreases` accepts any integer type; signed measures get a non-negativity obligation in vcgen (Ruling 8).
- **Binary Operands**: Binary operands have the same type everywhere, including shifts; ordering comparisons are integer-only; `==` and `!=` work on integers or bools; `&&` and `||` need `bool`; no array comparison (Ruling 9). Strict typing applies throughout: no implicit type conversions.

## 3. Semantics

### 3.1 State and Evaluation Order
A state maps each variable to a value (bool, fixed-width integer, or array of such). Execution is small-step over (statement, state).
Expressions evaluate left-to-right, with short-circuiting for boolean and implication operators:
- `a && b`: evaluates `a`; if `false`, returns `false` without evaluating `b`.
- `a || b`: evaluates `a`; if `true`, returns `true` without evaluating `b`.
- `P ==> Q` (in specifications): evaluates `P`; if `false`, returns `true` without evaluating `Q`.

If evaluating an operand reaches an error state, the whole expression is in that error state and later operands are not evaluated.

### 3.2 Error states
Execution moves to `Err(kind)` on any of:
- `Overflow` for `+ - *` and unary `-` when the exact mathematical result does not fit the type,
- `DivZero` for `/ %` with divisor 0, and `Overflow` for `MIN / -1` on signed types,
- `ShiftRange` when a shift amount is `>=` the bit width or negative,
- `OutOfBounds` for any array index outside `0..N`,
- `AssertFail` when an `assert` is false.

`Err` is absorbing. There is no wrapping arithmetic in v0; arithmetic that may wrap is a verification failure, not defined behavior.

### 3.3 Casts
`e as T`: allowed only when the value fits `T`, otherwise `Overflow`. (A `truncate` form may be added later; not in v0.)

### 3.4 Correctness
A function is **correct** iff for every initial state satisfying `requires`: execution terminates, never reaches `Err`, and the final state satisfies `ensures`. This is total correctness; termination is shown with `decreases`.

## 4. Verification conditions

Weakest-precondition rules (`safe(e)` defined below):

### 4.1 Expression Safety Conditions (`safe(e)`)
- `safe(a && b) = safe(a) ∧ (a ⇒ safe(b))`
- `safe(a || b) = safe(a) ∧ (¬a ⇒ safe(b))`
- `safe(P ==> Q) = safe(P) ∧ (P ⇒ safe(Q))`
- `safe(forall i in lo..hi: B) = safe(lo) ∧ safe(hi) ∧ (∀i. (lo ≤ i < hi ⇒ safe(B)))`; same for `exists`. A `forall` over an empty range is true; an `exists` over an empty range is false. The bound variable has the type of the bounds.
- `safe(old(e)) = safe(e)` in the function-entry state. `result` is always safe.
- If evaluating an operand reaches an error state, the whole expression is in that error state and later operands are not evaluated.
- For all other operators: `safe(op(e1, ..., en)) = safe(e1) ∧ ... ∧ safe(en) ∧ op_safe(e1, ..., en)` per §3.2.

### 4.2 Weakest-precondition rules

| Construct | wp(S, Q) |
|---|---|
| `x = e` | `safe(e) ∧ Q[e/x]` |
| `a[i] = e` | `safe(i) ∧ safe(e) ∧ 0 ≤ i < N ∧ Q[a ↦ store(a,i,e)]` |
| `s1; s2` | `wp(s1, wp(s2, Q))` |
| `if c {s1} else {s2}` | `safe(c) ∧ (c ⇒ wp(s1,Q)) ∧ (¬c ⇒ wp(s2,Q))` |
| `assert P` | `safe(P) ∧ P ∧ Q` |
| `return e` | `safe(e) ∧ ensures[result := e]` |
| `f(args)` | `pre_f[args] ∧ ∀r. post_f[args, r] ⇒ Q[r]` |
| `while c inv I dec V {B}` | see below |

Loop rule. Let `M` be the variables modified in `B`, and `v0` a fresh variable:

```
I
∧ ∀M. ( I ⇒ safe(c) ∧ safe(V) ∧ V ≥ 0 )
∧ ∀M. ( (I ∧ c ∧ V = v0) ⇒ wp(B, I ∧ 0 ≤ V ∧ V < v0) )
∧ ∀M. ( (I ∧ ¬c) ⇒ Q )
```

`old(e)` in `ensures` refers to the value at function entry. Each function yields one top-level VC: `requires ⇒ wp(body, true)` combined with the `return`/fall-through rules. Obligations are split into independent goals with a label saying which rule and source line produced each, so diagnostics can point at the exact failing check.

### 4.3 Obligations and contracts

#### 4.3.1 Contract Definitions and Function Goals
- `Pre_f = AND over requires R of (safe(R) AND R)`.
- `Post_f(result) = AND over ensures E of (safe(E) AND E)`.
- Parameters are immutable, so `old(e)` is translated as `e`.
- Verification goal for function `f`: `Pre_f => wp(body, Q_end)`.
  - For a void function: `Q_end = Post_f`.
  - For a function with a return type: `Q_end = false` (sema guarantees it is unreachable).

#### 4.3.2 Weakest-Precondition Rules
- **Assignment**: `wp(x = e, Q) = safe(e) AND Q[x := e]` (a `let` is the same with a fresh `x`).
- **Array Assignment**: `wp(a[i] = e, Q) = safe(i) AND safe(e) AND 0 <= i < N AND Q[a := store(a, i, e)]`.
- **Sequence**: `wp(s1; s2, Q) = wp(s1, wp(s2, Q))`.
- **Conditional**: `wp(if c {s1} else {s2}, Q) = safe(c) AND (c => wp(s1, Q)) AND (not c => wp(s2, Q))` (a missing `else` is skip).
- **Assertion**: `wp(assert P, Q) = safe(P) AND P AND Q`.
- **Return**: `wp(return e, Q) = safe(e) AND Post_f[result := e]` and `wp(return, Q) = Post_f` (`Q` is ignored).
- **Function Calls**: `wp(x = g(args), Q) = safe(args, left to right) AND Pre_g[params := args] AND forall r. (Assume_g[params := args, result := r] => Q[x := r])`, where `Assume_g` is the conjunction of `g`'s ensures WITHOUT their `safe()` parts (`g`'s own verification establishes them). A void call has no `r` and no `x`.

#### 4.3.3 Loop Rule and Obligations
For loop `while c invariant I1..Ik decreases V { B }`:
Let `Inv = AND (safe(Ii) AND Ii)`, `M` = outer variables (including arrays) assigned in `B`, and `v0` a fresh variable of `V`'s type.
The loop yields these obligations:
- (entry) `Inv`
- (well-formed) `forall M. Inv => safe(c) AND safe(V) AND 0 <= V`
- (preserve and decrease) `forall M. (Inv AND c AND V = v0) => wp(B, Inv AND safe(V) AND 0 <= V AND V < v0)`
- (exit) `forall M. (Inv AND not c) => Q`
Signed measures use signed comparisons.

#### 4.3.4 Obligation Labeling and Separation
Each top-level conjunct becomes a SEPARATE obligation with its own hypotheses and a label (rule name plus source span), so a failing check can be pointed at.

#### 4.3.5 Safety Predicates (Extend-and-Compare)
Safety predicates are defined once, by extend-and-compare, never as solver builtins:
- `+`, `-`, `*` are computed in a widened bit-width (`w+1` for add and sub, `2w` for mul, extended per the type's signedness) and the result must lie within the type's `[MIN, MAX]`.
- Unary `-` requires `a != MIN`.
- `/` and `%` require `divisor != 0` and, for signed types, not `(a == MIN && divisor == -1)`.
- A shift requires its amount to satisfy `0 <= amount < w` (unsigned: `amount < w`), and bits shifted out are lost silently.
- An index requires `0 <= i < N`, compared after widening the index to a signed width of at least `bits + 1`.
- `e as T` requires the value to lie within `T`'s bounds, compared after widening to a signed width of `max(src, dst) + 1`.
After safety holds, operations are plain bit-vector operations (`bvadd`, `bvsdiv`, `bvlshr` for unsigned `>>`, `bvashr` for signed `>>`, and so on).

#### 4.3.6 Quantifier Translations
Quantifiers translate to:
- `forall i. (lo <= i < hi) => B`
- `exists i. (lo <= i < hi) AND B`
with comparisons matching the bound type's signedness.

## 5. Encoding

- Integers: SMT-LIB bit-vectors of the exact width (`QF_BV`, `QF_ABV` for arrays). Signed operations use the signed bit-vector operators.
- Overflow checks use only standard SMT-LIB: extend operands by one bit (or double the width for `*`) and compare against the type's bounds. Do not use solver-specific overflow predicates.
- Arrays: SMT arrays from index bit-vectors to element bit-vectors.
- Bounded quantifiers: encoded with quantifiers; if a solver cannot decide them the result is `Unknown`.
- Gate 2 spike (must be resolved before Gate 2 completes): how signed and unsigned bit-vector semantics map onto Why3's `bv` theories. If they do not map cleanly, define the integer semantics in a Probare WhyML prelude and prove the prelude against the SMT-LIB definitions in tests.

## 6. Results

| Solver outcomes (negated VC) | Probare result |
|---|---|
| Z3 `unsat` and cvc5 `unsat` | `Proved` |
| any `sat`, model replays to a real violation from the entry state | `Refuted` (with the concrete input) |
| any `sat`, model does not replay | `Unknown`, reason `model-not-reproducible` (usually an invariant that is too weak) |
| one `unsat`, one `sat` | `Error: SolverDisagreement` (logged with both queries) |
| any `unknown`, timeout, crash | `Unknown`, reason recorded |
| malformed output | `Error` |

Important: a model for a failure *inside a loop* describes an intermediate state that may be unreachable, so it will often not replay. That is why `Refuted` requires replay from function entry, and why such cases must stay `Unknown`.

Output: JSON with `spec_version`, per-function and per-obligation results, reason codes, solver versions, and the SMT-LIB text of each query. SARIF export maps each non-`Proved` obligation to a source location.

## 7. Architecture

```
source -> parser (chumsky) -> AST -> typecheck -> typed IR
       -> VC generator -> WhyML tasks -> Why3 -> Z3, cvc5
       -> result combiner -> reference interpreter (replay) -> JSON/SARIF
```

Rust workspace with one crate per stage. Salsa for incrementality is out of scope for v0.

Test-only cross-check: a small, independent direct SMT-LIB emitter used **only in tests** to catch Why3 translation errors by comparing outcomes on the whole suite. It is not in the shipped path.

## 8. Lean 4 artifacts (Gate 4)

Formalize in Lean 4: the syntax of §2, the semantics of §3, the `wp` rules of §4, and prove `wp_sound`: if a state satisfies `wp(S,Q)` then `S` terminates without `Err` in a state satisfying `Q`. This certifies the **rules**, not each individual run (per-run certificates are a later stage).

Enforcement by script: the build fails if any `.lean` file contains `sorry` or `admit`, and `#print axioms wp_sound` may list only `propext`, `Classical.choice`, `Quot.sound`. A clean independent build must reproduce the result.

## 9. Trusted computing base (v0, stated openly)

Trusted: the Probare parser/typechecker, the VC generator (until `wp_sound` is mechanized and linked to the implementation), the Why3 translation, Z3, cvc5, the reference interpreter, the Lean kernel.

Mitigations: the differential harness (§10), solver agreement (§1.3), model replay (§1.4), the test-only SMT-LIB emitter (§7).

Not guaranteed: anything about generated machine code (none is generated), hardware, undefined behavior in code Probare does not read, or the quality of the user's specification.

## 10. Test requirements

1. **Mutation suite:** for each showcase program, automatically generate broken variants and require rejection (never `Proved`). Mutations: drop a `requires`, weaken or delete an `invariant`, change `<` to `<=`, off-by-one in a bound, delete `decreases`, change a constant, swap operands, delete a bounds guard.
2. **Differential suite:** Z3 vs cvc5 agreement on every generated query; direct emitter vs Why3 path agreement.
3. **Interpreter oracle:** random testing of the reference interpreter against the semantics tables; every `Refuted` result must replay.
4. **Showcase programs:** checked add/mul, absolute value, min/max, binary search, insertion sort, array sum with overflow guard, ring buffer index arithmetic, a small state machine.
5. **Soundness canaries:** programs known to be wrong that must come back non-`Proved` (e.g. an unguarded `u8` add, an off-by-one binary search, a loop with a true-but-useless invariant).

## 11. Implementation order and gates

Build and accept **one module at a time**; a module is not accepted until its tests pass.

1. M1 parser + AST (round-trip and error-recovery tests)
2. M2 typechecker
3. **M3 reference interpreter (first, because it is the test oracle)**
4. M4 VC generator
5. M5 WhyML/SMT-LIB emitters
6. M6 solver runner (pinned versions, timeouts, output parsing)
7. M7 result combiner (the §6 table, exhaustively unit-tested)
8. M8 CLI + JSON/SARIF

Gate 2 = M1-M8 working end to end on one tiny program. Gate 3 = mutation suite green. Gate 4 = Lean `wp_sound` complete and clean. Gate 5 = public benchmark/evidence repo.

## 12. Rules for the code generator (Gemini)

- Implement exactly this document. If something is unspecified, stop and ask; do not invent semantics.
- Never weaken, skip, or stub a check to make a test pass. Never treat `unknown`, timeout, or a parse failure as success.
- Every function gets tests in the same change. Do not modify existing tests to make new code pass without stating why.
- No new dependencies without listing name, version, license, and reason.
- Keep modules small with the interfaces above; do not merge stages.
- Any change touching §1, §4, or §6 requires explicit human review.

## 13. Forward compatibility

Add `spec_version` to all outputs and the AST. Reserve memory-model design (pointers, structs, heap) for the real-language front end; v0 deliberately has none. Rust front-end contracts will map onto the same `requires`/`ensures`/`invariant`/`decreases` forms.

## 14. Open questions

1. Why3 `bv` signed/unsigned mapping (§5 spike).
2. Whether to allow a `truncate`/wrapping cast form in v1.
3. Whether v1 adds structs before or together with pointers.
4. License review of Z3, cvc5, Why3, Lean and chosen Rust crates before first release.
