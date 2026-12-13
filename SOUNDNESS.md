# Probare Soundness Specification

Probare v1 is engineered around a single non-negotiable invariant:

> **No false `PROVED` (exit code `0`) and no unconfirmed `REFUTED` (exit code `10`).**

Whenever a target crosses an unmodeled boundary, exceeds its loop unrolling bound `K`, triggers a solver timeout, runs with only one solver, or produces an SMT counterexample that fails concrete replay confirmation, Probare degrades conservatively to `UNKNOWN` / `POSSIBLE_VIOLATION` (exit code `11`) or `ERROR` (exit code `20`).

---

## 1. What Probare Proves

Within loop unrolling bound `K` on the analyzed C / LLVM SSA module:

1. **Spatial Memory Safety (`Oob`, `OobGep`)**: Every modeled stack allocation (`alloca`), global buffer, struct field projection (`getelementptr`), and dereferenced pointer access lies strictly within `[0, object_size - access_width]`.
2. **Initialization Safety (`Uninit`)**: Every byte read from a modeled local allocation was written along every concrete execution prefix reaching that load.
3. **Signed & Unsigned Arithmetic Definedness (`AddNsw`, `SubNsw`, `MulNsw`, `NegMin`, `AddNuw`, `SubNuw`, `MulNuw`)**: Every `nsw`/`nuw` operation is free of two's-complement or unsigned wraparound.
4. **Division & Remainder Safety (`DivZero`, `DivOverflow`)**: Every `sdiv`, `udiv`, `srem`, and `urem` has a non-zero divisor and avoids `INT_MIN / -1`.
5. **Shift Definedness (`ShiftRange`)**: Every `shl`, `lshr`, and `ashr` shifts strictly within `[0, bit_width - 1]`.
6. **Temporal, Refcount, Heap, and Concurrency Checks**: Modeled use-after-free, refcount underflow, unlocked shared-state data races, and heap metadata corruption obligations in `probare-llvm`.
7. **Loop Completeness (`Unwind`)**: A function is reported `PROVED` at bound `K` **only** if the loop-unwinding assertion at iteration `K + 1` is also dual-solver `UNSAT`. If a loop can execute more than `K` iterations, Probare caps the verdict at `UNKNOWN (bound_insufficient)`.

---

## 2. Type-System Unforgeability (`ProvedToken`)

In `crates/probare-verdict`:
- `#![forbid(unsafe_code)]` is enforced unconditionally across the entire workspace.
- `ProvedToken` has a private unit field (`_private: ()`) and does not implement `Default` or `Deserialize`.
- The **only** constructor in the workspace is `probare_verdict::combine_dual_solver`, which mints a `ProvedToken` exclusively when **both** independent solvers (`Z3` and `cvc5`) return `SolverAnswer::Unsat` under approved solver versions.
- Single-solver runs (`--solver z3` or `--solver cvc5`) return `Outcome::ProvedSingleSolver`, which maps to exit code `11` (`UNKNOWN`) and **cannot** mint a `ProvedToken` or emit a `PROVED` `.pch` certificate.

---

## 3. Dual-Solver Consensus (`Z3` + `cvc5`)

SMT solvers are complex C++ codebases with historical soundness bugs. Probare eliminates single-solver trust for `PROVED` verdicts:
- Every verification condition $\text{VC}_i = (\text{PC} \wedge \bigwedge H \Rightarrow G)$ is negated and dispatched independently to **Z3** and **cvc5** over canonical `QF_ABV` SMT-LIB2 (`crates/probare-smt`).
- Solver binaries are checked against `APPROVED_SOLVER_VERSIONS` in `crates/probare-driver/src/manifest.rs` (or an explicit `PROBARE_SOLVER_MANIFEST` file with optional executable SHA-256 pinning). Missing or unapproved solver versions block `PROVED`.
- If one solver returns `unsat` while the other returns `sat`, `unknown`, `timeout`, or crashes, `combine_dual_solver` refuses to mint `ProvedToken` and reports `SolverDisagreement` or `RefutedConfirmed { solver_unsound_suspected: true }`.

---

## 4. Mandatory Replay Confirmation for `REFUTED`

Probare never trusts a solver's `sat` answer at face value:
1. **Logic-IR Concrete Evaluator (`probare-ir::eval` & `probare-llvm::replay`)**: Evaluates hypotheses and the negated safety goal over exact arbitrary-width bit-vectors (`BigBv`) under the solver's model.
2. **Live Sanitizer Oracle (`probare-repro`)**: During `probare audit`, synthesizes a deterministic standalone C reproducer, compiles it with `clang -O0 -g -fno-omit-frame-pointer -fsanitize=address,undefined -fno-sanitize-recover=all`, and executes it under a bounded timeout.
3. If replay does **not** reproduce the violation, Probare downgrades the finding to `UNKNOWN` / `possible_violation` (exit `11`), never `REFUTED` (exit `10`).

---

## 5. Explicit Out-of-Scope Boundaries

Probare v1 does **not** claim to prove:
- Properties beyond loop bound `K` when the `Unwind` obligation fails (explicitly reported as `UNKNOWN` with `bound_insufficient`).
- Inline assembly (`asm`), floating-point semantics, external C/FFI functions whose definitions are absent from the analyzed translation unit, or hardware/microarchitectural faults.
- Correctness of the host C compiler (`clang`) lowering beyond the analyzed LLVM IR, or hardware execution fidelity below the LLVM IR semantics.

---

## 6. `.pch` v2 Cryptographic Attestation

Every audited target can be sealed into a 256-byte `LPCH` v2 header (`PchHeaderV2` in `crates/probare-core/src/pch.rs`) plus deterministic `tar.gz` artifact bundle:
- Commits SHA-256 digests of `target.ll`, `smt_trace.smt2`, `results.json`, and `exploit.c` (zeroed when `PROVED`), alongside verdict, bug class, source line, `K` bound, both solver versions, and Unix timestamp in bytes `[0..192]`.
- Signs bytes `[0..192]` with **Ed25519** into `[192..256]`.
- Standalone verifier `probare-verify` (`< 2 MB`, zero solver dependencies, `< 10 ms`, fail-closed `--key` requirement) verifies the signature and recomputes every attached SHA-256 digest offline.
