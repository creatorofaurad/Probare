//! Independent cases for where calls may appear (M2, Rulings 11 to 13).
//!
//! OWNER: Charles. The code generator must NOT edit this file.
//! Same entry point as sema_acceptance.rs: `check_source(&str)`.

use probare_sema::check_source;

fn ok(src: &str) {
    assert!(check_source(src).is_ok(), "should ACCEPT: {src}");
}

fn bad(src: &str) {
    assert!(check_source(src).is_err(), "should REJECT: {src}");
}

const G_BOOL: &str = "fn g(x: bool) -> bool { return x; } ";
const G_U8: &str = "fn g(x: u8) -> u8 { return x; } ";

// ---- Calls are allowed in plain executable positions -------------------

#[test]
fn calls_allowed_in_let_return_assignment_and_arguments() {
    ok(&format!(
        "{G_U8}fn f(a: u8) -> u8 {{ let x: u8 = g(a); return g(x); }}"
    ));
    ok(&format!(
        "{G_U8}fn f(a: u8) -> u8 {{ let mut x: u8 = 0; x = g(a); return x; }}"
    ));
    ok(&format!("{G_U8}fn f(a: u8) -> u8 {{ return g(g(a)); }}"));
    ok(&format!(
        "{G_U8}fn f(a: u8) -> u8 {{ if g(a) > 1 {{ return 1; }} return 0; }}"
    ));
}

#[test]
fn calls_allowed_on_the_right_of_short_circuit_operators() {
    ok(&format!(
        "{G_BOOL}fn f(a: bool) -> bool {{ return a && g(a); }}"
    ));
    ok(&format!(
        "{G_BOOL}fn f(a: bool) -> bool {{ return a || g(a); }}"
    ));
}

// ---- Calls are rejected where hoisting would change meaning ------------

#[test]
fn calls_rejected_in_while_conditions() {
    bad(&format!(
        "{G_U8}fn f(n: u8) {{ while g(n) > 0 decreases n; {{ }} }}"
    ));
}

#[test]
fn calls_rejected_in_loop_measures_and_invariants() {
    bad(&format!(
        "{G_U8}fn f(n: u8) {{ while n > 0 decreases g(n); {{ }} }}"
    ));
    bad(&format!(
        "{G_U8}fn f(n: u8) {{ while n > 0 invariant g(n) == n; decreases n; {{ }} }}"
    ));
}

#[test]
fn calls_rejected_in_specifications() {
    bad(&format!(
        "{G_U8}fn f(a: u8) -> u8 requires g(a) == a; {{ return a; }}"
    ));
    bad(&format!(
        "{G_U8}fn f(a: u8) -> u8 ensures result == g(a); {{ return a; }}"
    ));
    bad(&format!("{G_U8}fn f(a: u8) {{ assert g(a) == a; }}"));
}

#[test]
fn garbage_never_panics() {
    for src in [
        "fn f() { while f() decreases 1u8; { } }",
        "fn g() -> bool { return g() && g(); }",
    ] {
        let _ = check_source(src);
    }
}
