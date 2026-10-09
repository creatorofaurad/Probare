# ADR 0001: Small trusted core; `Proved` is unforgeable
- Status: accepted
- Context: the product claim is that a wrong "proved" cannot happen. Code is
  largely AI-generated, so the design must contain mistakes.
- Decision: only `probare-verdict` can construct `Outcome::Proved`, via a token
  with a private field. Trusted crates are listed in TRUST.md and forbid unsafe.
- Consequences: other crates cannot report success by accident. Changes to the
  verdict crate always need human review.
