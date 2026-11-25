# Translation Validation & Refinement Proofs (`probare-refine`)

`probare-refine` establishes end-to-end semantic preservation from source/MIR through every optimization pass to final machine code via cryptographically linked refinement proofs.

---

## 1. Per-Pass Bit-Exact SSA Translation Validation (`probare-codegen::optimize`, `probare-refine`)

For single-block SSA MIR functions (including explicit `Load`/`Store` memory arrays and pure callee inlining), `probare_codegen::optimize::refinement_query` emits a **bit-exact `QF_ABV` `(define-fun)` SMT-LIB2 translation-validation query** asserting the existence of a counterexample input where either return value or final memory array differs:

$$\exists \vec{p},\; \text{mem}_0.\; \text{ret}_{\text{orig}}(\vec{p}, \text{mem}_0) \neq \text{ret}_{\text{opt}}(\vec{p}, \text{mem}_0) \;\lor\; \text{mem}_{\text{orig}}(\vec{p}, \text{mem}_0) \neq \text{mem}_{\text{opt}}(\vec{p}, \text{mem}_0)$$

When discharged as **`UNSAT` by BOTH live Z3 and live Bitwuzla** (`diligence_codegen_live`), `opt` is mathematically proven bit-for-bit equivalent to `orig` across all $2^{64k}$ inputs; an intentionally injected 1-op bug is caught as **`SAT`** by both solvers. Multi-block/vector fallback queries emit structural `QF_ABV` obligations committed with `probare_core::sha256`.

---

## 2. Cryptographic Hash Chain (`chain.rs`)

Refinement is transitive across compilation passes (`source -> MIR -> opt_1 -> ... -> opt_10 -> machine`). `build_chain` commits to the entire ordered sequence via iterative SHA-256 chaining:

$$H_0 = 0^{256}, \qquad H_{i+1} = \text{SHA256}(H_i \parallel \text{SHA256}(\text{query}_i))$$

`RefinementChain` stores every `RefinementProof` alongside the terminal `chain_hash = H_n`.

### Independent Verification Invariant
`verify_chain(chain)` recomputes every step hash directly from `step.query.as_bytes()`, validates that `(check-sat)` is present, and re-folds `H_n`. Any single-bit mutation to a query string, step hash, pass order, or `chain_hash` causes verification to return `false`.

---

## 3. Sound Proof Certificate Checkers (`probare-verify::drat_rup`, `probare-refine::certificate`)

Inside the air-gapped **`628 KB`** `probare-verify` TCB (`#![forbid(unsafe_code)]`, zero solver dependencies), mathematical proof soundness — not merely syntax — is checked offline:

| Format | Target Solvers | Offline TCB Verification (`probare-verify`) |
|---|---|---|
| **DRAT** | SAT / bit-blasted BV backends | **Full Reverse Unit Propagation (RUP) + Resolution Asymmetric Tautology (RAT)** checker (`verify_drat_cnf`): BCP unit propagation, clause additions/deletions, mandatory empty-clause (`0`) derivation; rejects forged clauses on SAT CNFs and `i32::MIN` negation-overflow attacks |
| **Alethe** | cvc5 / SMT-LIB2 propositional proofs | **Exact binary propositional resolution verifier** (`verify_alethe_resolution`): checks complementary pivot pairs `(p, (not p))`, exact resolvent literal unions, balanced single-command S-expressions, and final `(cl)` derivation; rejects forged `:rule resolution` jumps |
| **LSP** | Leibniz Proof Protocol / JSON audit trails | Structural JSON envelope validation (`"protocol":"LSP"`, `"steps":[...]`) |

---

## 4. Offline TCB Checking & Signed `.pch` v3 (`probare-verify`)

The standalone air-gapped verifier `probare-verify` (`628 KB < 2 MB`) independently verifies Ed25519-signed 512-byte `.pch` v3 headers (`bytes[0..448]` signed into `bytes[448..512]`, enforcing exact length `512` and `version == 3`), SHA-256 refinement chains (`check_chain`), RUP/RAT DRAT and Alethe resolution proofs (`drat_rup`), ISA bounds/CFGs (`isa_check`), and policy obligation accounting (`policy_check`).
