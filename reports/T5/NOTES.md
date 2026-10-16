# T5 — LLVM IR frontend (probare-llvm)

## Design decisions
- D1/D2 as specified: clang 22.1.8 `-O0 -g -Xclang -disable-O0-optnone` then
  `opt -passes=mem2reg`, textual .ll -> hand-rolled subset parser -> Logic IR.
- New crate `probare-llvm`; subcommand `probare verify-ll <file.ll>`
  (`--format text|json`). JSON carries `replay_engine: "concrete_ir_eval"`.
- Lowering: PC(block) = disjunction of incoming edge conditions; edge condition
  = predecessor PC AND branch condition (fixed a soundness bug where the
  predecessor PC was dropped, which made guarded functions report refuted).
- phi -> nested ite over incoming-edge conditions. Calls inlined by substitution
  with parameter names qualified as `<fn>.<param>` to avoid capture.
- Replay: concrete IR evaluator (probare-ir `eval_formula`) evaluates
  `PC AND NOT Def` at the solver's model; confirms the violation independently.

## Soundness risks (all addressed)
- Silently dropping a definedness obligation would yield a false PROVED: mutants
  M110-M114 cover AddNsw/DivZero/ShiftRange/NegMin/path-condition drops; all
  killed by the spike canaries (34x).
- Parser never panics: seeded fuzz over random bytes and truncations (R018).
- Anything outside the subset is Unsupported, never ignored (R002).

## Deviations
- Spike 1 uses `unsigned int` (not `u8`): C integer promotion makes a literal
  `u8 + u8` an `add nsw i32`; `unsigned int` is the no-flags form the playbook
  means (no nsw/nuw). Verdict is the intended `unknown` (no obligations).

## Open questions
- None.
