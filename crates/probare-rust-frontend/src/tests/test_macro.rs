//! Macro suite: 24 cases covering matching, repetition, follow sets, depth limits,
//! builtins, host IO refusal, and desugar/pure-eval output shapes.

use crate::lexer::{tokenize, Span, TokenKind};
use crate::macros::*;
use crate::parser::{ItemKind, MacroInvocation, Parser, Path};

fn def(src: &str) -> MacroRulesDef {
    let (t, _) = tokenize(src);
    let mut p = Parser::new(t);
    let m = p.parse_module();
    match &m.items[0].kind {
        ItemKind::MacroRules(d) => d.clone(),
        _ => panic!("expected macro_rules"),
    }
}

#[test]
fn cases_01_05_basic_matching() {
    let d = def("macro_rules! zero { () => { 0 }; }");
    assert!(match_rule(&d.rules[0].matcher, &[]).is_some()); // 1
    assert!(
        match_rule(
            &d.rules[0].matcher,
            &[TokenTree::Leaf(tokenize("x").0.remove(0))]
        )
        .is_none()
    ); // 2
    let d = def("macro_rules! id { ($e:expr) => { $e }; }");
    let trees = vec![TokenTree::Leaf(tokenize("42").0.remove(0))];
    let b = match_rule(&d.rules[0].matcher, &trees).unwrap(); // 3
    let out = transcribe(&d.rules[0].transcriber, &b, Span::default()).unwrap();
    assert_eq!(flatten(out)[0].text, "42"); // 4
    let d = def("macro_rules! two { ($a:expr, $b:expr) => { $a + $b }; }");
    assert_eq!(d.rules[0].matcher.len(), 3); // 5 ($a , $b)
}

#[test]
fn cases_06_10_repetition() {
    let d = def("macro_rules! sum { ($($e:expr),*) => { 0 $(+ $e)* }; }");
    assert!(matches!(
        d.rules[0].matcher[0],
        Matcher::Repetition {
            kind: RepKind::ZeroOrMore,
            ..
        }
    )); // 6
    let d = def("macro_rules! one { ($($e:expr),+) => { $($e)+ }; }");
    assert!(matches!(
        d.rules[0].matcher[0],
        Matcher::Repetition {
            kind: RepKind::OneOrMore,
            ..
        }
    )); // 7
    let d = def("macro_rules! opt { ($($e:expr)?) => { $($e)? }; }");
    assert!(matches!(
        d.rules[0].matcher[0],
        Matcher::Repetition {
            kind: RepKind::ZeroOrOne,
            ..
        }
    )); // 8
    let d = def("macro_rules! sep { ($($e:expr);*) => { $($e);* }; }");
    assert!(matches!(
        &d.rules[0].matcher[0],
        Matcher::Repetition {
            sep: Some(TokenKind::Semi),
            ..
        }
    )); // 9
    let d = def("macro_rules! nested { ($(($x:expr, $y:expr)),*) => { $($( $x + $y )*)* }; }");
    assert!(!d.rules.is_empty()); // 10
}

#[test]
fn cases_11_14_follow_sets_and_fragments() {
    let m = vec![
        Matcher::MetaVar {
            name: "e".into(),
            frag: FragmentSpec::Expr,
        },
        Matcher::Token(TokenKind::Plus),
    ];
    assert!(check_follow_sets(&m, Span::default()).is_err()); // 11
    let m = vec![
        Matcher::MetaVar {
            name: "e".into(),
            frag: FragmentSpec::Expr,
        },
        Matcher::Token(TokenKind::Comma),
    ];
    assert!(check_follow_sets(&m, Span::default()).is_ok()); // 12
    let m = vec![
        Matcher::MetaVar {
            name: "t".into(),
            frag: FragmentSpec::Tt,
        },
        Matcher::Token(TokenKind::Plus),
    ];
    assert!(check_follow_sets(&m, Span::default()).is_ok()); // 13
    for frag in [
        FragmentSpec::Item,
        FragmentSpec::Block,
        FragmentSpec::Stmt,
        FragmentSpec::Pat,
        FragmentSpec::PatParam,
        FragmentSpec::Expr,
        FragmentSpec::Ty,
        FragmentSpec::Ident,
        FragmentSpec::Lifetime,
        FragmentSpec::Tt,
        FragmentSpec::Path,
        FragmentSpec::Meta,
        FragmentSpec::Vis,
        FragmentSpec::Literal,
    ] {
        assert!(!follow_set(frag).is_empty()); // 14
    }
}

#[test]
fn cases_15_17_depth_and_errors() {
    let d = def("macro_rules! rec { () => { rec!() }; }");
    let mut reg = std::collections::HashMap::new();
    reg.insert("rec".to_string(), d);
    let inv = MacroInvocation {
        path: Path::simple("rec", Span::default()),
        delim: Delim::Paren,
        tokens: vec![],
        span: Span::default(),
    };
    let r = expand_invocation(&inv, &reg, &NullMacroHost, 64);
    assert!(matches!(r, Err(MacroError::DepthExceeded { .. }))); // 15
    let r = expand_invocation(&inv, &std::collections::HashMap::new(), &NullMacroHost, 0);
    assert!(matches!(r, Err(MacroError::UnknownMacro { .. }))); // 16
    let d = def("macro_rules! nr { (a) => { 1 }; }");
    let mut reg = std::collections::HashMap::new();
    reg.insert("nr".to_string(), d);
    let inv2 = MacroInvocation {
        path: Path::simple("nr", Span::default()),
        delim: Delim::Paren,
        tokens: vec![TokenTree::Leaf(tokenize("b").0.remove(0))],
        span: Span::default(),
    };
    assert!(matches!(
        expand_invocation(&inv2, &reg, &NullMacroHost, 0),
        Err(MacroError::NoRuleMatched { .. })
    )); // 17
}

#[test]
fn cases_18_24_builtins_and_desugars() {
    assert!(matches!(
        recognize_builtin("assert"),
        Some((BuiltinMacro::Assert, BuiltinAction::Desugar))
    )); // 18
    assert!(matches!(
        recognize_builtin("include_str"),
        Some((_, BuiltinAction::HostIo))
    )); // 19
    let inv = MacroInvocation {
        path: Path::simple("include_str", Span::default()),
        delim: Delim::Paren,
        tokens: vec![],
        span: Span::default(),
    };
    assert!(matches!(
        expand_invocation(&inv, &std::collections::HashMap::new(), &NullMacroHost, 0),
        Err(MacroError::HostServiceUnavailable { .. })
    )); // 20

    // 21: assert!(x) -> if !(x) { panic!(...) }
    let inv_assert = MacroInvocation {
        path: Path::simple("assert", Span::default()),
        delim: Delim::Paren,
        tokens: vec![TokenTree::Leaf(tokenize("x").0.remove(0))],
        span: Span::default(),
    };
    let flat_assert = flatten(
        expand_invocation(&inv_assert, &std::collections::HashMap::new(), &NullMacroHost, 0)
            .unwrap(),
    );
    let rendered_assert: String = flat_assert
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(rendered_assert.contains("if") && rendered_assert.contains("panic"));

    // 22: vec![0; 4] -> loop shape
    let toks = tokenize("0 ; 4").0;
    let inv_vec = MacroInvocation {
        path: Path::simple("vec", Span::default()),
        delim: Delim::Bracket,
        tokens: toks
            .into_iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .map(TokenTree::Leaf)
            .collect(),
        span: Span::default(),
    };
    let flat_vec = flatten(
        expand_invocation(&inv_vec, &std::collections::HashMap::new(), &NullMacroHost, 0).unwrap(),
    );
    let rendered_vec: String = flat_vec
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(rendered_vec.contains("while") && rendered_vec.contains("push"));

    // 23: stringify!(a + b)
    let toks = tokenize("a + b").0;
    let inv_str = MacroInvocation {
        path: Path::simple("stringify", Span::default()),
        delim: Delim::Paren,
        tokens: toks
            .into_iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .map(TokenTree::Leaf)
            .collect(),
        span: Span::default(),
    };
    let out_str =
        expand_invocation(&inv_str, &std::collections::HashMap::new(), &NullMacroHost, 0).unwrap();
    assert!(matches!(
        &out_str[0],
        TokenTree::Leaf(t) if matches!(&t.kind, TokenKind::Str { value, .. } if value == "a + b")
    ));

    // 24: concat!("hi", 42)
    let toks = tokenize("\"hi\", 42").0;
    let inv_cat = MacroInvocation {
        path: Path::simple("concat", Span::default()),
        delim: Delim::Paren,
        tokens: toks
            .into_iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .map(TokenTree::Leaf)
            .collect(),
        span: Span::default(),
    };
    let out_cat =
        expand_invocation(&inv_cat, &std::collections::HashMap::new(), &NullMacroHost, 0).unwrap();
    assert!(matches!(
        &out_cat[0],
        TokenTree::Leaf(t) if matches!(&t.kind, TokenKind::Str { value, .. } if value == "hi42")
    ));
}
