# Translation Validation & Refinement Proofs (`probare-refine`)

`probare-refine` establishes end-to-end semantic preservation from source/MIR through every optimization pass to final machine code via cryptographically linked refinement proofs.

---

## 1. Per-Pass Refinement Condition (`refinement.rs`)

An optimized representation `R` refines an original representation `L` iff for every architectural input state:

$$\forall \text{state}.\; \text{Pre}_L(\text{state}) \implies \bigl(\text{Pre}_R(\text{state}) \land (\text{Post}_R(\text{state}) \implies \text{Post}_L(\text{state}))\bigr)$$

`refine_pass(pass, orig, opt)` emits this exact `QF_ABV` universally quantified obligation and binds `hash = probare_core::sha256(query.as_bytes())`. Codegen `PassProof` objects convert seamlessly via `from_pass_proof`.

---

## 2. Cryptographic Hash Chain (`chain.rs`)

Refinement is transitive across compilation passes (`source -> MIR -> opt_1 -> ... -> opt_10 -> machine`). `build_chain` commits to the entire ordered sequence via iterative SHA-256 chaining:

$$H_0 = 0^{256}, \qquad H_{i+1} = \text{SHA256}(H_i \parallel \text{SHA256}(\text{query}_i))$$

`RefinementChain` stores every `RefinementProof` alongside the terminal `chain_hash = H_n`.

### Independent Verification Invariant
`verify_chain(chain)` recomputes every step hash directly from `step.query.as_bytes()`, validates that `(check-sat)` is present, and re-folds `H_n`. Any single-bit mutation to a query string, step hash, pass order, or `chain_hash` causes verification to return `false`.

---

## 3. Proof Certificate Formats (`certificate.rs`)

`probare-refine` supports three standard machine-checkable proof certificate formats:

| Format | Target Solvers | Structural Validation |
|---|---|---|
| **DRAT** | SAT / bit-blasted BV backends | Every non-comment line terminates with `0`; ends with deletion/empty clause |
| **Alethe** | cvc5 / SMT-LIB2 proof production | Balanced S-expressions, explicit `(assume ...)`, `(step ... :rule ...)`, final empty `(cl)` |
| **LSP** | Leibniz Proof Protocol / JSON audit trails | Valid JSON envelope with `"protocol":"LSP"` and `"steps":[...]` |

---

## 4. Offline TCB Checking (`probare-verify::refine_check`)

The standalone air-gapped verifier `probare-verify` independently re-checks refinement chains via `check_chain(steps, expected_logic, chain_hash)` and validates certificates via `check_certificate(format, cert)`. It depends only on `probare-core::sha256`, never invoking untrusted pipeline crates.
