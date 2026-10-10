# Specifications

The specification is the product. Implementations come and go; the spec and
its conformance suite are what a standard is made of.

- `v0/SPEC.md` is the draft Probare-core v0 specification.
- A released spec version is **immutable**. Fixes and extensions go into a new
  version directory (`v1/`, ...), never into an existing one.
- Every conformance case in `../conformance/` states which spec version it
  tests. A second, independent implementation should be able to run the suite
  without reading any Rust.
- `CHANGELOG.md` records every spec change and why.
