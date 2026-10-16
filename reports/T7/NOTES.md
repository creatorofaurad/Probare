# T7 — Loops via bounded unwinding (probare-llvm)

## Design
- Natural loops detected by back-edge to a dominating header; unrolled
  innermost-first, K copies with fresh SSA names, phi re-wiring (entry vs
  back-edge incoming), merge phis at loop exits, `Unwind` terminator on the
  K-th back-edge. Lowers to `PC => false` (kind `Unwind`), matching the
  playbook formulation.
- Verdict: refuted-inside-bound > Unwind-not-proved (Unknown BoundInsufficient)
  > normal aggregate. PROVED only if every obligation incl. Unwind is PROVED.
- `--unwind-bound` CLI flag (1..=64, default 8); report field `unwind_bound`.
- New `UnknownReason::BoundInsufficient`; `Inst::Unwind` (terminator, no result).

## Soundness risks / limitations
- Nested loops with a loop-carried accumulator (e.g. `s += j` across both
  levels) at K=8 produce 64 copies; the SMT path conditions grow fast and the
  5s solver timeout is hit intermittently, so results can flip between
  `proved` and `unknown` across runs. PROVED still requires both solvers UNSAT,
  so no false PROVED; the non-determinism is conservative. Nested canaries
  were therefore dropped from conformance-c (covered by unit tests at K=3 and
  the accumulator-free NESTED2 property at K=8).
- The playbook's `PC => false` is conservative: a loop whose trip count
  exactly equals K is reported `unknown` (back-edge of copy K-1 reachable),
  not `proved`; spec test 1 therefore uses K>=5 for a trip-count-4 loop.

## Deviations
- No clang-generated nested-loop canary (performance); nested coverage lives in
  `crates/probare-llvm/tests/unroll_tests.rs`.
- `parser.rs` entry-block numbering changed to `params.len()` so clang's
  numeric phi incoming labels resolve (previously unnamed entry misnumbered).

## Open questions
- Should the Unwind goal be `!guard_K` (CBMC-style, proves K==trip-count) rather
  than the playbook's literal `PC => false`? Left as-is per spec authority.
