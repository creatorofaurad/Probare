# ADR 0003: Why3 stays in the shipped path
- Status: accepted
- Context: Why3 provides a mature VC pipeline and prover drivers, but adds a
  translation layer to the trusted base.
- Decision: ship the Why3 path. Keep a small direct SMT-LIB emitter used only in
  tests to cross-check it.
- Consequences: a Why3 translation bug shows up as a cross-check disagreement.
  Open spike: signed/unsigned bit-vector mapping (spec section 5).
