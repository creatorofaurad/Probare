# Why3 Bit-Vector Theory Mapping Spike

## 1. Executive Summary & Recommendation

**Recommendation for Gate 3:** Emit **direct SMT-LIB 2** (`QF_BV` / `QF_ABV`) rather than WhyML. Keep Why3 translation deferred for Gate 4.

**Rationale:**
1. **Toolchain Availability:** `why3` is not installed on the execution environment (`which why3` returns empty).
2. **Semantic Impedance Mismatch:** Why3's standard `bv.BV<N>` library treats bit-vectors primarily as unsigned values (`to_uint: t -> int`). Probare supports both signed and unsigned fixed-width integers (`i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`). Mapping signed arithmetic, comparisons, and divisions into Why3 requires either synthetic two's-complement integer wrappers or custom WhyML theories.
3. **Soundness & Simplicity:** SMT-LIB 2 natively specifies exact bit-vector operations with distinct signed and unsigned operators (`bvudiv` vs `bvsdiv`, `bvult` vs `bvslt`, `bvlshr` vs `bvashr`). Direct emission eliminates translation layers in the critical path for Gate 3 conformance.

---

## 2. Why3 `bv` Theories vs SMT-LIB Bit-Vectors

### 2.1 SMT-LIB 2 Bit-Vector Semantics
In SMT-LIB 2:
- Bit-vectors are elements of sort `(_ BitVec m)` representing bitstrings of length $m$.
- Bitstrings are inherently sign-agnostic representations of binary patterns.
- Addition (`bvadd`), subtraction (`bvsub`), and multiplication (`bvmul`) operate modulo $2^m$, which is identical under both two's complement signed and standard unsigned interpretations.
- Signedness is made explicit in relational and non-linear operations:
  - Unsigned comparison: `bvult`, `bvule`, `bvugt`, `bvuge`
  - Signed comparison: `bvslt`, `bvsle`, `bvsgt`, `bvsge`
  - Division and remainder: `bvudiv`/`bvurem` (unsigned) vs `bvsdiv`/`bvsrem` (signed 2's complement truncated towards zero)
  - Shifts: `bvlshr` (logical zero-fill) vs `bvashr` (arithmetic sign-preserving)
  - Extensions: `(_ zero_extend k)` vs `(_ sign_extend k)`

### 2.2 Why3 Standard Library `bv.BV<N>`
Why3 provides parameterized theories `bv.BV8`, `bv.BV16`, `bv.BV32`, `bv.BV64`, etc.
Key characteristics of Why3's `bv` theories:
- **Unsigned Dominance:** The primary projection from bit-vector to mathematical integer is:
  ```whyml
  function to_uint (x: t) : int
  ```
  with the invariant that `0 <= to_uint x < 2^N`.
- **Comparison Operators:** The relational operators defined in `bv.BV<N>` (`ule`, `ult`, `uge`, `ugt`) are strictly unsigned comparisons based on `to_uint`.
- **Signed Interpretation:** To interpret a bit-vector as a signed two's complement integer, Why3 requires defining:
  ```whyml
  function to_int (x: t) : int =
    if nth x (N - 1) then to_uint x - (2^N) else to_uint x
  ```
  Signed comparisons (`sle`, `slt`) are not always provided out of the box in older Why3 standard libraries or require importing specialized signed theories (e.g. `bv.BVConverter` or custom axiomatizations).
- **Division and Modulo Rounding:** SMT-LIB 2 defines `bvsdiv` to truncate toward zero (standard C99/Rust semantics: `(-7) / 2 = -3`). Why3's standard integer theories distinguish Euclidean division (`int.EuclideanDivision`) from computer division (`int.ComputerDivision`). If WhyML expressions lower bit-vector division through integer conversions, subtle rounding discrepancies can introduce verification unsoundness or incompleteness.

---

## 3. Mapping Strategy Analysis

| Dimension | Direct SMT-LIB 2 (`QF_ABV`) | WhyML Emitter (`probare-why3`) |
|---|---|---|
| **Signed Operations** | 1:1 mapping to SMT-LIB standard (`bvsdiv`, `bvslt`, `bvashr`) | Requires custom signed theories or `to_int` conversions |
| **Array Operations** | 1:1 mapping to SMT-LIB `(select a i)`, `(store a i v)` | Requires Why3 `map.Map` or `array.Array` theory bindings |
| **Quantifiers** | Directly supported in `ABV` / `BV` | Supported natively in WhyML logic |
| **Solver Drivers** | Direct CLI invocation of `z3`, `cvc5` | Requires Why3 configuration, prover detection, and driver files |
| **Host Toolchain** | Requires only solver binary | Requires `why3` + solver binaries |
| **Soundness Attack Surface** | Minimal (Probare VCGen -> S-expression AST) | Multiple translation stages (VCGen -> WhyML -> SMT-LIB) |

---

## 4. Decision for Gate 3 and Roadmap for Gate 4

1. **Gate 3 (Immediate):**
   - The primary verification and cross-check pipeline uses direct SMT-LIB 2 emission (`probare-smt`).
   - The driver (`probare-driver`) invokes solvers (`z3`, `cvc5`) directly using SMT-LIB 2 inputs.
   - All conformance test suites are verified against direct SMT-LIB 2 semantics.

2. **Gate 4 (Roadmap):**
   - Once Why3 is installed and configured in the environment, build `probare-why3` with a dedicated WhyML theory module that defines signed bit-vector operations matching SMT-LIB 2 semantics exactly.
   - Run differential verification between `probare-why3` and `probare-smt` across all test suites to confirm equivalence.
