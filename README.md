# Firmament

**A compiler that turns software specifications into machine-checkable correctness guarantees.**

---

## The Invariant

* **Target:** Bare-metal formal verification and synthesis engine.
* **Architecture:** Zero-heap execution (`malloc = 0`), bit-vector SMT constraint solving, inductive invariant generation.
* **Output:** Machine-checkable Proof-Carrying certificates alongside compiled binaries.

---

```
Specification (Formal Logic) ───► [Firmament Compiler] ───► Provably Correct Binary + Proof Certificate
```
