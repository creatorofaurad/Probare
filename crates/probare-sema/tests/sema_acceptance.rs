//! Independent accept/reject matrix for the Probare-core type checker (M2).
//!
//! OWNER: Charles. The code generator must NOT edit this file. If a case here
//! fails, the checker is wrong, not the test. Cases only use `is_ok()` and
//! `is_err()`, so they do not depend on the shape of the typed IR.
//!
//! Required entry point (change only this `use` line if the crate is renamed):
//!     pub fn check_source(source: &str) -> Result<ir::Program, SemaError>

use probare_ir as ir;
use probare_sema::{check_source, SemaError};

fn ok(src: &str) {
    assert!(check_source(src).is_ok(), "should ACCEPT: {src}");
}

fn bad(src: &str) {
    assert!(check_source(src).is_err(), "should REJECT: {src}");
}

// ---- The conformance programs ------------------------------------------

#[test]
fn conformance_programs_check() {
    ok(
        "fn add_guarded(a: u8, b: u8) -> u8 requires a <= 100; requires b <= 100; \
        ensures result == a + b; { return a + b; }",
    );
    ok("fn add_unguarded(a: u8, b: u8) -> u8 { return a + b; }");
    ok("fn abs(x: i8) -> i8 ensures result >= 0; { if x < 0 { return -x; } return x; }");
}

// ---- Literals -----------------------------------------------------------

#[test]
fn unsuffixed_literal_takes_type_from_context() {
    ok("fn f(a: u8) -> u8 { return a + 1; }");
    ok("fn f() -> u8 { let x: u8 = 200; return x; }");
}

#[test]
fn literal_must_fit_its_type() {
    bad("fn f() -> u8 { let x: u8 = 256; return x; }");
    bad("fn f() -> i8 { return 128; }");
    bad("fn f() -> u8 { return -1; }");
}

#[test]
fn negative_literal_at_type_minimum_is_allowed() {
    ok("fn f() -> i8 { return -128; }");
}

#[test]
fn literal_without_any_context_is_ambiguous() {
    bad("fn f() -> bool { return 1 == 1; }");
}

// ---- Operators and types ------------------------------------------------

#[test]
fn operands_must_have_the_same_type() {
    bad("fn f(a: u8, b: u16) -> u8 { return a + b; }");
    bad("fn f(a: u8, b: i8) -> bool { return a == b; }");
}

#[test]
fn bool_is_not_a_number() {
    bad("fn f(a: bool) -> bool { return a + a; }");
    bad("fn f(a: bool, b: bool) -> bool { return a < b; }");
    ok("fn f(a: bool, b: bool) -> bool { return a == b; }");
    ok("fn f(a: bool, b: bool) -> bool { return a && b || !a; }");
}

#[test]
fn unsigned_negation_is_rejected() {
    bad("fn f(a: u8) -> u8 { return -a; }");
    ok("fn f(a: i8) -> i8 { return -a; }");
}

#[test]
fn bitwise_and_shifts_on_integers() {
    ok("fn f(a: u8, b: u8) -> u8 { return (a << b) | (a & b) ^ ~a; }");
    ok("fn f(a: u8) -> u8 { return a << 1; }");
    bad("fn f(a: bool) -> bool { return ~a; }");
}

#[test]
fn conditions_must_be_bool() {
    bad("fn f(a: u8) { if a { } }");
    bad("fn f(a: u8) { while a decreases a; { } }");
    ok("fn f(a: u8) { if a > 1 { } }");
}

// ---- Casts --------------------------------------------------------------

#[test]
fn casts_between_integer_types_only() {
    ok("fn f(a: u8) -> u16 { return a as u16; }");
    ok("fn f(a: i32) -> u8 { return a as u8; }");
    bad("fn f(a: bool) -> u8 { return a as u8; }");
    bad("fn f(a: u8) -> bool { return a as bool; }");
}

// ---- Variables, mutability, scope --------------------------------------

#[test]
fn undeclared_variable_is_rejected() {
    bad("fn f() -> u8 { return x; }");
}

#[test]
fn let_initializer_type_must_match() {
    bad("fn f() { let x: u8 = true; }");
    bad("fn f(a: u16) { let x: u8 = a; }");
}

#[test]
fn assignment_requires_mut() {
    bad("fn f() { let x: u8 = 1; x = 2; }");
    ok("fn f() { let mut x: u8 = 1; x = 2; }");
    bad("fn f(a: u8) { a = 2; }");
}

#[test]
fn block_scope_and_shadowing() {
    bad("fn f() -> u8 { if true { let y: u8 = 1; } return y; }");
    ok("fn f() -> u8 { let x: u8 = 1; if true { let x: u8 = 2; return x; } return x; }");
}

// ---- Returns ------------------------------------------------------------

#[test]
fn missing_return_is_rejected() {
    bad("fn f() -> u8 { }");
    bad("fn f(a: bool) -> u8 { if a { return 1; } }");
    ok("fn f(a: bool) -> u8 { if a { return 1; } else { return 2; } }");
    ok("fn f() { }");
}

#[test]
fn return_type_must_match() {
    bad("fn f() { return 1; }");
    bad("fn f() -> u8 { return; }");
    bad("fn f() -> u8 { return true; }");
}

// ---- Calls --------------------------------------------------------------

#[test]
fn calls_only_to_earlier_functions() {
    ok("fn g(x: u8) -> u8 { return x; } fn f(y: u8) -> u8 { return g(y) + 1; }");
    bad("fn f(y: u8) -> u8 { return g(y); } fn g(x: u8) -> u8 { return x; }");
    bad("fn f(y: u8) -> u8 { return f(y); }");
}

#[test]
fn call_arity_and_argument_types() {
    bad("fn g(x: u8) -> u8 { return x; } fn f() -> u8 { return g(1, 2); }");
    bad("fn g(x: u8) -> u8 { return x; } fn f(b: bool) -> u8 { return g(b); }");
    bad("fn g(x: u8) -> u8 { return x; } fn f() -> u8 { return g(); }");
}

#[test]
fn void_functions_have_no_value() {
    ok("fn g() { } fn f() { g(); }");
    bad("fn g() { } fn f() -> u8 { return g() + 1; }");
}

#[test]
fn duplicate_names_are_rejected() {
    bad("fn f() { } fn f() { }");
    bad("fn f(a: u8, a: u8) { }");
}

// ---- Arrays -------------------------------------------------------------

#[test]
fn array_indexing() {
    ok("fn f(a: [u8; 4], i: u64) -> u8 { return a[i]; }");
    bad("fn f(a: [u8; 4], i: bool) -> u8 { return a[i]; }");
    bad("fn f(a: u8) -> u8 { return a[0]; }");
}

#[test]
fn array_elements_are_assigned_through_mutable_copies() {
    bad("fn f(a: [u8; 4]) { a[0] = 1; }");
    ok("fn f(a: [u8; 4]) -> u8 { let mut b: [u8; 4] = a; b[0] = 1; return b[0]; }");
    bad("fn f(a: [u8; 4]) { let mut b: [u16; 4] = a; }");
}

// ---- Specifications -----------------------------------------------------

#[test]
fn result_and_old_only_where_allowed() {
    ok("fn f(a: u8) -> u8 ensures result == a; { return a; }");
    bad("fn f(a: u8) -> u8 requires result == a; { return a; }");
    bad("fn f(a: u8) -> u8 requires old(a) == a; { return a; }");
    bad("fn f(a: u8) { assert old(a) == a; }");
    bad("fn f(a: u8) ensures result == a; { }");
    ok("fn f(a: u8) -> u8 ensures old(a) == a; { return a; }");
}

#[test]
fn spec_expressions_must_be_bool() {
    bad("fn f(a: u8) -> u8 ensures result; { return a; }");
    bad("fn f(a: u8) requires a; { }");
    bad("fn f(a: u8) { assert a; }");
}

#[test]
fn quantifiers() {
    ok("fn f(n: u64) requires forall i in 0..n: i < n; { }");
    ok("fn f(n: u64) requires exists i in 0..n: i == 0; { }");
    bad("fn f(n: u64) requires forall i in 0u8..n: i < n; { }");
    bad("fn f(n: u64) requires forall i in 0..n: i; { }");
    bad("fn f(n: bool) requires forall i in 0..n: true; { }");
}

#[test]
fn loops_need_bool_invariants_and_integer_measures() {
    ok("fn f(n: u64) { let mut i: u64 = 0; while i < n invariant i <= n; decreases n - i; { i = i + 1; } }");
    bad("fn f(n: u64) { while n > 0 invariant n; decreases n; { } }");
    bad("fn f(b: bool) { while b decreases b; { } }");
    ok("fn f(n: i64) { while n > 0 decreases n; { } }");
}

#[test]
fn garbage_never_panics() {
    for src in [
        "",
        "fn f(",
        "fn f() -> u8 { return x; }",
        "\u{0}",
        "fn f(x: [u8; 0]) { }",
    ] {
        let _ = check_source(src);
    }
}
