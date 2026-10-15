0. Why this task exists

A false PROVED (call-argument capture, case 005) survived in a suite that "killed 32 mutants", because those 32 are mutated PROGRAMS, not defects injected into the verifier. A mutation gate must break the VERIFIER and check that the canary corpus notices.

1. Rules
Branch task/T3 off main after the T2/T2b merge.
Mutants must compile out of normal builds. No mutant code path may exist in a build without the mutation feature.
Never weaken or delete an existing test, canary or conformance case. New canaries go in a new range 201+; each gets program.prb, one-word expected, spec (0.1.3-draft), check, notes.md with a hand derivation. Write and commit them BEFORE running them (separate commit, message test(canary): ... (no tool run)).
A surviving mutant is fixed by adding a canary that kills it. It is never fixed by editing the mutant, and never by adding it to an exemption list without a human-reviewed justification (see 3.6).
If something in this spec contradicts the code, STOP and ask.
2. Mechanism
[ probare-vcgen feature "mutation" ]  (off by default; propagated up to probare-cli as feature "mutation")

  macro mutant!(ID, buggy_expr, correct_expr)
     feature off: expands to correct_expr only (no trace of ID, no env read)
     feature on : reads env PROBARE_MUTANT once (OnceLock);
                  if it equals ID's string -> buggy_expr else correct_expr

Rules for the mutation sites:

Each site is one expression or one condition. No site may change a function signature or the type of the surrounding code.
A registry pub const MUTANTS: &[MutantInfo] (feature on only) lists every ID with: id, description, file:line, expected-killer class (see 3.3).
A test (feature OFF, runs in normal cargo test) asserts cfg!(feature = "mutation") == false and that the normal canary suite is unaffected.
A test (feature ON) asserts every ID in the registry is referenced at exactly one mutant! site (grep-based or macro-collected), so nothing in the registry is dead.
3. The mutant catalogue (Tier 1 = implement now; Tier 2 = mutation debt; Tier 0 = broad sweep)

Principle: a mutant earns its place only if it models a distinct way the verifier could be wrong. More is not better by itself: every mutant costs run time and, if it is equivalent, human review. Tier 1 is implemented in this task. Tier 2 is a ledger of future obligations. Tier 0 is an automatic sweep that complements the hand-written list.

Find each site in the real code, list it with file:line in the report, and tell me if a class has no natural site.

ID	Class	Mutation
M01	call	sequential (non-simultaneous) substitution of callee formals in the PRECONDITION formula
M02	call	same, in the callee ENSURES assumption
M03	call	same, in the precondition SAFETY formula
M04	call	drop the call:pre obligation entirely
M05	call	wrap the goal in forall r_sym (reintroduce the 006 bug)
M06	call	reuse the same r_sym name for every call site
M07	call	drop the callee ensures assumption (hypothesis missing)
M08	assign	substitute the wrong variable in an assignment
M09	safety	drop safe(e) for division (div by zero / MIN / -1)
M10	safety	drop safe(e) for add/sub/mul overflow
M11	safety	array index bound < becomes <=
M12	safety	drop the array index lower-bound/upper-bound obligation entirely
M13	return	postcondition not substituted with result
M14	pre	requires omitted from the hypotheses
M15	pre	requires added to the GOAL instead of the hypotheses
M16	branch	if-condition inverted in the then-branch
M17	branch	else-branch obligation dropped
M18	loop	invariant initiation obligation omitted
M19	loop	invariant consecution obligation omitted
M20	loop	invariant not assumed at loop exit
M21	loop	decreases strictly-decreasing check omitted
M22	loop	decreases non-negative check omitted
M23	loop	modified-variable set M missing one variable (not havoc'd)
M24	encoding	signed comparison used for an unsigned operand
M25	encoding	VC not negated before emission (validity vs satisfiability)
M26	short-circuit	a && b guard dropped for the right-hand side safety
M27	cast	cast truncation safety omitted
M28	shift	shift-amount range obligation omitted
Tier 1b: additional mutants with sites in today's code (implement now where a site exists)
ID	Class	Mutation
M29	call	callee precondition assumed (pushed into hypotheses) instead of proved (goal)
M30	call	safety obligations of the call ARGUMENTS dropped
M31	call	result symbol created with the wrong bit width / sort
M32	call	old(p) in the callee ensures not substituted by the argument term
M33	call	callee ensures assumption added to only the first continuation check, not all
M34	assign	safe(e) of the right-hand side dropped for an assignment
M35	array	safety (index) obligation dropped for an array STORE (reads still checked)
M36	array	store index and value swapped in the array store term
M37	array	let mut a = b shares the array instead of copying (aliasing)
M38	branch	safe(c) of the if-condition dropped
M39	branch	then-branch path condition not conjoined into the branch hypotheses
M40	loop	invariant not assumed at the start of the consecution check
M41	loop	loop condition not assumed in the consecution check
M42	loop	negated loop condition not assumed at the exit check
M43	loop	nested loop: inner-loop modified variable missing from the outer havoc set
M44	loop	measure comparison reversed (new < old becomes old < new)
M45	spec	old(x) evaluated in the final state
M46	spec	implication ==> encoded as conjunction
M47	spec	implication encoded with antecedent and consequent swapped
M48	spec	forall k in lo..hi upper bound inclusive instead of exclusive
M49	encoding	overflow check widening off by one bit (w+1 becomes w)
M50	encoding	signed division uses unsigned division (or srem uses urem)
M51	encoding	arithmetic shift right and logical shift right swapped
M52	encoding	negation overflow check uses the wrong MIN constant
M53	encoding	zero-extend and sign-extend swapped in a cast
M54	vcgen	the last obligation of a function dropped from the list
M55	vcgen	obligation labels/ids swapped between two obligations

Mutants outside vcgen (same mechanism, same rules):

Add the mutation feature to probare-verdict, probare-driver, probare-interp, probare-smt, probare-ir.
Registry gets a field killer = canary | tests:<crate>. The harness runs the right suite: canary for vcgen/smt/ir/interp mutants, the crate's own test binary for verdict and driver mutants.
ID	Crate	Mutation	killer
M56	verdict	combine_dual_solver row 2 accepts ONE Unsat plus a non-Sat answer	tests:verdict
M57	verdict	Missing/UnapprovedVersion check moved after the Unsat/Unsat row	tests:verdict
M58	verdict	aggregate treats UNKNOWN as higher precedence than POSSIBLE_VIOLATION	tests:verdict
M59	verdict	empty obligation list returns PROVED	tests:verdict
M60	driver	solver output parsing accepts a line containing unsat anywhere, not exactly unsat	tests:driver
M61	driver	timeout mapped to Unsat	tests:driver
M62	driver	version check uses an empty substring (approves anything)	tests:driver
M63	driver	model parsing reads a signed value as unsigned (or the reverse)	tests:driver
M64	interp	arithmetic overflow not trapped (replay can then wrongly NotConfirm: incompleteness)	canary
M65	interp	postcondition checked before the body finishes / never checked (replay wrongly confirms or never confirms)	canary
M66	interp	loop invariant not checked each iteration	canary
M67	interp	array bounds check off by one	canary
M68	smt	bvslt emitted for bvult on unsigned types	canary
M69	smt	literal emitted with the wrong width	canary
M70	ir	concrete evaluator and safety predicate disagree for one operator (edit one side)	tests:ir
Tier 2: mutation debt ledger (do NOT implement now; create docs/mutation_debt.md)

Create the file with the table below. Each row is a PENDING obligation: when the named feature lands, its task is not DONE until the mutants for it exist, are registered, and are all killed (or reviewed as equivalent). A feature PR without its mutants is rejected.

Future feature	Mutant classes that must exist when it lands
LLVM / C frontend	phi incoming values swapped; path condition dropped; nsw/nuw flag ignored; slt/ult swapped; sext/zext swapped; br true/false targets swapped; unreachable obligation dropped; inlined call parameter mapping wrong; unwinding assertion omitted; unwind bound off by one; nested-loop copy count wrong
Memory model	bounds check off by one; two objects share an id (alias); byte order swapped; uninitialized-read flag ignored; GEP stride wrong; struct padding/alignment wrong; store of multi-byte value in wrong byte order
Floating point	rounding mode wrong; NaN comparison semantics wrong; float-to-int range edge off by one; sign of zero lost; single/double width confused; fast-math flags ignored instead of UNSUPPORTED
Native replay	classification row dropped; sanitizer kind mapping wrong; INT_MIN / u64 literal formatting wrong; sanitizer flag omitted from the compile command; harness calls the wrong function
Assumptions file	min/max inclusive vs exclusive swapped; assumption applied to the wrong function; vacuity check omitted; conditional flag not set on PROVED
Evidence / audit pack	hash input order unstable; a file missing from the manifest; --check-evidence ignores one file; solver binary hash omitted
Invariant / contract inference	inferred invariant is not checked for inductiveness; widening drops a constraint; inferred contract used without a proof obligation
Modular summaries	summary used without proving the callee contract; frame condition (modifies) ignored; recursion treated as terminating
Incremental verification / caching	cache key omits solver version or options; stale result reused after source change; cache returns a verdict for a different obligation
Parallel solving	results attached to the wrong obligation; race loses a Sat answer
Lean / proof-certificate bridge	negation dropped in the VC-to-Lean translation; bit-width mismatch; unproved goal counted as proved
Concurrency / interrupts	interrupt masking ignored; atomic ordering weakened
Solver layer additions	new solver added without joining the consensus rule
Determinism	output ordering depends on hash-map iteration; timestamps leak into reports
Tier 0: broad automatic sweep (separate part of this task; informational, then ratcheted)
Install cargo-mutants as a DEV tool only (name, version and license must be listed in the report; it is not part of the product or its trusted base).
Run it on probare-vcgen, probare-ir, probare-smt, probare-verdict, probare-driver, probare-interp with the crate's own tests (and the canary suite for vcgen/ir/smt) as the oracle.
Output: a table per crate of mutants generated, caught, missed, timed out. Save the list of MISSED mutants in docs/mutation_sweep_<date>.md with file:line.
Triage: for each missed mutant in vcgen/ir/smt/verdict/driver, classify as (a) dead or untested code, (b) equivalent, (c) missing test. Class (c) gets a test or canary in this task if it is in vcgen or verdict, otherwise a ledger entry.
Do not gate on the sweep score in this task. Record it as the baseline.
Ratchet
tests/mutation/killed_baseline.toml lists every mutant ID killed so far. The harness fails if a previously killed ID is no longer killed or disappears from the registry (renames need a human-approved mapping).
The sweep baseline gets the same treatment: the count of missed mutants per crate may not increase.

3.1 If a class has no natural site in the current code, say so in the report. Do not invent code to host it.

3.2 Every mutant must be reachable by at least one program in the corpus. If a site is never executed by any canary, that is itself a finding: report it and add a canary that executes it.

3.3 Expected killer class, recorded in the registry:

FALSE_PROVED: the mutant turns a refuted case into proved. This is the dangerous class; the harness must report it separately and loudly.
MISMATCH: any other verdict difference against expected/check.

3.4 Mutants that are semantically EQUIVALENT (the mutation cannot change any verdict) must be proven equivalent in writing: one paragraph in docs/mutation_equivalents.md per mutant, reviewed by the human. They are then listed in tests/mutation/equivalents.toml with id and justification. The harness fails if an id appears there without a matching paragraph.

3.5 Survivors: the harness prints each surviving mutant and fails. The remedy is a new hand-derived canary.

3.6 The equivalents list starts empty. Any addition needs the human's approval in the report.

4. Harness logic
flowchart TD
  S[build once with feature mutation] --> B[locate canary test binary]
  B --> V{baseline run, PROBARE_MUTANT unset: all canaries pass?}
  V -- no --> F0[FAIL: baseline broken, no mutant results]
  V -- yes --> N[next mutant ID]
  N --> R[run canary binary with PROBARE_MUTANT=ID, real solvers]
  R --> C{any case differs from expected/check?}
  C -- yes --> K{any refuted-expected case became proved?}
  K -- yes --> KF[KILLED: FALSE_PROVED]
  K -- no --> KM[KILLED: MISMATCH]
  C -- no --> E{ID in equivalents.toml with justification?}
  E -- yes --> EQ[EXEMPT]
  E -- no --> SV[SURVIVED -> fail]
  KF --> M{more?}
  KM --> M
  EQ --> M
  SV --> M
  M -- yes --> N
  M -- no --> T[print table: id | class | result | killing case(s)]

Implementation notes:

Build ONCE: cargo test -p probare-cli --features mutation --test canary_suite --no-run --message-format=json, parse the executable path, then spawn that binary once per mutant with PROBARE_MUTANT=<id>. Do not rebuild per mutant.
The canary suite gets a machine-readable mode (env PROBARE_CANARY_JSON=<path>) that writes per-case results (case, expected, actual, status). The harness reads that file, not stdout text.
A mutant that makes the canary binary crash or time out counts as KILLED(MISMATCH) with reason crash/timeout, but is flagged "crash" in the table so I can review it (a crash is a weaker kill).
Timeout per mutant run: 120 s (configurable). Total expected: minutes, not hours; report the measured time.
Put the harness in crates/probare-cli/tests/mutation_gate.rs. If total time makes cargo test --workspace impractical (> 10 min), instead provide scripts/mutation_gate.sh and wire it as the documented gate, and say so in the report.
The harness must FAIL, not skip, if the feature build fails, if a registry ID is missing from the report, or if a solver is missing.
Killer suites, extended: for every mutant of class call (M01-M07, M29-M33) the harness ALSO runs the call_substitution_tests binary (the generated caller/callee families against brute-force ground truth) with the mutant active. The mutant counts as killed if the canary suite OR that binary fails. Record which one killed it.
Sensitivity requirement for the call families: with ONLY the sequential-substitution mutants (M01+M02+M03 enabled together, nothing else) the colliding-name family (caller params named a,b; 90 programs) must flip at least these programs from refuted to FALSE PROVED: PROG 18, 21, 24, 30 (args (b,a), ensures result == 0) and PROG 63, 66, 69, 72, 75 (args (b,a+1), ensures result == 0). Reason: sequential substitution makes the precondition a tautology and the assumed result 0. If any of those do not flip, the family cannot see the original bug; report it and strengthen the family. Print the full list of programs that flip.
Evidence rule for the site audit: for every mutant, paste the output of grep -n and a 5-line snippet (sed -n 'N-2,N+2p') of the actual code at the cited file:line. Do not cite a site from memory. A mutant whose cited name or line does not exist is rejected.
5. Invariants
I1: default build (cargo build, cargo test --workspace) contains no mutant code; cfg!(feature="mutation") is false.
I2: with PROBARE_MUTANT unset, a mutation-feature build behaves identically to a normal build (baseline run is green).
I3: every registered mutant is killed or has a reviewed equivalence entry.
I4: the harness is deterministic (two runs give identical tables except timing).
I5: M01-M07 and M29-M33 (call class) are all killed. If any survives, add canaries from the families in section 6.
I6: every Tier 1 and Tier 1b mutant with a site in the code is killed or has a reviewed equivalence entry; classes with no site are listed in the report.
I7: docs/mutation_debt.md exists and lists every Tier 2 row as PENDING; the killed-set ratchet file exists and the harness enforces it.
I8: the broad sweep baseline is recorded; no gating on it in this task.
6. New canaries to write FIRST (201+), hand-derived

Write expected/check/notes.md for each BEFORE running; show derivations. Suggested set (adapt syntax to the real grammar; semantics fixed):

201_call_arg_expression_capture: callee g(a,b) requires a >= b; caller f(a,b) passes (b+1, a); caller requires a == 5 && b == 2; precondition becomes b+1 >= a: 3 >= 5 false -> refuted (call:pre).
202_call_same_name_both: callee h(a) ensures result == a + 1; caller k(a) requires a < 100, calls h(a+1), ensures result == a + 2 -> proved. A second variant 203 ensures result == a + 1 -> refuted (a = 0: result 2 != 1).
204_two_calls_chain: inc(inc(a)) ensures result == a + 2, requires a < 100 -> proved. 205: same with a + 1 -> refuted.
206_call_in_branch: call to inc in the then-branch only, else-branch returns constant; postcondition correct on both -> proved. 207: postcondition wrong only on the then-branch -> refuted.
208_call_in_loop_body: loop calls inc(i) each iteration with invariant i <= n, requires n < 100; derive carefully and state expected (proved or refuted) with justification; if you cannot derive it with certainty, say so and ask.
209_call_result_unused_pre_violation: caller ignores the call result but violates the callee precondition -> refuted (checks M04).
210_requires_in_hypothesis: function whose safety depends on its own requires (index guard in requires) -> proved; a variant 211 without the requires -> refuted (checks M14, M15).
212-215 loop obligations: one canary per loop mutant class (M18-M23): initiation false (refuted), consecution false (refuted), exit needs the invariant (proved only with it), measure not decreasing (refuted), measure can go negative (refuted), loop modifies two variables and the postcondition depends on the second (checks M23).
216_unsigned_compare: u8 comparison where signed interpretation would flip the result (e.g. a > b with a = 200, b = 100) used in a guard that protects a subtraction -> proved only with the unsigned encoding (checks M24).
217_short_circuit_rhs_safety: a != 0 && 100 / a > 1 proved; 218: 100 / a > 1 && a != 0 refuted (checks M26).
219-221 casts and shifts: u8 as u16 widening proved; u16 as u8 with value >= 256 used where the narrower value is assumed unchanged -> refuted; shift by a parameter without a guard -> refuted; guarded -> proved (checks M27, M28).
222_array_copy_semantics (value semantics, stands in for M37): fn copy_sem(buf: [u32; 4]) -> u32 ensures result == buf[0]; { let mut arr = buf; arr[0] = 7; return buf[0]; } -> proved. Derivation: arrays are values; writing the copy leaves buf unchanged, so buf[0] is still the original.
223_invariant_initiation_false_no_iterations: fn init_bad(n: u8) -> u8 requires n == 0; { let mut i: u8 = 0; while i < n invariant i == 1; decreases n - i; { i = i + 1; } return i; } -> refuted. Derivation: at loop entry i = 0, so the invariant i == 1 is false for every input allowed by requires (initiation fails); the body never runs (n == 0). The audit of exec.rs shows the interpreter checks invariants only AFTER each iteration. If the tool answers possible_violation, the interpreter does not check invariants at loop entry: that is a replay gap. Do not edit expected; fix the interpreter to also check invariants once at loop entry, with this canary as the regression test.
Syntax pin (a test, not a canary): test_mut_parameter_is_rejected: fn f(mut x: u8) -> u8 { ... } must be a syntax error. This pins the rule that makes M32 and M45 equivalent mutants; the test message must point to docs/mutation_equivalents.md.

If a mutant is not killed by any of these, add more canaries until it is, or report why it seems equivalent.

7. Part B (smaller, same task): kind-matched interpreter confirmation

Today any interpreter trap on the replayed model confirms the obligation, even a different kind of error from the one the solver found. Required behaviour:

Obligation kind	Interpreter outcome that confirms
arithmetic safety (add/sub/mul/neg/div/rem/shift/cast)	the matching RuntimeError kind
index bounds	out-of-bounds error
call:pre	precondition failure in the callee
ensures	PostconditionViolated
invariant (initiation/consecution)	invariant failure
decreases	decreases violation
assert	assertion failure
Any other trap: replay result NotConfirmed(other_trap <kind>), recorded in the report as unrelated_trap so it is not lost. The verdict for that obligation then follows T1 (no confirmation -> POSSIBLE_VIOLATION).
Tests: one confirming and one non-confirming trap per row above (the non-confirming case uses a program whose only runtime failure is a different kind).
DECISION (from the code audit; do not stop and ask): RuntimeError today has only Overflow, DivZero, ShiftRange, OutOfBounds and AssertFail, and AssertFail is overloaded. It is used for user assert failures, callee precondition failures, loop invariant failures, AND interpreter-internal impossible states (.ok_or(RuntimeError::AssertFail) on a missing variable, a missing result, a missing old environment). Because replay treats an AssertFail as a confirmed violation, an internal lookup failure can currently produce a false REFUTED_CONFIRMED.
Required change in probare-interp: split it into AssertFail (user assert only), PreconditionFailed, InvariantFailed, and Internal(&'static str) for every interpreter-internal impossible state. Every .ok_or(RuntimeError::AssertFail) that guards an internal lookup becomes Internal. Internal must NEVER confirm: its replay result is NotConfirmed(internal_error) and the report flags it.
Extra tests for this split: (1) a user assert failure confirms an assert obligation only; (2) a callee precondition failure confirms only call:pre; (3) an invariant failure confirms only invariant obligations; (4) a replay that hits an internal lookup failure (construct it with a mock model that bypasses the free-variable check) yields NotConfirmed, never Confirmed. Add mutant M71: an Internal error mapped to a confirming outcome (killer: tests:interp or canary).
8. Done when
Commit order: canaries (no tool run) -> mutation framework -> mutants -> harness -> Part B.
All new canaries pass or the mismatch is reported with cause (tool bug vs wrong expectation), never edited.
Harness table printed: id | class | result | killing case(s) | time. No SURVIVED rows. FALSE_PROVED kills are listed first.
All gates pass: fmt, clippy -D warnings, cargo test --workspace (state the new count), the existing mutation suite, canary suite, determinism.
Report uses RAW cargo output (Running|test result) and the unedited harness table. No reformatting.