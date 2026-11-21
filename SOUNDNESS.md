# Probare Soundness Specification

Probare is engineered around a single non-negotiable invariant:

> **No false `PROVED` (exit code `0`) and no unconfirmed `REFUTED` (exit code `10`).**

Whenever a target crosses an unmodeled boundary, exceeds its loop unrolling bound `K`, triggers a solver timeout, uses a single solver, or produces an SMT counterexample that cannot be deterministically replayed, Probare degrades conservatively to `UNKNOWN` / `POSSIBLE_VIOLATION` (exit code `11`).

---

## 1. What Probare Proves

Within loop unrolling bound `K` on the analyzed LLVM SSA module (or unboundedly when verified via inductive `.prb` contracts):

1. **Spatial Memory Safety (`Oob`, `OobGep`)**: Every modeled stack allocation (`alloca`), global buffer, struct field projection (`getelementptr`), and dereferenced pointer access lies strictly within `[0, object_size - access_width]`.
2. **Initialization Safety (`Uninit`)**: Every byte read from a modeled local allocation was written along every concrete execution prefix reaching that load.
3. **Signed & Unsigned Arithmetic Definedness (`AddNsw`, `SubNsw`, `MulNsw`, `NegMin`, `AddNuw`, `SubNuw`, `MulNuw`)**: Every `nsw`/`nuw` operation is free of two's-complement or unsigned wraparound.
4. **Division & Remainder Safety (`DivZero`, `DivOverflow`)**: Every `sdiv`, `udiv`, `srem`, and `urem` has a non-zero divisor and avoids `INT_MIN / -1`.
5. **Shift Definedness (`ShiftRange`)**: Every `shl`, `lshr`, and `ashr` shifts by `[0, bit_width - 1]`.
6. **Loop Completeness (`Unwind`)**: A function is reported `PROVED` at bound `K` **only** if the loop-unwinding assertion at iteration `K + 1` is also dual-solver `UNSAT`. If a loop can execute more than `K` iterations, Probare caps the verdict at `UNKNOWN (bound_insufficient)`.
7. **Contract & Precondition Non-Vacuity (`VacuityWarning`)**: Entry preconditions (`requires` and `--assume` bounds from `probare.assume.toml`) are checked for satisfiability; contradictory assumptions emit an explicit vacuity warning instead of silently proving everything.

---

## 2. Type-System Unforgeability (`ProvedToken`)

In `crates/probare-verdict`:
- `#![forbid(unsafe_code)]` is enforced unconditionally.
- `ProvedToken` has a private unit field (`ProvedToken(())`) and does not implement `Default` or `Deserialize`.
- The **only** constructor in the entire workspace is `probare_verdict::combine_dual_solver`, which mints a `ProvedToken` exclusively when **both** independent solvers return `SolverResult::Unsat` under approved solver versions.
- Single-solver runs (`--solver z3`, `--solver cvc5`, `--solver bitwuzla`, `--solver pantheon`, or `--unbounded` Z3 Spacer) return `Outcome::ProvedSingleSolver`, which maps to exit code `11` (`UNKNOWN`) and **cannot** mint a `ProvedToken` or emit a `PROVED` `.pch` certificate.

---

## 3. Dual-Solver Consensus (`Z3` + `cvc5`)

SMT solvers are complex C++ codebases (~500K+ LoC) and have historical soundness bugs. Probare eliminates single-solver trust for `PROVED` verdicts:
- Every verification condition $\text{VC}_i = (\text{PC} \wedge \bigwedge H \Rightarrow G)$ is negated and dispatched independently to **Z3 (`5.1.0`)** and **cvc5 (`1.4.2`)** over standard SMT-LIB 2 (`QF_ABV` / `QF_UFFPBV`).
- Solver binaries are checked against `APPROVED_SOLVER_VERSIONS` (`crates/probare-driver/src/manifest.rs`). Missing or unapproved solver versions immediately block `PROVED`.
- If one solver returns `unsat` while the other returns `sat`, `unknown`, `timeout`, or crashes, `combine_dual_solver` refuses to mint `ProvedToken` and flags `SolverDisagreement` or `RefutedConfirmed { solver_unsound_suspected: true }`.

---

## 4. Mandatory Replay Confirmation for `REFUTED`

Probare never trusts a solver's `sat` answer at face value:
1. **Logic-IR Concrete Evaluator (`probare_ir::eval` & `probare_llvm::replay`)**: Evaluates all hypotheses and the negated safety goal over exact arbitrary-width bit-vectors (`u128` / `BigBv`) under the solver's model or fuzzer crash witness.
2. **Native Sanitizer Harness Replay (`probare-fuzz triage`)**: Executes the compiled C target instrumented with AddressSanitizer and UndefinedBehaviorSanitizer (`-fsanitize=address,undefined -fno-sanitize-recover=all`) and synthesizes a deterministic standalone C reproduction program (`exploit.c`) verifiable via `gcc`/`clang`.
3. If replay does **not** reproduce the violation, Probare downgrades the finding to `Outcome::PossibleViolation` (exit `11`), never `Outcome::Refuted` (exit `10`).

---

## 5. Out-of-TCB Scope & Explicit Boundaries

Probare does **not** claim to prove:
- Properties beyond loop bound `K` when `Unwind` fails (explicitly reported as `UNKNOWN` and handed off to `probare-fuzz` directed fuzzing).
- Inline assembly (`asm`), external C/FFI library functions whose bodies are absent from the translation unit (modeled conservatively as havoc/`UNKNOWN` in `probare-fuzz map`), concurrency/interrupt interleavings not modeled by the harness, or hardware microarchitectural faults.
- Correctness of user-supplied assumptions (`--assume` / `__probare_requires`), which are recorded verbatim in evidence manifests and audited for vacuity.

---

## 6. `.pch` v2 Cryptographic Attestation

Every `PROVED`, `REFUTED`, or `UNKNOWN` audit produces a 256-byte `LPCH` v2 binary header (`PchHeaderV2` in `crates/probare-core/src/pch.rs`):
- Commits SHA-256 digests of `target.ll`, `smt_trace.smt2`, `results.json`, and `exploit.c` (zeroed when `PROVED`), alongside verdict, bug class, source line, `K` bound, both solver versions, and Unix timestamp in bytes `[0..192]`.
- Signs bytes `[0..192]` using **Ed25519** into `[192..256]`.
- Standalone verifier `probare-verify` (< 2 MB, zero solver dependencies, < 10 ms runtime) checks the Ed25519 signature and recomputes SHA-256 over any attached `tar.gz` artifacts offline.
