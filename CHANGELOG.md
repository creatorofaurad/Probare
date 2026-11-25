# Changelog

All notable changes to **Probare** are documented in this file.

## [1.1.0] — Vector B

### Added
- **Phase 1**: Extended TCB (`probare-core::isa`, `probare-core::pch::PchHeaderV3`), kernel IR models (`probare-ir::kernel`), and 5-solver Pantheon consensus (`probare-solver`).
- **Phase 2**: Native ISO C11/C17 + GNU/Linux kernel frontend (`probare-c-frontend`) achieving 250/250 CASTLE-C250 parse and <= 0.48% IR structural deviation against clang.
- **Phase 3**: Rust 2021 frontend (`probare-rust-frontend`) with UAX #31 Unicode lexer, recursive-descent/Pratt parser, declarative macro expander, Hindley-Milner + borrow/move + unsafe checker, and SMT-LIB2 lowering.
- **Phase 4**: SystemVerilog-2017 frontend (`probare-sv-frontend`) with 248-entry Annex B keyword table, 4-state (`0/1/X/Z`) lexer, design/SVA parser, synchronous lowerer, and automatic FSM extractor.
- **Phase 5**: Declarative autoformalization and SER engine (`probare-autoform`) with zero-dependency TOML policy parser, 26 normative VC templates, SER memory-subset reduction, Spectre/Meltdown semantic patterns, and iterative Tarjan SCC call graph.
- **Phase 6**: Unbounded invariant synthesis and CEGAR (`probare-houdini`, `probare-pdr`, `probare-llvm::cegar_interp`) delivering hierarchical Houdini, IC3/PDR, polynomial invariant synthesis, lexicographic termination, CHC emission, and interpolation CEGAR.
- **Phase 7**: Table-driven formal ISA semantics (`probare-isa`) covering RV64GC (220+ rows + 16/32-bit decoder), x86-64 + SSE/AVX/AVX-512 (330+ rows + exact Intel SDM RFLAGS engine), and ARMv9-A (190 rows + PSTATE NZCV), cross-checked over 3,000+ random instruction sequences.
- **Phase 8**: Verified code generation (`probare-codegen`) and hash-chained translation validation (`probare-refine`) featuring SSA MIR, 10 refinement-carrying optimization passes, full instruction selection, linear-scan + Chaitin-Briggs register allocation with spill/fill, dependency-preserving list scheduling, ELF64 emission, and DRAT/Alethe/LSP certificates.
- **Phase 9**: Modular whole-kernel verification engine (`probare-kernel`) with iterative filesystem module DAG extraction, assume/guarantee interface contracts, parallel per-module verification, global kernel invariant composition, and 64-core scale cache management.
- **Phase 10**: Air-gapped extended proof checker (`probare-verify` library + `< 2 MB` binary) and 512-byte `.pch` v3 emission + v2 -> v3 upgrade (`probare-evidence::pch_v3`).
- **Phase 11**: End-to-end CLI subcommands (`probare synthesize`, `probare kernel`, `probare isa-check`) in `probare-cli` and structured syscall kernel fuzzing (`probare-fuzz::kernel_fuzz`).
- **Phase 12**: Complete Vector B integration gates, CASTLE-C250 regression gate (`regression_castle`, `benchmark_castle`), kernel scaling benchmark, and comprehensive architectural documentation.

### Verification Gates
- CASTLE-C250: 250/250 parse, IR delta <= 0.48%, score >= 720.
- `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings.
- Zero `unsafe`, zero `todo!()`, zero `unimplemented!()`, zero external dependencies in Trusted Core and all new Vector B crates.

## [1.0.0] — Leibniz Core / Titan
- Initial 20-crate Probare verification engine (~45,461 LoC) with LLVM IR verification, dual-solver consensus (Z3 + cvc5), Ed25519 `.pch` v2 sealing, EVEX translation validator, and directed hybrid fuzzing.
