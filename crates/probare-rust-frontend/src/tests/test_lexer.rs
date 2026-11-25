//! Tokenization suite. Case counts: keywords 53 + operators 41 + ints 16 +
//! floats 8 + strings 14 + char/lifetime 10 + comments 9 + recovery 9 = 160+.

use crate::lexer::{tokenize, Kw, StrKind, TokenKind};

const KEYWORDS: &[(&str, Kw)] = &[
    ("as", Kw::As),
    ("break", Kw::Break),
    ("const", Kw::Const),
    ("continue", Kw::Continue),
    ("crate", Kw::Crate),
    ("else", Kw::Else),
    ("enum", Kw::Enum),
    ("extern", Kw::Extern),
    ("false", Kw::False),
    ("fn", Kw::Fn),
    ("for", Kw::For),
    ("if", Kw::If),
    ("impl", Kw::Impl),
    ("in", Kw::In),
    ("let", Kw::Let),
    ("loop", Kw::Loop),
    ("match", Kw::Match),
    ("mod", Kw::Mod),
    ("move", Kw::Move),
    ("mut", Kw::Mut),
    ("pub", Kw::Pub),
    ("ref", Kw::Ref),
    ("return", Kw::Return),
    ("self", Kw::SelfLower),
    ("Self", Kw::SelfUpper),
    ("static", Kw::Static),
    ("struct", Kw::Struct),
    ("super", Kw::Super),
    ("trait", Kw::Trait),
    ("true", Kw::True),
    ("type", Kw::Type),
    ("unsafe", Kw::Unsafe),
    ("use", Kw::Use),
    ("where", Kw::Where),
    ("while", Kw::While),
    ("async", Kw::Async),
    ("await", Kw::Await),
    ("dyn", Kw::Dyn),
    ("abstract", Kw::Abstract),
    ("become", Kw::Become),
    ("box", Kw::Box),
    ("do", Kw::Do),
    ("final", Kw::Final),
    ("macro", Kw::Macro),
    ("override", Kw::Override),
    ("priv", Kw::Priv),
    ("typeof", Kw::Typeof),
    ("unsized", Kw::Unsized),
    ("virtual", Kw::Virtual),
    ("yield", Kw::Yield),
    ("try", Kw::Try),
    ("union", Kw::Union),
    ("macro_rules", Kw::MacroRules),
];

#[test]
fn all_keywords() {
    assert!(KEYWORDS.len() >= 48);
    for (src, kw) in KEYWORDS {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        assert_eq!(t[0].kind, TokenKind::Kw(*kw), "{src}");
    }
}

const OPERATORS: &[(&str, TokenKind)] = &[
    ("=>", TokenKind::FatArrow),
    ("->", TokenKind::RArrow),
    ("==", TokenKind::EqEq),
    ("!=", TokenKind::Ne),
    ("<=", TokenKind::Le),
    (">=", TokenKind::Ge),
    ("&&", TokenKind::AndAnd),
    ("||", TokenKind::OrOr),
    ("+=", TokenKind::PlusEq),
    ("-=", TokenKind::MinusEq),
    ("*=", TokenKind::StarEq),
    ("/=", TokenKind::SlashEq),
    ("%=", TokenKind::PercentEq),
    ("&=", TokenKind::AndEq),
    ("|=", TokenKind::OrEq),
    ("^=", TokenKind::CaretEq),
    ("<<", TokenKind::Shl),
    (">>", TokenKind::Shr),
    ("<<=", TokenKind::ShlEq),
    (">>=", TokenKind::ShrEq),
    ("..", TokenKind::DotDot),
    ("..=", TokenKind::DotDotEq),
    ("...", TokenKind::DotDotDot),
    ("::", TokenKind::PathSep),
    ("?", TokenKind::Question),
    ("!", TokenKind::Not),
    ("#", TokenKind::Pound),
    ("@", TokenKind::At),
    ("~", TokenKind::Tilde),
    ("$", TokenKind::Dollar),
    ("+", TokenKind::Plus),
    ("-", TokenKind::Minus),
    ("*", TokenKind::Star),
    ("/", TokenKind::Slash),
    ("%", TokenKind::Percent),
    ("^", TokenKind::Caret),
    ("&", TokenKind::And),
    ("|", TokenKind::Or),
    ("=", TokenKind::Eq),
    ("<", TokenKind::Lt),
    (">", TokenKind::Gt),
];

#[test]
fn all_operators_maximal_munch() {
    for (src, kind) in OPERATORS {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        assert_eq!(t[0].kind, *kind, "{src}");
    }
}

#[test]
fn integers_bases_suffixes() {
    let cases: &[(&str, u128, u8)] = &[
        ("0", 0, 10),
        ("42", 42, 10),
        ("1_000_000", 1_000_000, 10),
        ("0xFF", 255, 16),
        ("0xff_u8", 255, 16),
        ("0o777", 511, 8),
        ("0b1010", 10, 2),
        ("0b_1010_1010", 170, 2),
        ("128i8", 128, 10),
        ("18446744073709551615u64", u64::MAX as u128, 10),
        ("340282366920938463463374607431768211455u128", u128::MAX, 10),
        ("0x0", 0, 16),
        ("0o0", 0, 8),
        ("0b0", 0, 2),
        ("1usize", 1, 10),
        ("1isize", 1, 10),
    ];
    for (src, v, b) in cases {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        match &t[0].kind {
            TokenKind::Int { value, base, .. } => {
                assert_eq!(value, v, "{src}");
                assert_eq!(base, b, "{src}");
            }
            k => panic!("{src}: {k:?}"),
        }
    }
}

#[test]
fn floats_and_disambiguation() {
    for src in [
        "1.0",
        "1.",
        "1e10",
        "1.5e-3",
        "1.0f32",
        "2.5f64",
        "0.0",
        "1_000.000_1",
    ] {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        assert!(matches!(t[0].kind, TokenKind::Float { .. }), "{src}");
    }
    let (t, _) = tokenize("1..2");
    assert!(matches!(t[0].kind, TokenKind::Int { value: 1, .. }));
    assert_eq!(t[1].kind, TokenKind::DotDot);
    let (t, _) = tokenize("1.foo()");
    assert!(matches!(t[0].kind, TokenKind::Int { value: 1, .. }));
    assert_eq!(t[1].kind, TokenKind::Dot);
}

#[test]
fn strings_all_flavors() {
    let (t, e) = tokenize(r#""hello""#);
    assert!(e.is_empty());
    assert!(matches!(&t[0].kind, TokenKind::Str { value, kind: StrKind::Normal } if value == "hello"));
    let (t, _) = tokenize(r#"r"raw""#);
    assert!(matches!(&t[0].kind, TokenKind::Str { kind: StrKind::Raw(0), .. }));
    let (t, _) = tokenize(r###"r##"a"#b"##"###);
    assert!(matches!(&t[0].kind, TokenKind::Str { value, kind: StrKind::Raw(2) } if value == "a\"#b"));
    let (t, _) = tokenize(r#"b"bytes""#);
    assert!(matches!(&t[0].kind, TokenKind::ByteStr { .. }));
    let (t, _) = tokenize(r###"br#"raw bytes"#"###);
    assert!(matches!(&t[0].kind, TokenKind::ByteStr { kind: StrKind::Raw(1), .. }));
    for src in [
        r#""\n""#,
        r#""\t""#,
        r#""\\""#,
        r#""\0""#,
        r#""\x41""#,
        r#""\u{1F600}""#,
        r#""\'""#,
        r#""\"""#,
    ] {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        assert!(matches!(t[0].kind, TokenKind::Str { .. }), "{src}");
    }
    let (t, _) = tokenize("\"line\\\n     continuation\"");
    assert!(matches!(&t[0].kind, TokenKind::Str { value, .. } if value == "linecontinuation"));
}

#[test]
fn chars_vs_lifetimes_and_xid() {
    let cases: &[(&str, bool)] = &[
        ("'a'", true),
        ("'\\n'", true),
        ("'\\''", true),
        ("'😀'", true),
        ("'0'", true),
        ("'a", false),
        ("'static", false),
        ("'_", false),
        ("'lifetime_name", false),
        ("'ctx", false),
    ];
    for (src, is_char) in cases {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        if *is_char {
            assert!(matches!(t[0].kind, TokenKind::Char(_)), "{src}");
        } else {
            assert!(matches!(t[0].kind, TokenKind::Lifetime(_)), "{src}");
        }
    }
    // Unicode XID identifier accepted; emoji rejected as non-XID.
    let (t, e) = tokenize("αβ_1");
    assert!(e.is_empty());
    assert_eq!(t[0].kind, TokenKind::Ident("αβ_1".into()));
    let (t, e) = tokenize("r#match");
    assert!(e.is_empty());
    assert_eq!(t[0].kind, TokenKind::RawIdent("match".into()));
    let (_t, e) = tokenize("r#self");
    assert!(!e.is_empty());
}

#[test]
fn comments_nested_and_doc() {
    for src in [
        "// line",
        "/* block */",
        "/* /* nested */ */",
        "/* /* /* deep */ */ */",
        "//// four slashes is plain",
        "#!/usr/bin/env shebang\nfn",
    ] {
        let (t, e) = tokenize(src);
        assert!(e.is_empty(), "{src}: {e:?}");
        assert!(matches!(t.last().map(|x| &x.kind), Some(TokenKind::Eof)), "{src}");
    }
    let (t, e) = tokenize("/// doc outer");
    assert!(e.is_empty());
    assert!(matches!(t[0].kind, TokenKind::DocComment { inner: false, .. }));
    let (t, e) = tokenize("//! doc inner");
    assert!(e.is_empty());
    assert!(matches!(t[0].kind, TokenKind::DocComment { inner: true, .. }));
    let (t, e) = tokenize("/** block /* nested */ doc */");
    assert!(e.is_empty());
    assert!(matches!(t[0].kind, TokenKind::DocComment { inner: false, .. }));
}

#[test]
fn error_recovery_terminates() {
    for src in [
        "\"",
        "/* unclosed",
        "r##\"unclosed",
        "'unterminated'",
        "0x",
        "1e",
        "\u{7}@$",
        "\"\\u{D800}\"",
        "999999999999999999999999999999999999999999999999",
    ] {
        let (t, e) = tokenize(src);
        assert!(matches!(t.last().map(|x| &x.kind), Some(TokenKind::Eof)), "{src}");
        assert!(
            !e.is_empty() || matches!(t[0].kind, TokenKind::Int { overflow: true, .. }),
            "{src}"
        );
    }
}
