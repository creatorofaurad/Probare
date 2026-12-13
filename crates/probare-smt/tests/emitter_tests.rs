//! Tests for SMT-LIB 2 emitter and syntax validator.

use probare_ir::{safe_add, Formula, Sort, Term};
use probare_smt::{
    detect_logic, emit_get_value, emit_query, emit_sort, emit_term, format_symbol,
    is_simple_symbol, validate_smtlib,
};

#[test]
fn test_symbol_formatting_and_legal_identifiers() {
    assert!(is_simple_symbol("a"));
    assert!(is_simple_symbol("foo_bar"));
    assert!(is_simple_symbol("$t0_1"));
    assert!(is_simple_symbol("res+1"));

    assert_eq!(format_symbol("a"), "a");
    assert_eq!(format_symbol("foo_bar"), "foo_bar");

    // Symbol starting with a digit or containing spaces requires bars
    assert!(!is_simple_symbol("123abc"));
    assert!(!is_simple_symbol("has space"));
    assert_eq!(format_symbol("123abc"), "|123abc|");
    assert_eq!(format_symbol("has space"), "|has space|");
}

#[test]
fn test_bit_vector_literal_syntax() {
    let t = Term::bv_lit(42, 8);
    let s = emit_term(&t);
    assert_eq!(s, "(_ bv42 8)");

    let t64 = Term::bv_lit(1000, 64);
    let s64 = emit_term(&t64);
    assert_eq!(s64, "(_ bv1000 64)");
}

#[test]
fn test_sort_emission() {
    assert_eq!(emit_sort(&Sort::Bool), "Bool");
    assert_eq!(emit_sort(&Sort::BitVec(8)), "(_ BitVec 8)");
    assert_eq!(
        emit_sort(&Sort::Array(
            Box::new(Sort::BitVec(64)),
            Box::new(Sort::BitVec(8))
        )),
        "(Array (_ BitVec 64) (_ BitVec 8))"
    );
}

#[test]
fn test_logic_detection() {
    let a = Term::Var("a".into(), Sort::BitVec(8));
    let b = Term::Var("b".into(), Sort::BitVec(8));

    // Pure bit-vectors without quantifiers -> QF_BV
    let hyp = Formula::BvULe(Box::new(a.clone()), Box::new(Term::bv_lit(100, 8)));
    let goal = safe_add(a.clone(), b.clone(), false, 8);
    assert_eq!(detect_logic(&[hyp.clone()], &goal), "QF_BV");

    // With arrays -> QF_ABV
    let arr = Term::Var(
        "arr".into(),
        Sort::Array(Box::new(Sort::BitVec(64)), Box::new(Sort::BitVec(8))),
    );
    let arr_goal = Formula::eq(
        Term::Select(Box::new(arr), Box::new(Term::bv_lit(0, 64))),
        Term::bv_lit(1, 8),
    );
    assert_eq!(detect_logic(&[hyp.clone()], &arr_goal), "QF_ABV");

    // With quantifiers -> BV / ABV
    let quant_goal = Formula::forall(
        "i",
        Sort::BitVec(8),
        Formula::BvUGe(
            Box::new(Term::Var("i".into(), Sort::BitVec(8))),
            Box::new(Term::bv_lit(0, 8)),
        ),
    );
    assert_eq!(detect_logic(&[hyp], &quant_goal), "BV");
}

#[test]
fn test_query_emission_and_validation() {
    let a = Term::Var("a".into(), Sort::BitVec(8));
    let b = Term::Var("b".into(), Sort::BitVec(8));

    let hyp1 = Formula::BvULe(Box::new(a.clone()), Box::new(Term::bv_lit(100, 8)));
    let hyp2 = Formula::BvULe(Box::new(b.clone()), Box::new(Term::bv_lit(100, 8)));
    let goal = safe_add(a, b, false, 8);

    let script = emit_query(&[hyp1.clone(), hyp2.clone()], &goal);
    let get_val = emit_get_value(&[hyp1, hyp2], &goal);

    assert!(script.starts_with("(set-logic QF_BV)\n"));
    assert!(script.contains("(declare-const a (_ BitVec 8))\n"));
    assert!(script.contains("(declare-const b (_ BitVec 8))\n"));
    assert!(script.contains("(assert (bvule a (_ bv100 8)))\n"));
    assert!(script.contains("(assert (bvule b (_ bv100 8)))\n"));
    assert!(script.contains("(assert (not "));
    assert!(script.contains("(check-sat)\n"));
    assert_eq!(get_val, Some("(get-value (a b))\n".to_string()));

    let valid_res = validate_smtlib(&script);
    assert_eq!(valid_res, Ok(()));
    if let Some(val) = get_val {
        let full_script = format!("{script}{val}");
        assert_eq!(validate_smtlib(&full_script), Ok(()));
    }
}

#[test]
fn test_validator_detects_malformed_sexpr() {
    // Unbalanced parentheses
    assert!(validate_smtlib("(assert true").is_err());
    assert!(validate_smtlib("(assert true))").is_err());
    assert!(validate_smtlib(")(").is_err());

    // Unclosed quote
    assert!(validate_smtlib("(declare-const |var (_ BitVec 8))").is_err());

    // Malformed bit-vector
    assert!(validate_smtlib("(assert (= a (_ bvXYZ 8)))").is_err());
}

#[test]
fn test_killer_m92_sdiv_uses_bvsdiv() {
    let a = Term::Var("a".into(), Sort::BitVec(8));
    let b = Term::Var("b".into(), Sort::BitVec(8));
    let div = Term::BVSDiv(Box::new(a), Box::new(b));
    let s = emit_term(&div);
    assert!(
        s.starts_with("(bvsdiv "),
        "BVSDiv must emit (bvsdiv ...), got: {}",
        s
    );
}

#[test]
fn test_killer_m93_shifts_correct() {
    let a = Term::Var("a".into(), Sort::BitVec(8));
    let b = Term::Var("b".into(), Sort::BitVec(8));
    let lshr = Term::BVLshr(Box::new(a.clone()), Box::new(b.clone()));
    let ashr = Term::BVAshr(Box::new(a), Box::new(b));
    let s_lshr = emit_term(&lshr);
    let s_ashr = emit_term(&ashr);
    assert!(
        s_lshr.starts_with("(bvlshr "),
        "BVLshr must emit (bvlshr ...), got: {}",
        s_lshr
    );
    assert!(
        s_ashr.starts_with("(bvashr "),
        "BVAshr must emit (bvashr ...), got: {}",
        s_ashr
    );
}

#[test]
fn test_killer_m107_bvult_emits_bvult() {
    use probare_smt::emit_formula;
    let a = Term::Var("a".into(), Sort::BitVec(8));
    let b = Term::Var("b".into(), Sort::BitVec(8));
    let f = Formula::BvULt(Box::new(a), Box::new(b));
    let s = emit_formula(&f);
    assert!(
        s.starts_with("(bvult "),
        "BvULt must emit (bvult ...), got: {}",
        s
    );
}

#[test]
fn test_killer_m108_bv_lit_width() {
    let t = Term::bv_lit(42, 8);
    let s = emit_term(&t);
    assert_eq!(s, "(_ bv42 8)", "Literal width must be exact");
}

#[test]
fn test_emit_query_dag_let_compresses_exponential_shared_subterms() {
    // Build a depth-16 DAG where each layer duplicates the previous term twice:
    // uncompressed emission exceeds 2^16 nodes (> 1 MiB); DAG let-compression
    // keeps it linear (< 2 KiB) and syntactically valid SMT-LIB 2.
    let mut cur = Term::BVAdd(
        Box::new(Term::Var("x".into(), Sort::BitVec(32))),
        Box::new(Term::bv_lit(1, 32)),
    );
    for _ in 0..16 {
        cur = Term::BVAdd(Box::new(cur.clone()), Box::new(cur));
    }
    let goal = Formula::Eq(Box::new(cur), Box::new(Term::bv_lit(0, 32)));
    let script = emit_query(&[], &goal);
    assert!(
        script.len() < 2048,
        "DAG let-compression must keep depth-16 shared DAG linear (< 2 KiB), got {} bytes",
        script.len()
    );
    assert!(script.contains("(let (("));
    assert_eq!(validate_smtlib(&script), Ok(()));
}
