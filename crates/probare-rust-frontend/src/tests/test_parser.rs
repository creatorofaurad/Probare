//! Parser suite: 50 snippets covering every AST item, expression, pattern, and type kind,
//! plus precedence, non-associativity, and generic angle-bracket splitting assertions.

use crate::lexer::tokenize;
use crate::parser::{BinOp, ExprKind, ItemKind, Parser, PatKind, RustParseError, StmtKind, TyKind};

fn parse_ok(src: &str) -> crate::parser::RustModule {
    let (t, e) = tokenize(src);
    assert!(e.is_empty(), "lex {src}: {e:?}");
    let mut p = Parser::new(t);
    let m = p.parse_module();
    assert!(p.errors.is_empty(), "parse {src}: {:?}", p.errors);
    m
}

const ITEM_SNIPPETS: &[(&str, &str)] = &[
    ("fn f() {}", "fn"),
    ("pub const fn g() -> u8 { 0 }", "fn"),
    ("async fn h() {}", "fn"),
    ("unsafe fn u() {}", "fn"),
    ("extern \"C\" fn e() {}", "fn"),
    ("struct S { a: i32 }", "struct"),
    ("struct T(u8, u16);", "struct"),
    ("struct U;", "struct"),
    ("union Un { a: u32, b: f32 }", "union"),
    ("enum E { A, B(u8), C { x: i32 } }", "enum"),
    ("enum D { X = 1, Y = 2 }", "enum"),
    ("trait Tr { fn m(&self); }", "trait"),
    ("unsafe trait Ut {}", "trait"),
    ("trait Sub: Super + Sized {}", "trait"),
    ("impl S { fn m(&self) {} }", "impl"),
    ("impl Tr for S {}", "impl"),
    ("impl !Send for S {}", "impl"),
    ("mod m { fn inner() {} }", "mod"),
    ("mod ext;", "mod"),
    ("use a::b::c;", "use"),
    ("use a::{b, c as d};", "use"),
    ("use a::*;", "use"),
    ("extern crate alloc;", "extern_crate"),
    ("extern \"C\" { fn puts(p: *const u8); }", "extern_block"),
    ("const K: u32 = 7;", "const"),
    ("static mut G: u32 = 0;", "static"),
    ("type Alias = Vec<u8>;", "type"),
    ("macro_rules! m { () => {} }", "macro_rules"),
    ("foo!(bar);", "macro_call"),
    ("fn g<T: Clone, const N: usize>(a: [T; N]) {}", "fn"),
    ("fn w<'a, T>(x: &'a T) where T: Send {}", "fn"),
];

#[test]
fn all_item_forms() {
    for (src, tag) in ITEM_SNIPPETS {
        let m = parse_ok(src);
        assert!(!m.items.is_empty(), "{src}");
        let actual = match &m.items[0].kind {
            ItemKind::Fn(_) => "fn",
            ItemKind::Struct { .. } => "struct",
            ItemKind::Union { .. } => "union",
            ItemKind::Enum { .. } => "enum",
            ItemKind::Trait { .. } => "trait",
            ItemKind::Impl(_) => "impl",
            ItemKind::Mod { .. } => "mod",
            ItemKind::Use { .. } => "use",
            ItemKind::ExternCrate { .. } => "extern_crate",
            ItemKind::ExternBlock { .. } => "extern_block",
            ItemKind::Const { .. } => "const",
            ItemKind::Static { .. } => "static",
            ItemKind::TypeAlias { .. } => "type",
            ItemKind::MacroRules(_) => "macro_rules",
            ItemKind::MacroCall(_) => "macro_call",
            _ => "other",
        };
        assert_eq!(actual, *tag, "{src}");
    }
}

const EXPR_SNIPPETS: &[(&str, &str)] = &[
    ("fn f() { let _ = 1 + 2 * 3; }", "binary"),
    ("fn f() { let _ = (1, 2, 3); }", "tuple"),
    ("fn f() { let _ = [1, 2, 3]; }", "array"),
    ("fn f() { let _ = [0u8; 16]; }", "array_repeat"),
    ("fn f() { let _ = S { a: 1, ..b }; }", "struct_lit"),
    ("fn f() { if c { 1 } else { 2 }; }", "if"),
    ("fn f() { if let Some(x) = o { x; } }", "if_let"),
    ("fn f() { while c {} }", "while"),
    ("fn f() { while let Some(x) = it {} }", "while_let"),
    ("fn f() { for x in xs {} }", "for"),
    ("fn f() { 'outer: loop { break 'outer; } }", "loop"),
    ("fn f() { match x { Some(a) if a > 0 => a, _ => 0 }; }", "match"),
    ("fn f() { let _ = |x: i32| -> i32 { x }; }", "closure"),
    ("fn f() { let _ = move || 1; }", "closure"),
    ("fn f() { unsafe { *p }; }", "unsafe"),
    ("fn f() { let _ = async { 1 }; }", "async"),
    ("fn f() { let _ = x.await; }", "await"),
    ("fn f() { let _ = g()?; }", "try"),
    ("fn f() { let Some(x) = o else { return; }; }", "let_else"),
];

#[test]
fn all_expr_forms() {
    assert_eq!(ITEM_SNIPPETS.len() + EXPR_SNIPPETS.len(), 50);
    for (src, expected_tag) in EXPR_SNIPPETS {
        let m = parse_ok(src);
        let ItemKind::Fn(f) = &m.items[0].kind else {
            panic!("expected fn: {src}");
        };
        let body = f.body.as_ref().expect("body");
        let tag = if let Some(stmt) = body.stmts.first() {
            match &stmt.kind {
                StmtKind::Let {
                    init: Some(e),
                    else_blk: None,
                    ..
                } => expr_tag(&e.kind),
                StmtKind::Let {
                    else_blk: Some(_), ..
                } => "let_else",
                StmtKind::Expr(e, _) => expr_tag(&e.kind),
                _ => "other",
            }
        } else if let Some(tail) = &body.tail {
            expr_tag(&tail.kind)
        } else {
            "empty"
        };
        assert_eq!(tag, *expected_tag, "{src}");
    }
}

fn expr_tag(k: &ExprKind) -> &'static str {
    match k {
        ExprKind::Binary { .. } => "binary",
        ExprKind::Tuple(_) => "tuple",
        ExprKind::Array(_) => "array",
        ExprKind::ArrayRepeat { .. } => "array_repeat",
        ExprKind::StructLit { .. } => "struct_lit",
        ExprKind::If { .. } => "if",
        ExprKind::IfLet { .. } => "if_let",
        ExprKind::While { .. } => "while",
        ExprKind::WhileLet { .. } => "while_let",
        ExprKind::For { .. } => "for",
        ExprKind::Loop { .. } => "loop",
        ExprKind::Match { .. } => "match",
        ExprKind::Closure { .. } => "closure",
        ExprKind::UnsafeBlock(_) => "unsafe",
        ExprKind::AsyncBlock { .. } => "async",
        ExprKind::Await(_) => "await",
        ExprKind::TryOp(_) => "try",
        _ => "other",
    }
}

#[test]
fn pat_and_type_coverage() {
    let m = parse_ok(
        "fn f() { match v { (a, ..) => {}, S { x, .. } => {}, [first, mid @ .., last] => {}, Some(1 | 2) => {}, 1..=9 => {}, &mut r => {}, name @ Some(_) => {}, _ => {} } }",
    );
    let ItemKind::Fn(f) = &m.items[0].kind else {
        panic!("expected fn");
    };
    let tail = f.body.as_ref().unwrap().tail.as_ref().unwrap();
    let ExprKind::Match { arms, .. } = &tail.kind else {
        panic!("expected match");
    };
    assert!(matches!(arms[0].pat.kind, PatKind::Tuple(_)));
    assert!(matches!(arms[1].pat.kind, PatKind::Struct { rest: true, .. }));
    assert!(matches!(arms[2].pat.kind, PatKind::Slice { middle: Some(_), .. }));
    assert!(matches!(arms[3].pat.kind, PatKind::TupleStruct { .. }));
    assert!(matches!(arms[4].pat.kind, PatKind::Range { inclusive: true, .. }));
    assert!(matches!(arms[5].pat.kind, PatKind::Ref { is_mut: true, .. }));
    assert!(matches!(arms[6].pat.kind, PatKind::Ident { subpat: Some(_), .. }));
    assert!(matches!(arms[7].pat.kind, PatKind::Wild));

    let m2 = parse_ok(
        "fn t<'a>(a: &'a mut u8, b: *const u8, c: [u8; 4], d: &[u8], e: (u8, u16), f: unsafe extern \"C\" fn(u8) -> u8, g: dyn Send + 'a, h: impl Clone, i: for<'x> fn(&'x u8), j: !) {}",
    );
    let ItemKind::Fn(tf) = &m2.items[0].kind else {
        panic!("expected fn");
    };
    assert!(matches!(tf.params[0].ty.kind, TyKind::Ref { is_mut: true, .. }));
    assert!(matches!(tf.params[1].ty.kind, TyKind::RawPtr { is_mut: false, .. }));
    assert!(matches!(tf.params[2].ty.kind, TyKind::Array { .. }));
    assert!(matches!(tf.params[4].ty.kind, TyKind::Tuple(_)));
    assert!(matches!(tf.params[5].ty.kind, TyKind::FnPtr { is_unsafe: true, .. }));
    assert!(matches!(tf.params[6].ty.kind, TyKind::TraitObject { .. }));
    assert!(matches!(tf.params[7].ty.kind, TyKind::ImplTrait { .. }));
    assert!(matches!(tf.params[8].ty.kind, TyKind::ForHrtb { .. }));
    assert!(matches!(tf.params[9].ty.kind, TyKind::Never));
}

#[test]
fn precedence_nonassoc_and_angle_splitting() {
    let m = parse_ok("fn f() { let _ = 1 + 2 * 3; }");
    let ItemKind::Fn(f) = &m.items[0].kind else {
        panic!("expected fn");
    };
    let body = f.body.as_ref().unwrap();
    let StmtKind::Let { init: Some(e), .. } = &body.stmts[0].kind else {
        panic!("expected let");
    };
    assert!(matches!(
        &e.kind,
        ExprKind::Binary {
            op: BinOp::Add,
            rhs,
            ..
        } if matches!(rhs.kind, ExprKind::Binary { op: BinOp::Mul, .. })
    ));

    // Chained comparisons must report NonAssociativeChain.
    let (t, _) = tokenize("fn f() { let _ = a < b < c; }");
    let mut p = Parser::new(t);
    let _ = p.parse_module();
    assert!(
        p.errors
            .iter()
            .any(|e| matches!(e, RustParseError::NonAssociativeChain { .. })),
        "expected NonAssociativeChain, got {:?}",
        p.errors
    );

    // Nested generics `Vec<Vec<i32>>` split `>>` cleanly.
    let gm = parse_ok("type Nested = Vec<Vec<i32>>;");
    assert_eq!(gm.items.len(), 1);

    // Doc comment converts to #[doc = "..."] attribute.
    let dm = parse_ok("/// hello doc\nfn documented() {}");
    assert_eq!(dm.items[0].attrs.len(), 1);
    assert_eq!(dm.items[0].attrs[0].path.segments[0].ident, "doc");
}
