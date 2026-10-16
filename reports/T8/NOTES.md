# T8 — Memory model v1 (byte-addressed QF_ABV)

## Design
- Objects: each `alloca` is a fresh byte array (`mem`: BV64 -> BV8) plus a
  parallel `written`-flag array (BV64 -> BV1), both fresh uninterpreted
  arrays. A pointer is `(object id, offset BV64)`; the object id is a
  compile-time constant (alloca pre-scanned), only the offset is symbolic.
- Obligations: load/store emit `Oob` (`off <= size - bytes`, unsigned, no
  overflow); load emits `Uninit` (every byte's written flag == 1); inbounds
  `gep` on an array emits `OobGep` (`0 <= idx < N`, signed via safe_index).
- Little-endian multi-byte load/store (byte 0 = LSB), verified by evaluator
  round-trip unit tests.
- GEP offset walks the type: first index advances `sizeof(ty)`, later indices
  advance element size / struct field offset. Struct layout from
  `%name = type { ... }` with natural alignment (padding preserved).
- Memory is SSA-merged across CFG joins via `ite` over edge conditions.

## Soundness risks / limitations
- Pointer params and calls to memory-touching functions are UNSUPPORTED
  (ptr_param_unsized / call-to-memory-touching-function) — no false PROVED.
- Non-inbounds gep emits no OobGep; the later load/store Oob still bounds the
  access (defense in depth). A non-inbounds gep alone is unconstrained.
- Memory arrays are only replayed when the solver returns a `MapArray` model;
  other array forms fall back to `possible_violation` (conservative).
- `operand_to_term` does not enforce the requested width: a malformed `.ll`
  with a mismatched gep index type can produce a width-inconsistent query that
  the solvers reject (crash -> Error, never PROVED). Real clang output is
  always type-correct (explicit sext to i64).

## Deviations
- Nested struct fields / multi-dimensional arrays are parsed but a struct field
  of struct/array type or a non-constant struct index is UNSUPPORTED (v1).
- Aliasing across objects is impossible by construction; cross-object pointer
  comparison is not modeled (pointers never flow through phi/icmp).

## Open questions
- Should `operand_to_term` assert width equality to reject malformed IR earlier
  (Unsupported instead of solver crash)?
