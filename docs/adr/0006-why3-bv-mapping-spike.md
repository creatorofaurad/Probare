# ADR 0006: Direct SMT-LIB 2 for Gate 3, Why3 Path Pending Spike
- Status: accepted
- Context: ADR 0003 accepted shipping the Why3 path with SMT-LIB as a test cross-check,
  noting an open spike on signed/unsigned bit-vector mapping. The spike analysis in
  `docs/spikes/why3-bv-mapping.md` identified that Why3's standard `bv` theories treat
  words as unsigned integers (`to_uint`), requiring non-trivial wrappers for signed
  arithmetic, comparisons, and truncating division. Furthermore, `why3` is not installed
  in the current evaluation environment.
- Decision: For Gate 3, use direct SMT-LIB 2 (`QF_ABV` / `QF_BV`) as the primary solver
  interface. Mark ADR 0003 pending this spike and defer the full WhyML emitter implementation
  to Gate 4.
- Consequences:
  - Gate 3 pipelines directly generate standard SMT-LIB 2 scripts, eliminating translation
    layers and semantic divergence in signed bit-vector arithmetic.
  - The solver driver directly invokes SMT solvers (`z3`, `cvc5`).
  - When Why3 is introduced in Gate 4, a custom signed bit-vector theory module will be
    implemented and cross-checked differentially against `probare-smt`.
