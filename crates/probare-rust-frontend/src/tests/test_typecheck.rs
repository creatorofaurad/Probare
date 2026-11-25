//! Typecheck suite: 30 cases (15 valid, 10 exact-error rejections, 5 unification core).

use crate::lexer::Span;
use crate::typecheck::{PrimTy, Region, Ty, TyVar, TypeChecker, TypeError, UnsafeOpKind};
use crate::{check_rust_source, FrontendError};

const OK_CASES: &[&str] = &[
    "fn f() -> i32 { 1 }",                                        // 1
    "fn f(a: u8, b: u8) -> u8 { a + b }",                         // 2
    "fn f() { let x = 1u64; let _y = x; }",                       // 3
    "fn f() { let t = (1u8, true); }",                            // 4
    "fn f() { let a = [0u32; 4]; }",                              // 5
    "fn f() { if true { 1i32 } else { 2i32 }; }",                 // 6
    "fn f() { let mut x = 0u8; x = 1u8; }",                       // 7
    "fn f() { let c = |x: i32| x + 1; let _ = c(2); }",           // 8
    "fn f() { let r = &1u8; let _ = *r; }",                       // 9
    "fn f() { match 1u8 { 0 => {}, _ => {} } }",                  // 10
    "fn f() { let _ = 1u8 == 2u8; }",                             // 11
    "fn f() { let _ = true && false; }",                          // 12
    "fn f() { for _i in 0u8..4u8 {} }",                           // 13
    "fn f() { let _s: &str = \"hi\"; }",                          // 14
    "fn f() { unsafe { let p: *const u8 = &0u8; let _ = *p; } }", // 15
];

#[test]
fn ok_cases_1_15() {
    for src in OK_CASES {
        let res = check_rust_source(src);
        assert!(res.is_ok(), "expected Ok for `{src}`, got {res:?}");
    }
    let u = check_rust_source(OK_CASES[14]).unwrap();
    assert!(u
        .unsafe_sites
        .iter()
        .any(|s| s.kind == UnsafeOpKind::DerefRawPtr && s.in_unsafe_context));
}

#[test]
fn err_cases_16_25() {
    // 16 mismatch
    assert!(matches!(
        check_rust_source("fn f() { let x = 1u8; let _y: u16 = x; }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
    // 17 ret mismatch
    assert!(matches!(
        check_rust_source("fn f() -> bool { 1u8 }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
    // 18 binop mismatch
    assert!(matches!(
        check_rust_source("fn f() { let _ = 1u8 + true; }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
    // 19 cond not bool
    assert!(matches!(
        check_rust_source("fn f() { if 1u8 {} }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
    // 20 unknown ident
    assert!(matches!(
        check_rust_source("fn f() { let _ = unknown_name; }"),
        Err(FrontendError::Type(TypeError::UnknownIdent { .. }))
    ));
    // 21 use-after-move
    assert!(matches!(
        check_rust_source("fn f() { let x = String::new(); let _y = x; let _z = x; }"),
        Err(FrontendError::Type(TypeError::UseAfterMove { .. }))
    ));
    // 22 double mut borrow
    assert!(matches!(
        check_rust_source("fn f() { let mut x = 0u8; let r = &mut x; let s = &mut x; }"),
        Err(FrontendError::Type(TypeError::AliasedMutableBorrow { .. }))
    ));
    // 23 missing unsafe
    assert!(matches!(
        check_rust_source("fn f() { let p: *const u8 = &0u8; let _ = *p; }"),
        Err(FrontendError::Type(TypeError::MissingUnsafe {
            op: UnsafeOpKind::DerefRawPtr,
            ..
        }))
    ));
    // 24 array len mismatch
    assert!(matches!(
        check_rust_source("fn f() { let a = [0u8; 2]; let _: [u8; 3] = a; }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
    // 25 tuple arity
    assert!(matches!(
        check_rust_source("fn f() { let t = (1u8, 2u8); let _: (u8, u8, u8) = t; }"),
        Err(FrontendError::Type(TypeError::Mismatch { .. }))
    ));
}

#[test]
fn cases_26_30_unification_core() {
    let m = crate::parser::Parser::new(crate::lexer::tokenize("").0).parse_module();
    let mut tc = TypeChecker::new(&m);
    let v = Ty::Var(TyVar(9));
    assert!(tc.unify(&v, &Ty::Prim(PrimTy::U8), Span::default()).is_ok()); // 26
    assert_eq!(tc.resolve(&v), Ty::Prim(PrimTy::U8)); // 27
    let w = Ty::Var(TyVar(10));
    let cyc = Ty::Tuple(vec![w.clone()]);
    assert!(matches!(
        tc.unify(&w, &cyc, Span::default()),
        Err(TypeError::OccursCheck { .. })
    )); // 28
    assert!(matches!(
        tc.unify(&Ty::Prim(PrimTy::U8), &Ty::Prim(PrimTy::U16), Span::default()),
        Err(TypeError::Mismatch { .. })
    )); // 29
    assert!(tc
        .unify(&Ty::Never, &Ty::Prim(PrimTy::Bool), Span::default())
        .is_ok()); // 30
    let _ = Region::Static;
}
