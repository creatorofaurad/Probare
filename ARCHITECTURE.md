# Probare Architecture

Probare combines **dual-solver bounded/inductive formal verification**, **SMT-directed hybrid fuzzing**, **automated C crash-reproducer synthesis**, and **256-byte Ed25519 Proof-Carrying Hardware (`.pch` v2) certificates** inside a strict Trusted Computing Base (TCB) boundary.

---

## 1. End-to-End System Pipeline

```text
                       ┌────────────────────────────┐
                       │  C Source (.c) / LLVM (.ll)│
                       │  or Probare Spec (.prb)    │
                       └─────────────┬──────────────┘
                                     │ clang -O1 -g -S -emit-llvm
                                     ▼
                  ┌──────────────────────────────────────┐
                  │ probare-llvm (Parser + Loop Unroller)│
                  │ + Tseitin O(|V|+|E|) Block Lowering  │
                  └────────┬────────────────────┬────────┘
                           │                    │
          Formal Audit     │                    │  probare-fuzz map
                           ▼                    ▼
             ┌───────────────────┐    ┌──────────────────────────┐
             │   probare-smt     │    │ Per-Block Path Condition │
             │ QF_ABV / QF_UFFPBV│    │ + Safety Obligations     │
             └─────────┬─────────┘    └────────────┬─────────────┘
                       │                           │
                       └─────────────┬─────────────┘
                                     ▼
                 ┌────────────────────────────────────────┐
                 │  Dual-Solver Consensus (Z3 + cvc5)     │
                 │  + Concrete Replay (probare-ir::eval)  │
                 └─────┬──────────────┬─────────────┬─────┘
                       │              │             │
              Both UNSAT          Confirmed     Timeout / Unwind /
                       │             SAT         External Call
                       ▼              ▼             ▼
                  ┌────────┐     ┌─────────┐   ┌─────────┐
                  │ PROVED │     │ REFUTED │   │ UNKNOWN │
                  └───┬────┘     └────┬────┘   └────┬────┘
                      │               │             │ probare-fuzz seeds (Z3)
                      │               │             ▼
                      │               │    ┌─────────────────────────┐
                      │               │    │ AFL++ + libprobare_     │
                      │               │    │ mutator.so ◄─► daemon   │
                      │               │    └────────────┬────────────┘
                      │               │                 │ crashes/
                      │               │                 ▼
                      │               │    ┌─────────────────────────┐
                      │               └───►│ probare-fuzz triage     │
                      │                    │ Confirm + Minimize +    │
                      │                    │ Synthesize exploit.c    │
                      │                    └────────────┬────────────┘
                      └───────────────┬─────────────────┘
                                      ▼
                   ┌──────────────────────────────────────┐
                   │ .pch v2 (256B LPCH Header + Ed25519) │
                   │ Verified offline by probare-verify   │
                   └──────────────────────────────────────┘
```

---

## 2. Workspace Crates & Trust Boundary

A `trusted` crate never depends on an `untrusted` crate. Bugs in `untrusted` crates can degrade completeness (`UNKNOWN` / `ERROR`) or get caught by concrete replay, **never** forge `ProvedToken`.

| Crate | Tier | Responsibility |
|---|---|---|
| `probare-core` | **Trusted** | Spans, fixed-width integers, mutation registry, canonical 256-byte `PchHeaderV2` binary codec (`#forbid`/`deny(unsafe_code)`). |
| `probare-syntax` | **Trusted** | `.prb` lexer, recursive-descent parser, untyped AST. |
| `probare-sema` | **Trusted** | Type checker, parameter immutability enforcement, typed IR. |
| `probare-interp` | **Trusted** | Executable reference semantics & concrete counterexample replay oracle. |
| `probare-vcgen` | **Trusted** | Weakest-precondition verification condition generator. |
| `probare-verdict` | **Trusted** | `#![forbid(unsafe_code)]`; sole owner of private `ProvedToken`; implements `combine_dual_solver` and `aggregate`. |
| `probare-ir` | Untrusted | Arbitrary-width bit-vector (`BigBv`) & array (`QF_ABV`) Logic IR, safety predicates, concrete evaluator. |
| `probare-smt` | Untrusted | Standard SMT-LIB 2 (`QF_ABV` / `QF_UFFPBV`) emitter and model query builder. |
| `probare-driver` | Untrusted | Subprocess execution with hard timeouts and `APPROVED_SOLVER_VERSIONS` manifest enforcement. |
| `probare-solver` | Untrusted | DAG-compressing SMT emitter, async solver runner, DRAT/LRAT proof checker bridge, optional Pantheon consensus. |
| `probare-llvm` | Untrusted | Textual LLVM SSA parser, `!dbg` source-line table, natural-loop unroller, `lower.rs` & linear-space `block_lower.rs`. |
| `probare-evex` | Untrusted | AVX-512 EVEX K-mask lowering and SMT translation validation (`QF_UFFPBV`). |
| `probare-assume` | Untrusted | `probare.assume.toml` parser, range validator, and entry precondition injector. |
| `probare-report` | Untrusted | Canonical versioned JSON and SARIF 2.1.0 emitters. |
| `probare-evidence` | Untrusted | Content-addressed evidence packs, Ed25519 `PchSigner`, and `.pch` v2 bundle builder/verifier. |
| `probare-cli` | Untrusted | `probare` CLI (`check`, `verify-ll`, `audit`, `export-pch`, `verify-pch`, `evidence`). |
| `probare-fuzz` | Untrusted | `probare-fuzz` (`map`, `run`, `triage`, `audit`), Unix-socket IPC daemon, C harness generator, and AFL++ custom mutator. |
| `probare-verify` | **Verifier** | Standalone `< 2 MB`, `< 10 ms` offline `.pch` v2 verifier (`probare-core` + Ed25519 + SHA-256 + `tar.gz`). |

---

## 3. Canonical `.pch` v2 256-Byte Header Layout

Shared identically across `probare-core`, `probare-evidence`, `probare-cli`, `probare-fuzz`, and `probare-verify`:

| Byte Range | Size | Field | Description |
|---|---:|---|---|
| `0..4` | 4 B | `magic` | `"LPCH"` |
| `4..5` | 1 B | `version` | `2` |
| `5..6` | 1 B | `verdict` | `0 = PROVED`, `1 = REFUTED`, `2 = UNKNOWN` |
| `6..14` | 8 B | `bug_type` | Canonical `PchBugType` discriminant + null-padded tag (`NONE`, `OOB_READ`, `OOB_WRITE`, `INT_OVERFLOW`, `NULL_DEREF`, `DIV_ZERO`, `INVALID_SHIFT`, `UAF`, `DUP_FREE`, `STALE_CB`, `OTHER`) |
| `14..18` | 4 B | `line` | `u32` LE (`0` if unknown) |
| `18..22` | 4 B | `k_bound` | `u32` LE loop unrolling bound `K` |
| `22..38` | 16 B | `solver1` | Null-padded ASCII (e.g. `"z3-5.1.0"`) |
| `38..54` | 16 B | `solver2` | Null-padded ASCII (e.g. `"cvc5-1.4.2"`) |
| `54..86` | 32 B | `ll_sha256` | SHA-256 of target `.ll` |
| `86..118` | 32 B | `smt_sha256` | SHA-256 of SMT trace |
| `118..150` | 32 B | `results_sha256` | SHA-256 of `results.json` |
| `150..182` | 32 B | `exploit_sha256` | SHA-256 of `exploit.c` (`[0; 32]` when `PROVED`) |
| `182..190` | 8 B | `timestamp` | `u64` LE Unix timestamp (seconds) |
| `190..192` | 2 B | `reserved` | `[0; 2]` alignment padding |
| `192..256` | 64 B | `signature` | Ed25519 signature over `bytes[0..192]` |

Optional trailing bytes `256..EOF` contain a deterministic `tar.gz` archive of `results.json`, `exploit.c`, `target.ll`, and `smt_trace.smt2`, each verified against its signed header SHA-256 digest by `probare-verify`.
