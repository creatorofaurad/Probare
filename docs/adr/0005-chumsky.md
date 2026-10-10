# ADR 0005: Use chumsky for parsing Probare-core / Forge-core

- Status: proposed
- Crate: `chumsky`
- Version: `=0.9.3`
- License: MIT
- Reason: Module M1 (`forge-syntax`) requires a parser and lexer with precise span tracking and error recovery for the Probare-core grammar (spec §2.2). `chumsky` provides parser combinators that produce structured errors without panicking. Version 0.9.3 is the stable 0.9 release series, avoiding unstable alpha APIs while strictly adhering to `unsafe_code = "forbid"` and the zero-panic invariant on untrusted input.
- Consequences: Adds `chumsky = "=0.9.3"` to `crates/forge-syntax/Cargo.toml`.
