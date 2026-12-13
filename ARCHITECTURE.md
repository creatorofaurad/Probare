# Probare v1 Architecture

Probare v1 combines **dual-solver bounded formal verification** (`Z3` + `cvc5`), **live ASan/UBSan C reproducer synthesis**, and **256-byte Ed25519 Proof-Carrying Hardware (`.pch` v2) certificates** inside a strict Trusted Computing Base (TCB) boundary with workspace-wide `#![forbid(unsafe_code)]`.

---

## 1. End-to-End Verification Pipeline

```text
                       ┌────────────────────────────┐
                       │  C Source (.c) / LLVM (.ll)│
                       └─────────────┬──────────────┘
                                     │ probare-c-frontend / clang -O0 -g -S -emit-llvm
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-llvm (SSA Parser, Unroller,  │
                  │ & Safety Obligation VC Lowering)     │
                  └──────────────────┬───────────────────┘
                                     │
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-smt (Canonical QF_ABV        │
                  │ SMT-LIB2 + DAG let-compression)      │
                  └──────────────────┬───────────────────┘
                                     │
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-driver (Z3 + cvc5 subprocess │
                  │ execution + manifest enforcement)    │
                  └──────────────────┬───────────────────┘
                                     │
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-verdict (TCB: unforgeable    │
                  │ ProvedToken + consensus lattice)     │
                  └───────┬──────────┬──────────┬────────┘
                          │          │          │
                   Both UNSAT     SAT Model   Timeout / Unwind /
                          │          │        Disagreement
                          ▼          ▼          ▼
                     ┌────────┐  ┌─────────────────────┐  ┌─────────┐
                     │ PROVED │  │ probare-repro       │  │ UNKNOWN │
                     └───┬────┘  │ (C harness + live   │  └────┬────┘
                         │       │  Clang ASan/UBSan)  │       │
                         │       └──────────┬──────────┘       │
                         │                  ▼                  │
                         │             ┌─────────┐             │
                         │             │ REFUTED │             │
                         │             └────┬────┘             │
                         └──────────────────┼──────────────────┘
                                            ▼
                  ┌──────────────────────────────────────┐
                  │ probare-evidence (.pch v2 256B LPCH  │
                  │ Header + Ed25519 + tar.gz bundle)    │
                  └──────────────────┬───────────────────┘
                                     │
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-verify (TCB: air-gapped,     │
                  │ < 2 MB, solver-free offline verifier)│
                  └──────────────────────────────────────┘
```

---

## 2. Workspace Crates & Trust Boundary

Workspace-wide `#![forbid(unsafe_code)]` is enforced across all 12 crates. A **Trusted Core (TCB)** crate never depends on an untrusted pipeline crate. Bugs in untrusted crates may degrade completeness (`UNKNOWN` / `ERROR`) or be caught by concrete replay, but **cannot** forge `ProvedToken`.

| Crate | Tier | Responsibility |
| :--- | :--- | :--- |
| `probare-core` | **Trusted Core (TCB)** | Spans, fixed-width helpers, canonical SHA-256 (`probare_core::sha256`), and canonical 256-byte `PchHeaderV2` binary codec. Zero workspace dependencies. |
| `probare-verdict` | **Trusted Core (TCB)** | Sole owner of private `ProvedToken(())`; implements `combine_dual_solver` and `aggregate`. |
| `probare-verify` | **Trusted Core (TCB)** | Standalone `< 2 MB`, `< 10 ms` air-gapped offline `.pch` v2 cryptographic verifier (`probare-core` + Ed25519 + SHA-256 + `tar.gz`). Zero solver dependencies. |
| `probare-ir` | Untrusted | Typed sorts, arbitrary-width bit-vector (`BigBv`) & array (`QF_ABV`) Logic IR, safety predicates, memory/allocator models, and concrete evaluator (`eval`). |
| `probare-smt` | Untrusted | Canonical SMT-LIB2 (`QF_ABV`) emitter with two-pass DAG `let`-compression and model query builder. |
| `probare-driver` | Untrusted | Solver subprocess runner with hard timeouts, SMT model parser, and `APPROVED_SOLVER_VERSIONS` / `PROBARE_SOLVER_MANIFEST` enforcement. |
| `probare-c-frontend` | Untrusted | Native C11/C17 lexer, preprocessor, parser, and LLVM IR lowerer. |
| `probare-llvm` | Untrusted | Textual LLVM SSA parser, `!dbg` source-line table, natural-loop unroller, VC lowering (`lower` / `block_lower`), concrete replay, and dual-solver orchestration. |
| `probare-repro` | Untrusted | Counterexample model extraction, standalone C reproducer synthesis, minimization, and live Clang ASan/UBSan empirical validation oracle. |
| `probare-evidence` | Untrusted | Content-addressed evidence bundles, reproducer manifests, Ed25519 signing, and `.pch` v2 bundle writer/verifier. |
| `probare-report` | Untrusted | Canonical JSON and SARIF 2.1.0 report emitters. |
| `probare-cli` | Untrusted | `probare` CLI (`audit`, `verify-ll`, `--help`, `--version`). |

---

## 3. Canonical `.pch` v2 256-Byte Header Layout

Shared identically across `probare-core`, `probare-evidence`, `probare-cli`, and `probare-verify`:

| Byte Range | Size | Field | Description |
| :--- | ---: | :--- | :--- |
| `0..4` | 4 B | `magic` | `"LPCH"` |
| `4..5` | 1 B | `version` | `2` |
| `5..6` | 1 B | `verdict` | `0 = PROVED`, `1 = REFUTED`, `2 = UNKNOWN` |
| `6..14` | 8 B | `bug_type` | Canonical `PchBugType` discriminant + ASCII tag |
| `14..18` | 4 B | `line` | `u32` LE (`0` if unknown) |
| `18..22` | 4 B | `k_bound` | `u32` LE loop unrolling bound `K` |
| `22..38` | 16 B | `solver1` | Null-padded ASCII (e.g. `"z3-4.13.4"` / `"z3-5.1.0"`) |
| `38..54` | 16 B | `solver2` | Null-padded ASCII (e.g. `"cvc5-1.4.2"`) |
| `54..86` | 32 B | `ll_sha256` | SHA-256 of `target.ll` |
| `86..118` | 32 B | `smt_sha256` | SHA-256 of `smt_trace.smt2` |
| `118..150` | 32 B | `results_sha256` | SHA-256 of `results.json` |
| `150..182` | 32 B | `exploit_sha256` | SHA-256 of `exploit.c` (`[0; 32]` when `PROVED`) |
| `182..190` | 8 B | `timestamp` | `u64` LE Unix timestamp (seconds) |
| `190..192` | 2 B | `reserved` | `[0; 2]` alignment padding |
| `192..256` | 64 B | `signature` | Ed25519 signature over `bytes[0..192]` |

Trailing bytes `256..EOF` carry a deterministic `tar.gz` archive containing `target.ll`, `smt_trace.smt2`, `results.json`, and (when `REFUTED`) `exploit.c`. `probare-verify` validates both the Ed25519 signature and every attached SHA-256 digest offline.
