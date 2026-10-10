# ADR 0005: Hand-written lexer and recursive-descent parser for Probare-syntax

- Status: rejected (original proposal for chumsky dependency rejected; hand-written zero-dependency approach accepted)
- Decision: Do not add `chumsky` or any external dependency to `probare-syntax`. Implement a hand-written lexer and recursive-descent parser with precedence climbing for binary operators in `probare-syntax` using only the Rust standard library.
- Reason: Keeps the trusted base entirely dependency-free per ADR 0004 and the zero-dependency mandate for trusted crates. A recursive-descent parser with explicit nesting-depth bounds (limit 256) ensures total stack safety, zero heap explosion, and predictable error reporting without third-party supply chain risks.
- Consequences: Parser and lexer are maintained directly in `crates/probare-syntax`.
