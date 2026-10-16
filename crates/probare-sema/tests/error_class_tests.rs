//! Tests verifying that each error class produces a SemaError with expected code, span, and message.

use probare_core::Span;
use probare_sema::{check_source, SemaError};

fn get_err(src: &str) -> SemaError {
    match check_source(src) {
        Err(e) => e,
        Ok(_) => panic!("expected error for source: {src}"),
    }
}

#[test]
fn test_e0001_parse_error() {
    let err = get_err("fn f( { }");
    assert_eq!(err.code(), "E0001");
    assert!(err.message().contains("parse error"));
}

#[test]
fn test_e0002_duplicate_function() {
    let src = "fn f() { } fn f() { }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0002");
    assert_eq!(err.span(), Span::new(11, 21));
    assert!(err.message().contains("duplicate function name: f"));
}

#[test]
fn test_e0003_duplicate_param() {
    let src = "fn f(a: u8, a: u8) { }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0003");
    assert_eq!(err.span(), Span::new(12, 17));
    assert!(err.message().contains("duplicate parameter name: a"));
}

#[test]
fn test_e0004_undeclared_var() {
    let src = "fn f() -> u8 { return x; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0004");
    assert_eq!(err.span(), Span::new(22, 23));
    assert!(err.message().contains("use of undeclared variable `x`"));
}

#[test]
fn test_e0005_immutable_assign() {
    let src = "fn f() { let x: u8 = 1; x = 2; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0005");
    assert_eq!(err.span(), Span::new(24, 25));
    assert!(err
        .message()
        .contains("assignment to immutable variable `x`"));
}

#[test]
fn test_e0006_type_mismatch() {
    let src = "fn f() { let x: u8 = true; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0006");
    assert_eq!(err.span(), Span::new(21, 25));
    assert!(err.message().contains("expected u8, found bool"));
}

#[test]
fn test_e0007_ambiguous_literal() {
    let src = "fn f() -> bool { return 1 == 1; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0007");
    assert_eq!(err.span(), Span::new(29, 30));
    assert!(err.message().contains("ambiguous integer literal type"));
}

#[test]
fn test_e0008_literal_overflow() {
    let src = "fn f() -> u8 { let x: u8 = 256; return x; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0008");
    assert_eq!(err.span(), Span::new(27, 30));
    assert!(err.message().contains("does not fit type"));
}

#[test]
fn test_e0009_invalid_unop() {
    let src = "fn f(a: u8) -> u8 { return -a; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0009");
    assert_eq!(err.span(), Span::new(27, 29));
    assert!(err
        .message()
        .contains("unary minus requires a signed integer type"));
}

#[test]
fn test_e0010_invalid_binop() {
    let src = "fn f(a: bool) -> bool { return a + a; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0010");
    assert_eq!(err.span(), Span::new(31, 36));
    assert!(err
        .message()
        .contains("arithmetic, bitwise and shift operators require integer operands"));
}

#[test]
fn test_e0011_invalid_cast() {
    let src = "fn f(a: bool) -> u8 { return a as u8; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0011");
    assert_eq!(err.span(), Span::new(29, 36));
    assert!(err
        .message()
        .contains("casts are allowed between integer types only"));
}

#[test]
fn test_e0012_condition_not_bool() {
    let src = "fn f(a: u8) { if a { } }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0012");
    assert_eq!(err.span(), Span::new(17, 18));
    assert!(err.message().contains("if condition must have type bool"));
}

#[test]
fn test_e0013_missing_return() {
    let src = "fn f() -> u8 { }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0013");
    assert_eq!(err.span(), Span::new(0, 16));
    assert!(err.message().contains("missing return on some path"));
}

#[test]
fn test_e0014_invalid_return() {
    let src = "fn f() { return 1; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0014");
    assert_eq!(err.span(), Span::new(16, 17));
    assert!(err
        .message()
        .contains("void function cannot return a value"));
}

#[test]
fn test_e0015_unknown_function() {
    let src = "fn f(y: u8) -> u8 { return g(y); }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0015");
    assert_eq!(err.span(), Span::new(27, 31));
    assert!(err
        .message()
        .contains("call to undeclared or recursive function `g`"));
}

#[test]
fn test_e0016_call_arity() {
    let src = "fn g(x: u8) -> u8 { return x; } fn f() -> u8 { return g(1, 2); }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0016");
    assert_eq!(err.span(), Span::new(54, 61));
    assert!(err.message().contains("expects 1 arguments, found 2"));
}

#[test]
fn test_e0017_void_expr() {
    let src = "fn g() { } fn f() -> u8 { return g() + 1; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0017");
    assert_eq!(err.span(), Span::new(33, 36));
    assert!(err
        .message()
        .contains("void function `g` cannot be used as an expression"));
}

#[test]
fn test_e0018_invalid_index() {
    let src = "fn f(a: u8) -> u8 { return a[0]; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0018");
    assert_eq!(err.span(), Span::new(27, 31));
    assert!(err.message().contains("cannot index non-array expression"));
}

#[test]
fn test_e0019_invalid_spec_var() {
    let src = "fn f(a: u8) -> u8 requires result == a; { return a; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0019");
    assert_eq!(err.span(), Span::new(27, 33));
    assert!(err
        .message()
        .contains("`result` is allowed only in postconditions"));
}

#[test]
fn test_e0020_spec_not_bool() {
    let src = "fn f(a: u8) requires a; { }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0020");
    assert_eq!(err.span(), Span::new(12, 22));
    assert!(err
        .message()
        .contains("requires specification must have type bool"));
}

#[test]
fn test_e0021_quantifier_error() {
    let src = "fn f(n: bool) requires forall i in 0..n: true; { }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0021");
    assert_eq!(err.span(), Span::new(38, 39));
    assert!(err.message().contains("quantifier bounds must be integers"));
}

#[test]
fn test_e0022_decreases_not_int() {
    let src = "fn f(b: bool) { while b decreases b; { } }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0022");
    assert_eq!(err.span(), Span::new(34, 35));
    assert!(err
        .message()
        .contains("loop decreases measure must be an integer"));
}

#[test]
fn test_signed_array_index_is_type_error() {
    // M23 equivalence evidence: a signed array index is a type error, so the
    // array-index lower-bound check is a tautology for every well-typed program.
    let src = "fn get(a: [u32; 4], i: i8) -> u32 { return a[i]; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0006");
}

#[test]
fn test_signed_shift_amount_is_type_error() {
    // M34 equivalence evidence: a signed shift amount is a type error, so the
    // shift non-negative check is unreachable for every well-typed program.
    let src = "fn sh(a: u8, s: i8) -> u8 { return a << s; }";
    let err = get_err(src);
    assert_eq!(err.code(), "E0006");
}
