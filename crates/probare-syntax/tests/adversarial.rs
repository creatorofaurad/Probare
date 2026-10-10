//! Independent adversarial tests for the Probare-core parser (M1).
//!
//! OWNER: Charles. The code generator must NOT edit this file. If a test here
//! fails, the parser is wrong, not the test.
//!
//! Adjust only the `use` line below if the crate re-exports differ
//! (it must provide `parse(&str)` and the `SyntaxError::TooDeep` variant).
//! These tests do not depend on the shape of the AST.

use probare_syntax::{parse, SyntaxError};
use std::thread;

/// Runs `f` on a thread with a 1 MiB stack, the smallest we promise to support.
/// A stack overflow aborts the whole test process, which also counts as failure.
fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    match thread::Builder::new().stack_size(1 << 20).spawn(f) {
        Ok(handle) => assert!(handle.join().is_ok(), "test thread panicked"),
        Err(e) => panic!("could not spawn thread: {e}"),
    }
}

fn too_deep(src: &str) -> bool {
    matches!(parse(src), Err(SyntaxError::TooDeep(_)))
}

fn wrap_return(expr: &str) -> String {
    format!("fn f() -> u8 {{ return {expr}; }}")
}

// ---- Hostile depth: must return TooDeep, never crash -------------------

#[test]
fn deep_parentheses() {
    on_small_stack(|| {
        let src = wrap_return(&format!("{}1{}", "(".repeat(200_000), ")".repeat(200_000)));
        assert!(too_deep(&src));
    });
}

#[test]
fn deep_blocks() {
    on_small_stack(|| {
        let src = format!(
            "fn f() {{ {}{} }}",
            "{".repeat(200_000),
            "}".repeat(200_000)
        );
        assert!(too_deep(&src));
    });
}

#[test]
fn deep_unary_minus() {
    on_small_stack(|| {
        let src = wrap_return(&format!("{}1", "-".repeat(200_000)));
        assert!(too_deep(&src));
    });
}

#[test]
fn deep_index_chain() {
    on_small_stack(|| {
        let src = wrap_return(&format!("a{}0{}", "[".repeat(100_000), "]".repeat(100_000)));
        assert!(too_deep(&src));
    });
}

#[test]
fn deep_implication_chain() {
    on_small_stack(|| {
        let src = format!("fn f() ensures {}true; {{ }}", "true ==> ".repeat(200_000));
        assert!(too_deep(&src));
    });
}

#[test]
fn long_left_associative_chain_has_bounded_height() {
    // Builds a very tall left-leaning tree without deep recursion. The height
    // cap must reject it, and dropping any partial tree must not overflow.
    on_small_stack(|| {
        let src = wrap_return(&format!("{}1", "1+".repeat(200_000)));
        assert!(too_deep(&src));
    });
}

#[test]
fn deep_nested_array_types() {
    on_small_stack(|| {
        let src = format!(
            "fn f(x: {}u8{}) {{ }}",
            "[".repeat(100_000),
            ";1]".repeat(100_000)
        );
        assert!(too_deep(&src));
    });
}

#[test]
fn modest_nesting_still_parses_on_small_stack() {
    on_small_stack(|| {
        let src = wrap_return(&format!("{}1{}", "(".repeat(40), ")".repeat(40)));
        assert!(parse(&src).is_ok());
    });
}

// ---- Inputs that must be rejected, without panicking -------------------

#[test]
fn oversized_array_length_is_rejected_not_truncated() {
    // 18446744073709551620 = u64::MAX + 5; wrapping would give length 4.
    assert!(parse("fn f(x: [u8; 18446744073709551620]) { }").is_err());
}

#[test]
fn zero_length_array_is_rejected() {
    assert!(parse("fn f(x: [u8; 0]) { }").is_err());
}

#[test]
fn chained_comparison_is_rejected() {
    assert!(parse("fn f(a: u8, b: u8, c: u8) -> bool { return a < b < c; }").is_err());
}

#[test]
fn if_without_block_is_rejected() {
    assert!(parse("fn f() { if true return; }").is_err());
}

#[test]
fn while_without_decreases_is_rejected() {
    assert!(parse("fn f() { while true { } }").is_err());
}

#[test]
fn trailing_comma_is_rejected() {
    assert!(parse("fn f(a: u8,) { }").is_err());
    assert!(parse("fn f() { g(1,); }").is_err());
}

#[test]
fn old_and_result_do_not_parse_in_executable_code() {
    assert!(parse("fn f() -> u8 { return result; }").is_err());
    assert!(parse("fn f(a: u8) -> u8 { return old(a); }").is_err());
}

#[test]
fn garbage_never_panics() {
    for src in [
        "",
        "fn",
        "fn f(",
        "fn f() {",
        "\u{0}",
        "é",
        "0x",
        "1u99",
        "/*",
        "fn f() ==> {}",
    ] {
        let _ = parse(src);
    }
}

// ---- Inputs that must parse: the spec and conformance programs ---------

#[test]
fn conformance_001_shape_parses() {
    let src = "fn add_guarded(a: u8, b: u8) -> u8 requires a <= 100; requires b <= 100; \
               ensures result == a + b; { return a + b; }";
    assert!(parse(src).is_ok());
}

#[test]
fn conformance_003_shape_parses() {
    let src = "fn abs(x: i8) -> i8 ensures result >= 0; { if x < 0 { return -x; } return x; }";
    assert!(parse(src).is_ok());
}

#[test]
fn quantifier_with_range_parses() {
    assert!(parse("fn f(n: u64) requires forall i in 0..n: i < n; { }").is_ok());
    assert!(parse("fn f(n: u64) requires exists i in 0..n: i == 0; { }").is_ok());
}

#[test]
fn implication_parses_in_specs() {
    assert!(parse("fn f(a: u8) ensures a == a ==> true; { }").is_ok());
    assert!(parse("fn f(a: bool, b: bool, c: bool) ensures a ==> b ==> c; { }").is_ok());
}

#[test]
fn while_with_invariant_and_decreases_parses() {
    let src = "fn f(n: u64) { let mut i: u64 = 0; \
               while i < n invariant i <= n; decreases n - i; { i = i + 1; } }";
    assert!(parse(src).is_ok());
}

#[test]
fn call_statement_parses() {
    assert!(parse("fn g(x: u8) { } fn f() { g(1); }").is_ok());
}
