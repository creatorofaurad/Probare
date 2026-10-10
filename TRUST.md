# Trusted computing base (v0)

A `Proved` result is only as trustworthy as everything listed here.

**Trusted:** probare-core, probare-syntax, probare-sema, probare-interp,
probare-vcgen, probare-verdict, the Why3 translation, Z3, cvc5, the Lean kernel.

**Mitigations:**
- Z3 and cvc5 must both answer `unsat` (spec 6).
- A `Refuted` needs a concrete replay in the reference interpreter.
- A test-only SMT-LIB path cross-checks the Why3 path.
- A mutation suite and the conformance suite check that known-wrong programs are
  never `Proved`.
- Lean: the VC rules are proven sound (`wp_sound`, Gate 4). This certifies the
  rules, not each individual run.

**Not covered:** generated machine code, hardware, floating point, pointers and
heap (none exist in v0), and specification quality.

Any change to this list needs an ADR.
