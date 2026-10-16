# Probare Architecture Delta (Phase Z3)

Generated strictly from real command outputs and artifacts:
- Cargo workspace metadata: `reports/Z/cargo_metadata.json`
- CLI help output: `reports/Z/probare_help.txt`
- CLI check help: `reports/Z/probare_check_help.txt`
- CLI verify-ll help: `reports/Z/probare_verify_ll_help.txt`

## 1. Workspace Crates & Topography
From `reports/Z/cargo_metadata.json`:
- `probare-core`: Core types, `Span`, `mutant!` macro, unified mutation registry (`MUTANTS` + `MUTANTS_G`).
- `probare-syntax`: AST, lexer, and parser for `.prb` contracts.
- `probare-sema`: Semantic analysis, type checking, and variable scope tables.
- `probare-ir`: SMT Logic IR (Terms and Formulas) with complete 2's complement semantics and safety predicates.
- `probare-vcgen`: Weakest-precondition generation and verification condition extraction.
- `probare-smt`: SMT-LIB 2 emitter for QF_BV and QF_ABV queries.
- `probare-driver`: Z3 and cvc5 process execution, timeout handling, and SMT answer/model parsing.
- `probare-interp`: Direct concrete interpreter and counterexample replay mechanics.
- `probare-verdict`: Dual-solver consensus lattice, result classification, and aggregation.
- `probare-report`: Output formatting for text, JSON v1, and SARIF 2.1.0.
- `probare-evidence`: Content-addressed audit evidence pack generator and verification engine (`--export-evidence`, `--check-evidence`).
- `probare-assume`: Environment assumptions parser and validator (`--assume`).
- `probare-llvm`: LLVM IR C-path frontend, block analysis, and instruction lowering (`verify-ll`).
- `probare-cli`: Unified binary entrypoint.

## 2. CLI Interface & Capabilities
From `reports/Z/probare_help.txt`:
```
usage: probare <command> [options]

commands:
  check <file> [--format text|json|sarif] [--export-evidence <dir>] [--check-evidence <dir>] [--assume <file>]   verify a Probare-core file
  verify-ll <file.ll> [--format text|json]  verify an LLVM IR file (C path)
  version                                    print version information
```

## 3. Exit Code Semantics
- `0`: PROVED (All obligations verified by dual-solver unsat consensus).
- `10`: REFUTED_CONFIRMED (A counterexample was verified and reproduced).
- `11`: POSSIBLE_VIOLATION / UNKNOWN (Model found without replay confirmation, or solver inconclusive).
- `20`: ERROR / SOLVER_DISAGREEMENT / UNSUPPORTED (Internal error, unapproved solver version, or unmodeled feature).
