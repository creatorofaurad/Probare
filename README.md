# Probare

**A compiler that turns software specifications into machine-checkable correctness guarantees.**

---

## The Lazy Engineer's Architectural Stack

```
Specification Source (Syntax)
       │
       ▼ [1. Rust + chumsky] ── Parser Combinator AST
       │
       ▼ [3. Why3 Intermediate Framework] ── Proof Obligation Dispatch
       │
   ┌───┴───────────────────────────────┐
   ▼                                   ▼
[2. Z3 SMT Solver]             [4. Lean 4 Kernel]
(Automated Constraint Prover)   (Machine-Checked Proof Certificates)
   │                                   │
   └───┬───────────────────────────────┘
       ▼
[5. LLVM Backend] ── Verified, Provably Correct Machine Code Emission
       │
       ▼
[6. Cargo Pipeline] ── Deterministic Workspace & Dependency Integrity
```

---

### Core Pipeline Layers

1. **Rust + chumsky:** Clean, expressive parser combinator grammar without hand-rolled lexer bloat.
2. **Z3:** Automated SMT constraint solving for arithmetic, bit-vectors, and array bounds.
3. **Why3:** Verification plumbing and task orchestration.
4. **Lean 4:** Interactive machine-checked proof certificates for inductive invariants.
5. **LLVM:** Industrial instruction selection, optimization passes, and native machine-code emission.
6. **Cargo:** Mature dependency and workspace orchestration.
