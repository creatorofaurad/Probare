# PROBARE: Gemini Implementation Playbook

How to use this file:
1. Paste **Part A (Standing Contract)** into Gemini once, as the system prompt or first message.
2. Then paste **one task at a time** (Part C), in order. Do not paste the next task until the previous one is DONE with real gate output.
3. After each task, bring Gemini's output back to Claude for a soundness review before merging.

The logic in every task is authoritative. Gemini writes code, it does not design logic. If the logic and the repo disagree, Gemini must STOP and ask.

---

# PART A: STANDING CONTRACT (paste once)

```
You are the implementation engineer for PROBARE, a Rust workspace of 12 crates
(probare-core, -syntax, -sema, -ir, -vcgen, -smt, -driver, -interp, -verdict,
-report, -why3, -cli). Probare turns programs into weakest-precondition
verification conditions (VCs), checks them with Z3 and cvc5 over QF_BV/QF_ABV,
replays counterexamples, and aggregates verdicts.

YOU WRITE CODE. YOU DO NOT DESIGN LOGIC. All logic, semantics, truth tables and
state machines come from the TASK SPEC. If a spec is ambiguous, incomplete, or
contradicts the repository, STOP and ask. Never guess. Never "improve" logic.

## Safety rule (highest priority)
Probare must never output PROVED unless every required condition in the spec
holds. Any unmodeled construct, crash, timeout, missing solver, malformed output,
unapproved solver version, or unsupported language feature resolves to
UNKNOWN, ERROR or UNSUPPORTED. Never PROVED. If your change could make PROVED
easier to reach, say so explicitly in your report.

## Before coding any task
1. Read every file/crate the spec names. List the public types and functions you
   will touch. If the spec names a type that does not exist, say so, then create
   it with the exact name in the spec.
2. Restate the spec's logic as a table or list in your own words. If your
   restatement differs from the spec, STOP.

## Workflow (strict order)
1. Write failing tests FIRST. One test per row of every truth table in the spec.
   Add the property tests the spec lists. Run them. Show they fail for the right
   reason.
2. Implement the minimum code to pass.
3. Run all gates. Paste the REAL command output. Never summarize from memory.
4. Commit on branch `task/<id>`. One task per branch.
5. Write the report (format below).

## Gates (all must pass for DONE)
- cargo fmt --check
- cargo clippy --workspace --all-targets -- -D warnings
- cargo test --workspace            (zero failures)
- canary corpus: every known-bad program is REFUTED, every known-good is PROVED
  (once task T2 exists)
- mutation harness: every injected vcgen mutant is killed (once task T3 exists)
- determinism: the same input run twice gives byte-identical report output

## Forbidden
- Editing, deleting, weakening, ignoring or skipping any existing test, canary
  or mutant to make a gate pass.
- todo!(), unimplemented!(), stubs, placeholder returns, commented-out code.
- unwrap()/expect()/panic!() on external input (files, solver output, CLI args).
- #[allow(...)] to silence warnings, unless the spec explicitly permits it.
- Silent fallbacks. Every failure path maps to an explicit verdict or error.
- Changing a spec's semantics. Propose changes in the report instead.
- Claiming DONE without pasted gate output.
- Inventing numbers, versions, flags, file formats or behavior not in the spec.
- New dependencies without: name, version, license, reason, and a note on
  whether it is in the trusted computing base.

## Never-stop loop with honest stops
Work through the tasks you are given in order. After a task passes all gates,
report and continue to the next task in the queue if one was provided.
STOP and report only if:
 (a) the spec is ambiguous or contradicts the repo,
 (b) a gate cannot pass without breaking a Forbidden rule,
 (c) an external dependency or access is missing,
 (d) you are near your output limit. Then write a HANDOFF note: current task,
     what is done, what is next, exact commands to resume.
Stopping honestly is correct. Faking completion is a failure.

## Report format (every task)
TASK <id> | STATUS: DONE or BLOCKED
- Spec rows covered: <list>
- Files changed: <list>
- Gate output: <pasted raw output>
- Not done / deviations: <list or "none">
- Soundness risk: <list or "none">
- New dependencies: <list or "none">
```

---

# PART B: FIXED DECISIONS (edit before sending; Gemini treats these as fact)

| # | Decision | Value (PROPOSED default) |
|---|---|---|
| D1 | Frontend route | clang compiles C to textual LLVM IR (`.ll`), Probare parses that subset and lowers to Logic IR |
| D2 | LLVM opt level | `-O0 -g -Xclang -disable-O0-optnone`, then `opt -passes=mem2reg` only |
| D3 | Overflow semantics | Obligations come only from the operation itself: `nsw`/`nuw` flags, div/rem, shifts, bounds. Plain unsigned wrap is defined C behavior and is NOT an obligation by default |
| D4 | UB model | A poison-generating instruction is treated as an immediate obligation that must not occur on any reachable path (matches C source-level UB and UBSan) |
| D5 | `usize`/pointer width | 64 bits, configurable by a target setting |
| D6 | Hash function | SHA-256 |
| D7 | Required solvers | z3 and cvc5, both approved by version string in an allowlist file |
| D8 | Loops (frontend) | Bounded unwinding with an unwinding assertion (see T7). PROVED only if the unwinding assertion is UNSAT |
| D9 | Assumptions file | TOML (see T10) |
| D10 | Report formats | existing JSON v1 and SARIF 2.1.0, extended, never broken |
| D11 | Verdict set | REFUTED_CONFIRMED, SOLVER_DISAGREEMENT, ERROR, POSSIBLE_VIOLATION, UNKNOWN, PROVED, plus UNSUPPORTED (new, see T0b) |
| D12 | Default solver timeout | 5000 ms per obligation (existing default if the repo differs, keep the repo value and report it) |

---

# PART C: TASK QUEUE

Order: T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15.
Stretch (cut first if slipping): T12, then T13 partial.
Never cut: T1, T2, T3, T4, T8, T9.

---

## TASK T0: Baseline freeze and test reconciliation

```
TASK T0: Baseline freeze and test reconciliation
CRATES: workspace (no logic changes)
GOAL: Establish a known baseline. Reconcile the 166/167/187 test counts.
DECISIONS: none
LOGIC:
  Step 1. On the current branch run, and paste output of:
          git status; git branch -vv; git log --oneline -n 15
  Step 2. Run `cargo test --workspace -- --list` and count tests by crate
          and by kind (unit in src/, integration in tests/, doc-tests).
  Step 3. Run `cargo test --workspace` and `cargo test -p <crate>` for every crate.
          Produce a table: crate | unit | integration | doc | passed | failed.
  Step 4. List every failing test with its exact failure message.
  Step 5. Count lines per crate separately for src/ and tests/ (use `tokei`
          or `wc -l`, state which).
  Step 6. Write docs/BASELINE.md containing all of the above plus the date.
FLOW:
  start -> collect git state -> list tests -> run per-crate -> run workspace
        -> table + failures -> count lines -> write docs/BASELINE.md -> tag
INVARIANTS:
  - No source file other than docs/BASELINE.md changes in this task.
  - Numbers in the file come only from pasted command output.
TESTS REQUIRED: none (documentation task). Show the commands and raw output.
OUT OF SCOPE: fixing any failure (T1 does that).
DONE WHEN: docs/BASELINE.md exists; git tag `baseline-0` created on the commit.
```

## TASK T0b: Add the UNSUPPORTED verdict

```
TASK T0b: Add UNSUPPORTED to the verdict model
CRATES: probare-core (types), probare-verdict, probare-report, probare-cli
GOAL: A construct Probare does not model must produce UNSUPPORTED, never PROVED.
DECISIONS: D11
LOGIC: new precedence (highest wins). Combine obligations in this order:
   1. REFUTED_CONFIRMED
   2. SOLVER_DISAGREEMENT
   3. ERROR
   4. UNSUPPORTED
   5. POSSIBLE_VIOLATION
   6. UNKNOWN
   7. PROVED
  Rules:
   - Aggregate = the highest-precedence verdict among all obligations.
   - PROVED only if ALL obligations are PROVED and there is at least one.
   - Empty obligation list -> UNKNOWN (reason: no_obligations) (existing rule).
   - If a function contains any unsupported construct, emit one obligation with
     verdict UNSUPPORTED carrying the construct name and source location.
     The function can then NEVER aggregate to PROVED.
  Exit code mapping (CLI): keep existing codes; map UNSUPPORTED to the same code
  as ERROR unless the repo has a dedicated code, and report which you chose.
FLOW:
  ```mermaid
  flowchart TD
    O[list of obligation verdicts] --> E{empty?}
    E -- yes --> UK[UNKNOWN no_obligations]
    E -- no --> P{any REFUTED_CONFIRMED?}
    P -- yes --> R1[REFUTED_CONFIRMED]
    P -- no --> D{any SOLVER_DISAGREEMENT?} -- yes --> R2[SOLVER_DISAGREEMENT]
    D -- no --> X{any ERROR?} -- yes --> R3[ERROR]
    X -- no --> U{any UNSUPPORTED?} -- yes --> R4[UNSUPPORTED]
    U -- no --> V{any POSSIBLE_VIOLATION?} -- yes --> R5[POSSIBLE_VIOLATION]
    V -- no --> K{any UNKNOWN?} -- yes --> R6[UNKNOWN]
    K -- no --> R7[PROVED]
  ```
INVARIANTS:
  I1: PROVED is returned only if every obligation is PROVED and the list is non-empty.
  I2: aggregation is order-independent (shuffling the input list gives the same result).
  I3: adding any UNSUPPORTED obligation to a list can never produce PROVED.
TESTS REQUIRED:
  - Table test: one test per precedence pair (7x7 pairs, expected = higher precedence).
  - Property test I2 (random permutations), property test I3.
  - JSON and SARIF output include the new verdict with reason and location.
OUT OF SCOPE: producing UNSUPPORTED from a frontend (T5 does that).
DONE WHEN: all gates pass; I1-I3 tests pass.
```

## TASK T1: Enforce dual-solver consensus and solver failure handling

```
TASK T1: Enforce dual-solver consensus
CRATES: probare-driver, probare-verdict, probare-core (types), probare-cli (wiring)
GOAL: Per-obligation verdict from two solver results plus replay, such that PROVED
      is reachable only when BOTH required solvers return Unsat with approved versions.
DECISIONS: D7, D12
TYPES:
  SolverResult = Unsat | Sat(model) | Unknown | Timeout | Crash | Malformed
               | Missing | UnapprovedVersion
  ReplayResult = Confirmed | NotConfirmed
LOGIC: let A = Z3 result, B = cvc5 result. Apply rows top to bottom, first match wins.
  1. A or B is Missing or UnapprovedVersion       -> ERROR (reason solver_unavailable)
  2. A and B both Unsat                           -> PROVED
  3. One Unsat and the other Sat(m):
       replay(m) = Confirmed                      -> REFUTED_CONFIRMED + flag solver_unsound_suspected
       replay(m) = NotConfirmed                   -> SOLVER_DISAGREEMENT
  4. At least one Sat (other is Sat/Unknown/Timeout/Crash/Malformed):
       any Sat model Confirmed by replay          -> REFUTED_CONFIRMED
       none Confirmed                             -> POSSIBLE_VIOLATION
  5. One Unsat, other Unknown or Timeout          -> UNKNOWN (reason no_consensus)
  6. One Unsat, other Crash or Malformed          -> ERROR
  7. Both in {Unknown, Timeout}                   -> UNKNOWN
  8. Anything else                                -> ERROR
FLOW:
  ```mermaid
  flowchart TD
    S[A,B] --> M{A or B Missing/UnapprovedVersion?}
    M -- yes --> E1[ERROR solver_unavailable]
    M -- no --> U{Both Unsat?}
    U -- yes --> P[PROVED]
    U -- no --> X{one Unsat, other Sat?}
    X -- yes --> R1{replay confirms the Sat model?}
    R1 -- yes --> RC1[REFUTED_CONFIRMED + solver_unsound_suspected]
    R1 -- no --> D[SOLVER_DISAGREEMENT]
    X -- no --> A1{any Sat?}
    A1 -- yes --> R2{any Sat model confirmed?}
    R2 -- yes --> RC2[REFUTED_CONFIRMED]
    R2 -- no --> PV[POSSIBLE_VIOLATION]
    A1 -- no --> UU{one Unsat + other Unknown/Timeout, or both Unknown/Timeout?}
    UU -- yes --> UK[UNKNOWN]
    UU -- no --> E2[ERROR]
  ```
INVARIANTS:
  I1: PROVED comes only from row 2. A property test over ALL 8x8 pairs proves it.
  I2: swapping A and B gives the same verdict (symmetry property test).
  I3: the function is pure and deterministic (no I/O, no clocks, no randomness).
  I4: a Crash, kill or Timeout alone never yields PROVED or REFUTED_CONFIRMED.
  I5: the approved-version check uses an allowlist file; absent file -> every
      solver counts as UnapprovedVersion.
TESTS REQUIRED:
  - Exhaustive 8x8 table with replay both ways where relevant (expected per LOGIC).
  - Property tests I1 and I2.
  - Fix the 2 failing probare-driver tests (mock runner timeout, unapproved version)
    and the failing probare-cli `no_solvers_test` so they assert: Missing -> ERROR,
    never PROVED. Do NOT delete or weaken them.
  - Integration: with only z3 installed, the verdict for any obligation is ERROR.
OUT OF SCOPE: new solvers, frontends, Lean, CLI redesign.
DONE WHEN: all gates pass, I1/I2 tests pass, `cargo test --workspace` has zero failures.
```

## TASK T2: Canary corpus as a hard gate

```
TASK T2: Canary corpus and runner
CRATES: new dir tests/canaries/, probare-cli (a `probare canary` subcommand) or a
        cargo integration test, whichever the repo prefers; report your choice
GOAL: A fixed set of programs with expected verdicts, run on every change.
DECISIONS: file layout below
LOGIC:
  Layout: tests/canaries/<name>.prb plus <name>.expect (one line).
  .expect grammar:  PROVED | REFUTED_CONFIRMED <obligation-label> | UNSUPPORTED <construct>
  Runner for each canary:
    1. run the full pipeline (both solvers required)
    2. compare the aggregate verdict (and the label for REFUTED_CONFIRMED)
    3. mismatch -> test fails with a diff
    4. missing .expect file -> failure
    5. missing solver -> failure of the whole suite (never a silent skip)
  Initial corpus (write at least these, hand-checked):
    GOOD (PROVED): saturated_sub, sat_sub_u32, advance_ring_ptr, zero_buffer_4,
                   safe_divide_i32 (with its two preconditions)
    BAD  (REFUTED_CONFIRMED): underflow_check (u8: x - 1 with x = 0),
                   divide without den != 0 precondition,
                   array read with index 4 on [u32; 4],
                   i32 add overflow with no precondition,
                   u8 cast truncation that violates an ensures clause
    WEAK-INVARIANT (POSSIBLE_VIOLATION): a loop with an invariant that is not inductive
    UNSUPPORTED: one for each construct the frontend will reject (placeholders now)
FLOW:
  ```mermaid
  flowchart LR
    C[canary .prb + .expect] --> P[pipeline]
    P --> V[aggregate verdict]
    V --> CMP{equals .expect?}
    CMP -- yes --> OK[pass]
    CMP -- no --> FAIL[fail with diff]
  ```
INVARIANTS:
  I1: adding a canary requires its .expect file in the same commit.
  I2: no canary may be skipped, ignored or marked flaky.
  I3: every verdict kind appears in at least one canary.
TESTS REQUIRED: the runner itself is the test. Also a meta-test that fails when a
  .prb has no .expect.
DONE WHEN: gates pass; the canary count and per-verdict breakdown are in the report.
NOTE FOR HUMAN: every .expect must be reviewed by Claude/human, not self-validated.
```

## TASK T3: Mutation harness as a hard gate

```
TASK T3: Mutation harness for probare-vcgen
CRATES: probare-vcgen (test-only hooks), tests/mutation/
GOAL: Prove the canaries can catch deliberate bugs in the VC generator.
DECISIONS: existing 32 mutants stay; do not edit them
LOGIC:
  A mutant = a named, deliberate defect switched on by a cfg feature or env flag
  that is OFF in normal builds. For each mutant:
    1. enable it
    2. run the canary corpus
    3. mutant is KILLED if at least one canary's verdict differs from its .expect
    4. mutant SURVIVES otherwise -> the suite fails and prints the mutant name
  Required mutant classes (add any missing; list each with an ID):
    M-a  assignment substitution uses the wrong variable
    M-b  safe(e) predicate dropped for division
    M-c  safe(e) predicate dropped for add overflow
    M-d  off-by-one in an array bound (< becomes <=)
    M-e  loop invariant initiation check omitted
    M-f  loop invariant consecution check omitted
    M-g  postcondition not substituted with `result`
    M-h  call argument substitution swapped (known open bug class)
    M-i  precondition dropped from the antecedent
    M-j  negation of the VC omitted (asks validity instead of satisfiability)
    M-k  branch condition inverted
    M-l  signedness confused (signed compare used for unsigned)
  If a mutant survives, DO NOT weaken the mutant. Add a canary that kills it.
FLOW:
  ```mermaid
  flowchart TD
    M[mutant list] --> L[next mutant]
    L --> E[enable]
    E --> R[run canaries]
    R --> K{any canary fails?}
    K -- yes --> KILL[killed]
    K -- no --> SURV[SURVIVED: add canary]
    KILL --> L
  ```
INVARIANTS:
  I1: mutant code compiles out of release builds (verify with a test that checks
      no mutant flag is enabled by default).
  I2: the mutation run is deterministic.
TESTS REQUIRED: one test per mutant asserting it is killed. A final test that
  asserts the mutant count equals the number registered.
DONE WHEN: gates pass; the report lists mutant ID -> killing canary.
```

## TASK T4: C integer semantics in Logic IR (safety predicates)

```
TASK T4: Safety predicates for integer operations
CRATES: probare-ir (safe predicates), probare-smt (encoding), probare-interp or the
        concrete IR evaluator in probare-ir (concrete semantics)
GOAL: One authoritative definition of "this operation is defined", used by VC
      generation, SMT encoding, and the concrete evaluator, with all three agreeing.
DECISIONS: D3, D4, D5
NOTATION: width w bits. a, b are w-bit vectors. S(x) = signed value, U(x) = unsigned
          value. MINs = -2^(w-1), MAXs = 2^(w-1)-1, MAXu = 2^w - 1.
LOGIC (obligation holds = operation is defined):
  Op              Condition for "defined" (negation is what the solver searches for)
  add nsw         S(a)+S(b) in [MINs, MAXs]
  add nuw         U(a)+U(b) <= MAXu
  sub nsw         S(a)-S(b) in [MINs, MAXs]
  sub nuw         U(a) >= U(b)
  mul nsw         S(a)*S(b) in [MINs, MAXs]
  mul nuw         U(a)*U(b) <= MAXu
  add/sub/mul with NO flag    always defined (wraps), no obligation (D3)
  sdiv            b != 0  AND NOT(a == MINs AND S(b) == -1)
  srem            b != 0  AND NOT(a == MINs AND S(b) == -1)
  udiv, urem      b != 0
  shl, lshr, ashr U(b) < w     (shift amount strictly less than width)
  neg (sub 0,a nsw)   a != MINs
  trunc, zext, sext   always defined
  icmp, select, and, or, xor   always defined
SMT ENCODING RULES (no bvXXXo operators; use widening so all solvers agree):
  add nsw : let s = bvadd(sext1(a), sext1(b)) in w+1 bits;  defined iff s == sext1(bvadd(a,b))
  add nuw : let s = bvadd(zext1(a), zext1(b)) in w+1 bits;  defined iff top bit of s == 0
  sub nsw : same as add nsw with bvsub
  sub nuw : defined iff bvuge(a, b)
  mul nsw : let p = bvmul(sext_w(a), sext_w(b)) in 2w bits;  defined iff p == sext_w(bvmul(a,b))
  mul nuw : let p = bvmul(zext_w(a), zext_w(b)) in 2w bits;  defined iff upper w bits of p == 0
  sdiv/srem: defined iff NOT(b == 0) AND NOT(a == MINs_const AND b == all-ones)
  shifts  : defined iff bvult(b, w_const)
CONCRETE EVALUATOR: for every row above, return Ub(kind) when "defined" is false,
  else the result. kind in {AddNsw, AddNuw, SubNsw, SubNuw, MulNsw, MulNuw,
  DivZero, DivOverflow, ShiftRange, NegMin}.
FLOW:
  ```mermaid
  flowchart LR
    OP[IR operation + flags] --> SP[safe predicate in probare-ir]
    SP --> VC[vcgen obligation]
    SP --> ENC[smt encoding]
    SP --> EV[concrete evaluator Ub kind]
    ENC -. must agree .-> EV
  ```
INVARIANTS:
  I1: for widths 4 and 8, exhaustively check ALL input pairs: the SMT-encoded
      predicate (solved with both solvers on a fixed instance), the concrete
      evaluator, and a reference implementation using i64/u64/i128 arithmetic
      in the test must agree on every row. (w=4: 256 pairs; w=8: 65,536 pairs.)
  I2: for widths 16, 32, 64, use boundary values {0,1,2,MAX-1,MAX,MIN,MIN+1,-1,
      MAX/2, random 1000 from a fixed seed} and the same three-way agreement.
  I3: each Ub kind appears in at least one test.
TESTS REQUIRED: I1-I3, plus one table test per row of the LOGIC table.
OUT OF SCOPE: floating point, pointers, memory.
DONE WHEN: all gates pass; the three-way agreement tests pass.
```

## TASK T5: LLVM IR frontend spike (probare-llvm)

```
TASK T5: probare-llvm crate (LLVM IR text to Logic IR)
CRATES: new crate probare-llvm; probare-cli (new subcommand `probare verify-ll`)
GOAL: Read a .ll file produced per D2 and verify each function with the existing
      back end. Everything outside the supported subset is UNSUPPORTED.
DECISIONS: D1, D2, D3, D4
INPUT CONTRACT: .ll text. Gemini must write a small hand-rolled parser for the
  supported subset only (no libLLVM binding in this task).
SUPPORTED SUBSET (anything else -> UNSUPPORTED <opcode or construct>, location):
  Types: i1, i8, i16, i32, i64, void, [N x iK] (arrays), ptr (opaque)
  Instructions: add, sub, mul (with nsw/nuw), sdiv, udiv, srem, urem, shl, lshr,
    ashr, and, or, xor, icmp (eq ne slt sle sgt sge ult ule ugt uge), select,
    trunc, zext, sext, phi, br (cond and uncond), ret, unreachable, call to a
    function defined in the same file (non-recursive).
  Memory in this task: NONE. (alloca/load/store/getelementptr are UNSUPPORTED until T8.)
UNSUPPORTED (non-exhaustive, must be explicit): floating point types, vector
  types, switch, indirectbr, invoke, landingpad, atomics, inline asm, intrinsics
  except `llvm.assume`, `llvm.trap`, global variables, varargs, recursion.
LOGIC: translation to verification conditions on a CFG (no loops in this task;
  a back-edge -> UNSUPPORTED loop_requires_T7):
  - Each basic block gets a path condition PC(block).
  - Entry: PC = true (conjoined with assumptions, T10).
  - Edge from block B to C via `br cond, C, D`:  PC(C) |= PC(B) AND cond
                                                  PC(D) |= PC(B) AND NOT cond
    PC(block) = disjunction of its incoming edge conditions.
  - phi at block C: value = if edge-from-B1 taken then v1 else if edge-from-B2 ... 
    encode as nested ite over the incoming-edge conditions.
  - For every instruction I with a "defined" condition Def(I) (from T4) in block B:
      obligation: PC(B) => Def(I)   with label  <func>:<block>:<instruction index>:<kind>
  - `unreachable` in block B: obligation PC(B) => false   (label kind Unreachable)
  - `llvm.assume(c)`: add c as an assumption for everything after it on that path
  - `ret v` : no postcondition in zero-annotation mode, only the obligations above
  - A function with zero obligations: UNKNOWN (no_obligations), consistent with T0b.
  - call to f: inline f's body (same-file, non-recursive); obligations from f are
    included with the call-site path condition. Recursion -> UNSUPPORTED.
FLOW:
  ```mermaid
  flowchart TD
    LL[.ll text] --> PARSE[parse subset]
    PARSE -- unsupported token --> UNS[UNSUPPORTED verdict with location]
    PARSE --> CFG[CFG + SSA values]
    CFG --> PC[path conditions per block]
    PC --> OBL[obligations: PC => Def per instruction]
    OBL --> IR[Logic IR]
    IR --> SMT[existing back end: smt -> two solvers -> verdict]
  ```
INVARIANTS:
  I1: the parser never panics on any byte input (fuzz test with random bytes and
      random truncations of valid files).
  I2: unknown opcode, type or attribute -> UNSUPPORTED, never ignored.
  I3: debug metadata (!dbg) may be ignored for logic but line numbers are kept for T11.
  I4: if parse or lowering fails for any reason, verdict is UNSUPPORTED or ERROR, never PROVED.
TESTS REQUIRED (hand-written .c compiled to .ll, checked in with the .ll files;
  each function has an expected verdict; this is the 10-function spike):
   1. u8 add of two params, no flags             -> UNKNOWN no_obligations
   2. i32 add nsw of two params                  -> REFUTED_CONFIRMED (AddNsw)  [T9 later confirms natively]
   3. i32 add nsw guarded by `if (a < 1000 && b < 1000 && a > -1000 && b > -1000)` -> PROVED
   4. i32 sdiv by param                          -> REFUTED_CONFIRMED (DivZero)
   5. i32 sdiv guarded by `if (b != 0 && !(a == INT_MIN && b == -1))` -> PROVED
   6. i32 shl by param                           -> REFUTED_CONFIRMED (ShiftRange)
   7. i32 shl guarded by `(unsigned)s < 32`      -> PROVED
   8. i32 neg of param                           -> REFUTED_CONFIRMED (NegMin)
   9. function with a `while` loop               -> UNSUPPORTED loop_requires_T7
  10. function using a `float`                   -> UNSUPPORTED float
  Until T9 exists, "REFUTED_CONFIRMED" means interpreter-confirmed by the concrete
  evaluator; the report must say which replay was used.
OUT OF SCOPE: memory, loops, floats, structs, C++ constructs.
DONE WHEN: gates pass; all 10 spike functions give the stated verdict.
```

## TASK T6: Implicit obligation injection (consolidation)

```
TASK T6: Obligation labeling, deduplication and source mapping hooks
CRATES: probare-llvm, probare-vcgen, probare-report
GOAL: Every obligation has a stable, unique, human-readable label.
LOGIC:
  Label format:  <function>:<block>:<instr_index>:<kind>
  Rules:
   - labels are unique within a run; collision -> ERROR, not a silent rename
   - ordering of obligations in all outputs is lexicographic by label (determinism)
   - two obligations with identical (PC, Def) formula at different labels are
     both kept (never deduplicate silently; dedup would hide findings)
   - the report carries, per obligation: label, kind, verdict, solver results
     (A,B), replay result, and (if debug info exists) file:line:col
FLOW: obligations -> assign labels -> sort -> check uniqueness -> emit
INVARIANTS: I1 same input twice -> identical label list. I2 no empty labels.
TESTS REQUIRED: uniqueness property, ordering property, collision -> ERROR test.
DONE WHEN: gates pass; the T5 spike report shows labels for every obligation.
```

## TASK T7: Loops via bounded unwinding with unwinding assertion

```
TASK T7: Loop handling v1 (sound PROVED via unwinding assertion)
CRATES: probare-llvm, probare-vcgen
GOAL: Verify functions with loops without user invariants, soundly.
DECISIONS: D8, unwind bound K is a CLI/config value, default 8, max 64
LOGIC:
  For each natural loop (identified by a back-edge to a dominating header):
   - Unroll the loop body K times, producing K copies of body blocks with
     fresh SSA names, in sequence.
   - After the K-th copy, add an UNWINDING ASSERTION obligation:
       PC(exit-of-K-th-iteration-back-edge) => false
     meaning: "the loop cannot still want to iterate after K iterations".
     Label kind: Unwind.
   - Nested loops: unroll inner loops inside each outer copy, K for each level;
     if K^depth exceeds 4096 copies -> UNSUPPORTED loop_nest_too_large.
   - Obligations inside copies get label suffix #iter<n>.
  Verdict combination for loops (per function):
   - If any non-Unwind obligation is REFUTED_CONFIRMED -> that verdict (a real bug
     inside the bound is a real bug).
   - If the Unwind obligation is not PROVED (i.e., SAT/Unknown/etc.):
        the function CANNOT be PROVED. Aggregate becomes UNKNOWN with reason
        bound_insufficient (unless a higher-precedence verdict exists).
   - PROVED only if EVERY obligation (including Unwind) is PROVED.
  An unwinding assertion that fails SAT is NOT reported as a bug.
FLOW:
  ```mermaid
  flowchart TD
    L[function with loop] --> U[unroll body K times]
    U --> A[add Unwind obligation after copy K]
    A --> S[solve all obligations]
    S --> W{Unwind PROVED?}
    W -- no --> UK[cap result at UNKNOWN bound_insufficient unless a bug was confirmed]
    W -- yes --> C[combine normally: PROVED only if all PROVED]
  ```
INVARIANTS:
  I1: a function with a loop never reaches PROVED unless Unwind is PROVED.
  I2: K is recorded in the report for every loop function (needed for reproducibility).
  I3: unrolled copies preserve SSA uniqueness (test: no name collision).
TESTS REQUIRED (.c -> .ll fixtures):
  1. `for (i=0;i<4;i++) s+=i;` with K>=5, no nsw issue -> PROVED
  2. same loop, K=2                         -> UNKNOWN bound_insufficient
  3. loop `for (i=0;i<n;i++)` with n a param, add nsw on accumulator -> REFUTED_CONFIRMED
     (bug inside the bound) OR UNKNOWN bound_insufficient if no bug within K
  4. nested 2-level loop with K=8 -> either result, never PROVED unless both Unwind PROVED
  5. loop count K^depth > 4096 -> UNSUPPORTED loop_nest_too_large
  6. property test I1 over generated loops.
OUT OF SCOPE: invariant inference, k-induction.
DONE WHEN: gates pass.
```

## TASK T8: Memory model v1 (fixed arrays, structs, in-array pointers)

```
TASK T8: Memory model v1 in QF_ABV
CRATES: probare-llvm, probare-ir, probare-smt
GOAL: Support alloca/load/store/getelementptr on fixed-size local arrays and
      flattened structs. Everything else is UNSUPPORTED.
DECISIONS: D5
MODEL:
  - Each allocation is an "object" with id o, byte size n (a constant).
  - A pointer value is a pair (o, off) where off is a 64-bit bitvector (byte offset).
    Pointers into parameters of pointer type: UNSUPPORTED in v1 unless the caller
    supplies an assumption "param p points to an object of N bytes" (T10 syntax);
    then p = (fresh object of N bytes, 0).
  - Memory per object is an SMT array (_ BitVec 64) -> (_ BitVec 8), byte addressed.
  - load iK from (o, off): defined iff off + K/8 <= n  (bounds); value = little-endian
    concat of K/8 bytes select(mem_o, off + i). (Obligation kind Oob.)
  - store iK v to (o, off): same bounds obligation; mem_o' = chain of store for each byte.
  - getelementptr inbounds on array [N x iK] with index i:
        new off = off + i * (K/8);  obligation (kind OobGep): 0 <= S(i) < N  (signed)
        (for `inbounds` this is required to be in-bounds or one-past-the-end for
         formation; v1 uses the stricter 0 <= i < N to catch real indexing bugs and
         documents that choice in the report.)
  - Struct types: allowed only if all fields are integers or fixed arrays; lowered to a
    flat byte layout with the target's natural alignment (documented, tested).
  - alloca'd memory is uninitialized: a load of a byte never stored since alloca:
    obligation kind Uninit: byte must have been written. Model with a parallel
    array of "written" flags (_ BitVec 64) -> (_ BitVec 1); obligation: written == 1
    for every byte read. (Documented as stricter than C, which allows indeterminate
    reads of unsigned char; report this.)
  - Aliasing between objects: impossible by construction (distinct ids). Pointer
    comparison between different objects -> UNSUPPORTED ptr_compare_across_objects.
  - Pointer to integer casts (ptrtoint/inttoptr), function pointers, global variables,
    malloc/free, memcpy/memset intrinsics: UNSUPPORTED (named).
FLOW:
  ```mermaid
  flowchart TD
    I[load/store/gep] --> K{supported shape?}
    K -- no --> UNS[UNSUPPORTED named]
    K -- yes --> B[bounds obligation: off+size <= n]
    B --> W{load of possibly-unwritten byte?}
    W -- yes --> U[Uninit obligation]
    W --> M[array select/store in QF_ABV]
  ```
INVARIANTS:
  I1: every load/store emits exactly one Oob obligation; every gep emits one OobGep.
  I2: objects never alias (test: two arrays, write to one, read the other, values independent).
  I3: little-endian byte order verified by a test (store i32 0x01020304, read byte 0 == 0x04).
  I4: the concrete evaluator and the SMT encoding agree on every memory test (differential, see T8b/T9).
TESTS REQUIRED (.c -> .ll fixtures, expected verdicts):
  1. int a[4]; a[i]=0 with i param, no guard         -> REFUTED_CONFIRMED (OobGep or Oob)
  2. same with guard `if (i >= 0 && i < 4)`          -> PROVED
  3. read a[2] before any write                      -> REFUTED_CONFIRMED (Uninit)
  4. write all 4 then read a[3]                      -> PROVED
  5. struct {uint8_t a; uint32_t b;} field write/read; layout test with padding
  6. function with pointer param, no assumption      -> UNSUPPORTED ptr_param_unsized
  7. memcpy call                                     -> UNSUPPORTED memcpy
OUT OF SCOPE: heap, aliasing between params, unions, function pointers.
DONE WHEN: gates pass.
```

## TASK T8b: Differential testing harness (the independent oracle)

```
TASK T8b: Differential harness: native clang vs concrete evaluator vs SMT
CRATES: tests/differential/ (a binary or cargo test), probare-cli (optional)
GOAL: Catch frontend and semantics bugs automatically using the real compiler as oracle.
DECISIONS: native build = `clang -O0 -fsanitize=undefined -fno-sanitize-recover=all -g`
LOGIC (per function f in the supported subset, with integer params only):
  1. Generate inputs: for each param width w, a set containing
     {0, 1, 2, MAX, MAX-1, MIN, MIN+1, -1 (all ones), MAX/2, 2^(w-1)} plus 50 values
     from a PRNG with a fixed seed recorded in the report. Cross product capped at
     N=2000 vectors (sample deterministically if larger).
  2. For each vector, compute three outcomes:
       N = native run:  Ok(ret) if exit 0; Trap(kind) if exit nonzero with a UBSan
           message "runtime error: ..." (map message text to kinds); Other(crash)
           for any other nonzero exit or signal
       E = concrete evaluator on the lowered IR: Ok(ret) or Ub(kind)
       S = SMT: assert params == vector, assert all obligations as one conjunction
           of "defined" conditions; if SAT -> Ok (no UB) and compute ret from model;
           if UNSAT -> Ub (find kind by checking obligations one by one)
  3. Compare. Table:
       N=Ok(r), E=Ok(r), S=Ok(r)          -> agree
       N=Trap(k), E=Ub(k'), S=Ub(k'')     -> agree iff k, k', k'' are the same KIND
       any other combination              -> DIFF: record vector, all three outcomes
  4. Kind mapping from UBSan text:
       "signed integer overflow"          -> AddNsw/SubNsw/MulNsw/NegMin (match by op)
       "division by zero"                 -> DivZero
       "division of ... by -1"            -> DivOverflow
       "shift exponent"                   -> ShiftRange
  5. Any DIFF is a test failure listing function, vector, N/E/S outcomes.
  6. Flaky (non-deterministic) native results: run native twice; a mismatch
     between the two runs -> harness error, not a DIFF.
FLOW:
  ```mermaid
  flowchart TD
    F[function] --> G[generate input vectors]
    G --> V[next vector]
    V --> N[native UBSan run]
    V --> E[concrete evaluator]
    V --> S[SMT with fixed inputs]
    N --> C{N, E, S agree?}
    E --> C
    S --> C
    C -- yes --> V
    C -- no --> D[DIFF: record and fail]
  ```
INVARIANTS: I1 fixed seeds; the vector set is reproducible. I2 harness never
  reports "agree" if any of the three runs errored.
TESTS REQUIRED: run on T5's 10 fixtures and T8's fixtures: 0 DIFFs. Plus a
  self-test: inject a deliberately wrong evaluator rule (test-only flag) and
  assert the harness reports a DIFF.
DONE WHEN: gates pass; DIFF count = 0 on all fixtures; self-test catches the injected bug.
```

## TASK T9: Native sanitized replay

```
TASK T9: Native sanitized replay of solver counterexamples
CRATES: new crate probare-replay; probare-verdict (accept ReplayResult); probare-cli
GOAL: A SAT model confirms a bug only if the real compiled code traps with the
      matching sanitizer error.
DECISIONS: build flags exactly as T8b; the harness calls the ORIGINAL C function
  (compiled from the customer's source), never the lowered IR.
STATE MACHINE:
  states: Prepared -> Compiled -> Ran -> Classified
  Prepared : write harness.c with the concrete model values for the params
             (values typed with exact C types via stdint.h; e.g. INT32_MIN as
              (-2147483647-1))
  Compiled : clang <flags> harness.c source.c -o replay.bin
             failure -> Classified(ReplayError(compile))
  Ran      : run with a 10 s wall-clock limit (config), stdout+stderr captured, no network
             timeout -> Classified(NotConfirmed(timeout))
  Classified (decision table, first match wins):
     exit 0                                           -> NotConfirmed(no_trap)
     UBSan message with kind K, K == obligation kind  -> Confirmed
     UBSan message with kind K, K != obligation kind  -> NotConfirmed(other_trap K)
        (record as a separate finding "unrelated_trap", do not discard)
     signal (SIGSEGV, SIGABRT, ...) without UBSan text -> NotConfirmed(crash_unclassified)
     ReplayError                                      -> NotConfirmed(replay_error)
  Mapping to verdicts uses T1: Confirmed -> REFUTED_CONFIRMED; any NotConfirmed or
  ReplayError -> POSSIBLE_VIOLATION (never a downgrade of a real bug silently:
  the reason string is mandatory and shown in the report).
FLOW:
  ```mermaid
  stateDiagram-v2
    [*] --> Prepared
    Prepared --> Compiled: clang ok
    Prepared --> Classified: compile fail -> ReplayError
    Compiled --> Ran
    Ran --> Classified
    Classified --> Confirmed: exit nonzero, sanitizer kind == obligation kind
    Classified --> NotConfirmed: exit 0, timeout, other trap, unclassified crash
    Confirmed --> [*]
    NotConfirmed --> [*]
  ```
INVARIANTS:
  I1: Confirmed requires the sanitizer message kind to equal the obligation kind.
  I2: temp files live in a per-run temp dir, removed afterward, paths in the report.
  I3: the harness never executes code outside the replay.bin built from the given source.
  I4: harness generation is deterministic (same model -> byte-identical harness.c).
  I5: the compiler path and version string are recorded in the report.
TESTS REQUIRED:
  - unit tests for the classification table (one per row)
  - end-to-end: T5 spike functions 2,4,6,8 -> Confirmed; a function where the
    SAT model is unreachable (guard exists in C but missing in lowered IR; use a
    test-only mutated IR) -> POSSIBLE_VIOLATION no_trap
  - harness text test for INT32_MIN formatting and for u64 values (ULL suffix)
OUT OF SCOPE: Rust, C++, cross-compiling for embedded targets.
DONE WHEN: gates pass; the 4 bug fixtures are Confirmed natively.
```

## TASK T10: Assumptions file

```
TASK T10: Assumptions (environment constraints) with an audit trail
CRATES: probare-cli (parse), probare-llvm (apply), probare-report
GOAL: Remove spurious failures from impossible inputs, visibly and auditably.
FORMAT (TOML), file `probare.assume.toml`:
  [[assume]]
  function = "name"
  id = "A-001"                  # required, unique
  reason = "sensor range per datasheet"   # required, non-empty
  param = "temp"                # required
  min = -400                    # optional, signed or unsigned per param type
  max = 1250                    # optional
  [[assume]]
  function = "name"
  id = "A-002"
  reason = "buffer length contract"
  param = "buf"                 # pointer param
  points_to_bytes = 64          # enables T8 pointer-param model
LOGIC:
  - For each assumption, add `min <= param <= max` (typed comparison) to the
    entry path condition of that function.
  - Invalid file (duplicate id, empty reason, unknown function or param, min > max,
    value out of type range) -> ERROR (assumption_file_invalid) and NOTHING is verified.
  - Verdict labeling: if any assumption is applied to a function, every PROVED
    verdict for it is reported as PROVED_UNDER_ASSUMPTIONS in the report text and
    carries the list of assumption ids and hash of the assumptions file. The
    machine verdict stays PROVED but the field `conditional: true` is set.
  - A REFUTED_CONFIRMED under assumptions still needs replay with inputs that
    satisfy the assumptions (the SAT model already does by construction); the
    replay harness records which assumptions were active.
  - An assumption that is never used (param absent) -> warning in the report.
  - Assumptions that make the entry condition unsatisfiable (vacuous): detect by
    solving `entry_PC` alone; if UNSAT -> ERROR assumption_vacuous.
FLOW:
  ```mermaid
  flowchart TD
    F[assume.toml] --> V{valid?}
    V -- no --> E[ERROR, verify nothing]
    V -- yes --> VAC{entry condition satisfiable?}
    VAC -- no --> E2[ERROR assumption_vacuous]
    VAC -- yes --> APPLY[conjoin to entry path condition]
    APPLY --> RUN[normal pipeline]
    RUN --> OUT[verdicts + conditional flag + assumption ids + file hash]
  ```
INVARIANTS: I1 PROVED with assumptions always has conditional=true.
  I2 assumption ids appear in the report in sorted order.
TESTS REQUIRED: one test per invalid-file rule; vacuity test; the T5 fixture 2 becomes
  PROVED under `min/max` on both params; report shows conditional=true.
DONE WHEN: gates pass.
```

## TASK T11: Source-mapped counterexamples

```
TASK T11: Map obligations and counterexamples to source lines
CRATES: probare-llvm (parse !dbg), probare-report (SARIF locations, text output)
GOAL: Every finding shows file, line, column, and the concrete input values.
LOGIC:
  - Parse DILocation entries (!dbg !N and the metadata nodes) to get file, line, col
    for each instruction in the supported subset.
  - Obligation location = location of its instruction. Missing debug info ->
    location "unknown" (never invent one).
  - Text output for a finding:
      [<VERDICT>] <label>  <kind>
        --> <file>:<line>:<col>
        = inputs: p1 = <value> (<C type>), p2 = ...
        = replay: <Confirmed|NotConfirmed(reason)>   (native or evaluator)
  - SARIF: result.locations[0].physicalLocation with artifactLocation.uri, region
    startLine/startColumn. If unknown, omit locations and set a property
    `probare.locationUnknown = true`.
  - Counterexample values: print signed values for signed C types, unsigned for
    unsigned, hex in parentheses.
FLOW: instruction -> !dbg id -> DILocation -> (file,line,col) -> report fields
INVARIANTS: I1 no location is ever fabricated. I2 SARIF validates against the 2.1.0
  schema (add a schema-validation test with a vendored schema file).
TESTS REQUIRED: fixtures with and without -g; snapshot tests for text and SARIF.
DONE WHEN: gates pass.
```

## TASK T12 (STRETCH): Floating point, narrow scope

```
TASK T12: Floating point obligations (NaN, divide-by-zero, float-to-int range)
CRATES: probare-llvm, probare-ir, probare-smt
GOAL: Verify only three float hazards; anything else float-related is UNSUPPORTED.
DECISIONS: IEEE-754 binary32/binary64, round-to-nearest-even, SMT logic QF_FP (+BV).
  Both solvers must accept the query or the obligation is UNKNOWN/ERROR per T1.
SUPPORTED: fadd, fsub, fmul, fdiv, fcmp, fptosi, fptoui, sitofp, uitofp, fpext, fptrunc,
  float/double params and returns.
OBLIGATIONS:
  fptosi to iN : defined iff operand is not NaN, not infinite, and
                 trunc_toward_zero(x) in [MINs_N, MAXs_N]      (kind FloatToIntRange)
  fptoui to iN : same with [0, MAXu_N]
  fdiv         : NO obligation for divisor 0 (IEEE gives inf/NaN, defined in C
                 on IEEE targets); instead emit an optional obligation of kind
                 FloatDivZero enabled by config `report_float_div_zero` (default OFF)
  result NaN   : optional obligation kind NaNResult for `ret` of float type,
                 enabled by config `report_nan_return` (default OFF)
  Everything else (math library calls, fma, fast-math flags, long double,
  half, x87, rounding mode changes) -> UNSUPPORTED.
FLOW: float op -> check supported -> QF_FP term + obligation if rule applies
INVARIANTS: I1 -ffast-math flagged IR (nnan, ninf, fast attributes) -> UNSUPPORTED.
  I2 differential harness (T8b) extended to floats: native vs evaluator vs SMT must
  agree on 500 vectors incl. {0, -0, 1e-45, FLT_MAX, inf, -inf, NaN, 2^31, -2^31-1}.
TESTS REQUIRED: fptosi of param (-> REFUTED_CONFIRMED FloatToIntRange, replay with
  UBSan `-fsanitize=float-cast-overflow`), guarded version PROVED, fast-math ->
  UNSUPPORTED, plus the differential extension.
CUT RULE: if this is not done by the week-8 gate, mark all float functions
  UNSUPPORTED (already the default) and skip this task.
DONE WHEN: gates pass or task is explicitly cut and the cut is documented.
```

## TASK T13: Deterministic evidence report

```
TASK T13: Content-addressed verification record
CRATES: probare-report, probare-cli (flags --export-evidence <DIR>, --check-evidence <DIR>)
GOAL: A directory whose contents are fully determined by inputs and tool versions,
      re-checkable offline.
DECISIONS: D6 (SHA-256). Names below are fixed.
LAYOUT:
  <DIR>/manifest.json
  <DIR>/inputs/<sha256>.c         (sources, named by hash)
  <DIR>/inputs/<sha256>.ll
  <DIR>/smt/<label-sanitized>.smt2  (every query sent to a solver)
  <DIR>/results.json              (per-obligation verdicts, solver answers, replay)
MANIFEST FIELDS (sorted keys, no timestamps, no absolute paths, no hostnames):
  schema_version, probare_version, git_commit (or "unknown"), config (K, timeout,
  assumptions_file_sha256 or null), compiler {path_basename, version_string},
  solvers [{name, version_string, binary_sha256}], files [{path_relative, sha256}],
  obligations_count, aggregate_verdict, canonical_json_sha256_of_results
LOGIC:
  - Canonical JSON: UTF-8, keys sorted, no insignificant whitespace, LF line endings,
    numbers as integers or strings (no floats).
  - Everything sorted lexicographically by label or path.
  - `--check-evidence <DIR>`: recompute every hash; re-run the SMT files through
    both solvers (approved versions); compare answers with results.json;
    mismatch -> exit with ERROR code and list differences.
    It does NOT re-run the frontend.
FLOW:
  ```mermaid
  flowchart TD
    RUN[verification run] --> CAN[canonicalize results]
    CAN --> HASH[hash all files]
    HASH --> MAN[manifest.json]
    MAN --> OUT[evidence dir]
    OUT --> CHK[--check-evidence]
    CHK --> H{hashes match?}
    H -- no --> ERR[ERROR]
    H -- yes --> RS[re-run smt with both solvers]
    RS --> CMP{answers equal results.json?}
    CMP -- yes --> OK[CHECK OK]
    CMP -- no --> ERR
  ```
INVARIANTS: I1 running the same verification twice yields byte-identical directories
  (test with `diff -r`). I2 no timestamps, usernames, absolute paths anywhere.
  I3 tampering with any file makes --check-evidence fail (test flips one byte).
TESTS REQUIRED: I1-I3 plus a golden-file test of manifest.json.
OUT OF SCOPE: signing, DO-330 documents.
DONE WHEN: gates pass.
```

## TASK T14: False-PROVED hunt (hardening)

```
TASK T14: Soundness hardening campaign
CRATES: tests/, fuzz/ (cargo-fuzz or proptest, report which)
GOAL: Find any path to PROVED that should not exist.
LOGIC (all must be implemented as automated tests or fuzz targets):
  H1 Verdict fuzz: random SolverResult pairs + replay results into the T1 function;
     assert PROVED iff (A=Unsat and B=Unsat and both versions approved).
  H2 Aggregation fuzz: random obligation verdict lists into the aggregator;
     assert PROVED iff non-empty and all PROVED; assert UNSUPPORTED/ERROR
     present implies not PROVED.
  H3 Parser fuzz: random bytes and mutated valid .ll files into probare-llvm;
     assert no panic and the result is a verdict or an explicit error.
  H4 Solver output fuzz: random and truncated solver stdout into the model/answer
     parser; assert Malformed (never Unsat/Sat) for anything not exactly the
     expected format.
  H5 Differential sweep: run T8b over a generated corpus of 1,000 random small
     C functions (generator: random expression trees of + - * / % << >> comparisons
     over i8/i16/i32 params, depth <= 4, fixed seed); DIFF count must be 0.
  H6 Kill-switch test: kill the z3 process mid-run (test-only hook) -> result ERROR
     or UNKNOWN, never PROVED.
  H7 Timeout test: query that cannot finish in the timeout -> UNKNOWN, never PROVED.
  Any failure: add a minimized regression test (canary or unit test) and fix
  the code; do not suppress.
FLOW: generate -> run -> property check -> failure -> minimize -> regression test
INVARIANTS: seeds and iteration counts are recorded in the report; reruns reproduce.
DONE WHEN: gates pass; H1-H7 pass; report lists iterations and seeds per target.
```

## TASK T15: One-command public repro

```
TASK T15: `probare repro` bundle for disclosed findings
CRATES: probare-cli, probare-replay, probare-report
GOAL: For a REFUTED_CONFIRMED finding, produce a self-contained folder a maintainer
      can run in one command.
LOGIC:
  `probare repro --finding <label> --out <DIR>` creates:
    <DIR>/README.md        (what the bug is, which UB kind, how to run; neutral tone)
    <DIR>/harness.c        (T9 harness, byte-identical to the one used)
    <DIR>/source.c         (the function source as given, unmodified, or a
                            pointer to the upstream file+commit if license
                            forbids copying; Gemini must ask the human)
    <DIR>/run.sh           (exact clang command with the sanitizer flags, then ./replay.bin)
    <DIR>/expected.txt     (expected sanitizer message, one line)
  run.sh exits 0 iff the sanitizer message in expected.txt appears.
  Refuses (ERROR) if the finding is not REFUTED_CONFIRMED natively.
FLOW: finding -> check Confirmed native -> write 5 files -> run run.sh itself to
      verify it reproduces -> only then report success
INVARIANTS: I1 repro folder content is deterministic. I2 the tool runs run.sh once
  before declaring success; failure -> ERROR.
TESTS REQUIRED: end-to-end on T5 fixture 2 and 4; run.sh reproduces on a clean temp dir.
OUT OF SCOPE: publishing, disclosure workflow (human task).
DONE WHEN: gates pass.
```

---

# PART D: HUMAN CHECKLIST (not for Gemini)

| When | Action |
|---|---|
| Before T1 | Confirm Part B decisions; confirm row 3 of T1 (replay-confirmed bug overrides solver disagreement) |
| After each task | Bring the report and diff to Claude for a soundness review before merging |
| After T5 | Hand-check all 10 spike verdicts against a C compiler yourself |
| After T8b | Read every DIFF the harness found; each one is a real semantics bug |
| After T9 | Reproduce each confirmed bug on a clean machine |
| Before any disclosure | Reproduce natively, check upstream license, find the maintainer's security contact, send privately first |
| Weekly | Re-run canaries, mutation harness, differential harness; update the claims ledger in the architecture doc |

Quarter mapping: T0, T0b, T1 (week 1); T2, T3 and the T5 spike (weeks 1-2); T4, T6 (week 3); T8 (week 4); T9 (week 5); T10, T11 (week 7); T12 (week 8, cuttable); T13 (week 9); T14 (week 11); T15 (week 10).
