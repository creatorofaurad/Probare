# Conformance suite

Language-independent test cases for Probare-core. Each case is a directory:

```
cases/<id>_<name>/
  program.prb   the source program
  expected      one word: proved | refuted | unknown
  spec          the spec version the case belongs to (e.g. 0.1.0-draft)
  notes.md      optional: why this is the expected result
```

Rules:
- `expected` is the result for the **whole file** (every function must reach it
  for `proved`; at least one function reaches it for `refuted`).
- A case may expect `unknown` only when the spec says the result must be
  `unknown` (for example a model that does not replay). Otherwise `unknown` is
  never an acceptable answer to a `proved` or `refuted` case.
- Any implementation, in any language, is conformant to a spec version when it
  agrees with every case of that version. "Never `proved` when `refuted` is
  expected" is the soundness requirement and is checked first.
- Cases are append-only. Never edit an old case to make an implementation pass.
