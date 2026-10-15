//! Comprehensive tests for probare-syntax (module M1).

use probare_core::Span;
use probare_syntax::*;

fn require_ok<T, E: std::fmt::Debug>(res: Result<T, E>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e:?}"),
    }
}

const CASE_001: &str = r#"fn add_guarded(a: u8, b: u8) -> u8
requires a <= 100;
requires b <= 100;
ensures result == a + b;
{
    return a + b;
}
"#;

const CASE_002: &str = r#"fn add_unguarded(a: u8, b: u8) -> u8 {
    return a + b;
}
"#;

const CASE_003: &str = r#"fn abs(x: i8) -> i8
ensures result >= 0;
{
    if x < 0 {
        return -x;
    }
    return x;
}
"#;

#[test]
fn test_conformance_cases_parse_successfully() {
    if let Err(e) = parse(CASE_001) {
        panic!("CASE_001 error: {:?}", e);
    }
    if let Err(e) = parse(CASE_002) {
        panic!("CASE_002 error: {:?}", e);
    }
    if let Err(e) = parse(CASE_003) {
        panic!("CASE_003 error: {:?}", e);
    }
}

#[test]
fn test_round_trip_parse_print_parse() {
    for case in [CASE_001, CASE_002, CASE_003] {
        let ast1 = parse(case).unwrap_or_else(|e| panic!("failed parse: {:?}", e));
        let printed = print_program(&ast1);
        let ast2 = parse(&printed)
            .unwrap_or_else(|e| panic!("failed re-parse: {:?}\nCode:\n{}", e, printed));
        // Strip spans or check structural equality across prints
        let printed2 = print_program(&ast2);
        assert_eq!(printed, printed2);
    }
}

#[test]
fn test_round_trip_complex_features() {
    let src = r#"fn complex_kernel(flag: bool, arr: [u32; 16], v: u64) -> u64
requires forall i in 0..16: arr[i] > 0u32;
requires exists j in 0..16: arr[j] == 100u32;
requires flag ==> v > 0;
ensures result >= old(v);
{
    let mut acc: u64 = 0;
    let mut idx: u32 = 0;
    while idx < 16u32
        invariant idx <= 16u32;
        invariant acc >= 0;
        decreases 16u32 - idx;
    {
        acc = acc + (arr[idx] as u64);
        idx = idx + 1u32;
    }
    assert acc >= 0;
    if flag {
        return acc + v;
    } else {
        return acc;
    }
}
"#;
    let ast1 = parse(src).unwrap_or_else(|e| panic!("failed parse: {:?}", e));
    let printed = print_program(&ast1);
    let ast2 = parse(&printed).unwrap_or_else(|e| panic!("failed re-parse: {:?}", e));
    assert_eq!(print_program(&ast2), printed);
}

#[test]
fn test_all_prefixes_never_panic() {
    for case in [CASE_001, CASE_002, CASE_003] {
        for prefix_len in 0..=case.len() {
            let prefix = &case[..prefix_len];
            let _ = parse(prefix);
        }
    }
}

#[test]
fn test_deterministic_pseudo_random_fuzz_never_panics() {
    // 64-bit Xorshift PRNG with fixed seed
    let mut state: u64 = 0xDEADBEEFCAFEBABE;
    let mut next_u64 = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    // Generate random byte buffers of varying lengths
    for _ in 0..10_000 {
        let len = (next_u64() % 128) as usize;
        let mut buf = Vec::with_capacity(len);
        for _ in 0..len {
            buf.push((next_u64() & 0xFF) as u8);
        }
        if let Ok(s) = std::str::from_utf8(&buf) {
            let _ = parse(s);
        }
    }

    // ASCII token soup fuzz
    let tokens = [
        "fn ",
        "x",
        "(",
        ")",
        "->",
        "u8",
        "{",
        "}",
        "let",
        "mut",
        ":",
        "=",
        ";",
        "return",
        "if",
        "else",
        "while",
        "invariant",
        "decreases",
        "assert",
        "requires",
        "ensures",
        "result",
        "old",
        "forall",
        "exists",
        "in",
        "..",
        "==>",
        "+",
        "-",
        "*",
        "/",
        "%",
        "&",
        "|",
        "^",
        "<<",
        ">>",
        "==",
        "!=",
        "<",
        "<=",
        ">",
        ">=",
        "&&",
        "||",
        "!",
        "~",
        "as",
        "true",
        "false",
        "0",
        "255",
        "0x1A",
        " ",
        "\n",
        "// comment\n",
    ];

    for _ in 0..5_000 {
        let count = (next_u64() % 20) as usize;
        let mut s = String::new();
        for _ in 0..count {
            let idx = (next_u64() as usize) % tokens.len();
            s.push_str(tokens[idx]);
        }
        let _ = parse(&s);
    }
}

#[test]
fn test_nesting_depth_limit_returns_too_deep() -> Result<(), String> {
    let handle1 = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            // Find the exact number of parens that hits the limit
            let mut limit = 128;
            while limit > 0 {
                let mut s = String::from("fn f() { let x: u8 = ");
                for _ in 0..limit {
                    s.push('(');
                }
                s.push('1');
                for _ in 0..limit {
                    s.push(')');
                }
                s.push_str("; }\n");
                let res = parse(&s);
                if res.is_ok() {
                    break;
                }
                limit -= 1;
            }
            assert!(limit > 0);

            // Now test limit+1 which should fail
            let mut s2 = String::from("fn f() { let x: u8 = ");
            for _ in 0..limit + 1 {
                s2.push('(');
            }
            s2.push('1');
            for _ in 0..limit + 1 {
                s2.push(')');
            }
            s2.push_str("; }\n");
            let res2 = parse(&s2);
            assert!(matches!(res2, Err(SyntaxError::TooDeep(_))));

            // Block depth test
            let mut s_block = String::from("fn f() {\n");
            for _ in 0..200 {
                s_block.push_str("if true {\n");
            }
            s_block.push_str("return;\n");
            for _ in 0..200 {
                s_block.push_str("}\n");
            }
            s_block.push_str("}\n");
            let res_block = parse(&s_block);
            assert!(matches!(res_block, Err(SyntaxError::TooDeep(_))));
        })
        .map_err(|e| e.to_string())?;
    handle1.join().map_err(|_| "Thread panicked".to_string())?;
    Ok(())
}
#[test]
fn test_hand_picked_errors_span_exactness() {
    struct ErrorCase {
        source: &'static str,
        expected_span: Span,
    }

    let cases = [
        // 1. Missing semicolon after return: "return 1\n}" -> points at '}'
        ErrorCase {
            source: "fn f() { return 1\n}",
            expected_span: Span::new(18, 19),
        },
        // 2. Missing type in let: "let x = 1;" -> points at '='
        ErrorCase {
            source: "fn f() { let x = 1; }",
            expected_span: Span::new(15, 16),
        },
        // 3. Invalid char: '@'
        ErrorCase {
            source: "fn f() { let @: u8 = 1; }",
            expected_span: Span::new(13, 14),
        },
        // 4. Missing param type colon: "fn f(x u8) {}" -> points at 'u8'
        ErrorCase {
            source: "fn f(x u8) {}",
            expected_span: Span::new(7, 9),
        },
        // 5. Non-associative chaining: "1 < 2 < 3" -> points at second '<'
        ErrorCase {
            source: "fn f() { let x: bool = 1 < 2 < 3; }",
            expected_span: Span::new(29, 30),
        },
        // 6. Zero-sized or invalid array: "[u8; 0]" -> points at '0'
        ErrorCase {
            source: "fn f(a: [u8; 0]) {}",
            expected_span: Span::new(13, 14),
        },
        // 7. Malformed hex literal: "0xG" -> points at '0x'
        ErrorCase {
            source: "fn f() { let x: u8 = 0xG; }",
            expected_span: Span::new(21, 23),
        },
        // 8. Missing closing brace: "fn f() {" -> points at EOF
        ErrorCase {
            source: "fn f() {",
            expected_span: Span::new(8, 8),
        },
        // 9. Unknown integer suffix: "123foo" -> points at '123foo'
        ErrorCase {
            source: "fn f() { let x: u8 = 123foo; }",
            expected_span: Span::new(21, 27),
        },
        // 10. Unexpected token in spec quantifier: "forall in 0..1: true" -> points at 'in'
        ErrorCase {
            source: "fn f()\nrequires forall in 0..1: true;\n{}",
            expected_span: Span::new(23, 25),
        },
    ];

    for (idx, c) in cases.iter().enumerate() {
        let res = parse(c.source);
        assert!(
            res.is_err(),
            "case {} should have failed: {}",
            idx + 1,
            c.source
        );
        let err = match res {
            Err(e) => e,
            Ok(_) => unreachable!(),
        };
        assert_eq!(
            err.span(),
            c.expected_span,
            "case {} failed span mismatch: expected {:?}, got {:?} (err={:?})",
            idx + 1,
            c.expected_span,
            err.span(),
            err
        );
    }
}

fn extract_expr(src: &str) -> Result<Expr, SyntaxError> {
    let p = parse(src)?;
    if let Stmt::Let { init, .. } = &p.fns[0].body[0].node {
        Ok(init.node.clone())
    } else {
        panic!("expected let statement")
    }
}

fn extract_spec(src: &str) -> Result<Spec, SyntaxError> {
    let p = parse(src)?;
    Ok(p.fns[0].requires[0].node.clone())
}

#[test]
fn test_precedence_and_associativity() {
    // a & b == c  =>  (a & b) == c
    let e1 = require_ok(extract_expr("fn f() { let x: bool = a & b == c; }"));
    assert!(matches!(
        e1,
        Expr::BinOp(BinOp::Eq, left, _) if matches!(left.node, Expr::BinOp(BinOp::BitAnd, _, _))
    ));

    // a && b || c  =>  (a && b) || c
    let e2 = require_ok(extract_expr("fn f() { let x: bool = a && b || c; }"));
    assert!(matches!(
        e2,
        Expr::BinOp(BinOp::Or, left, _) if matches!(left.node, Expr::BinOp(BinOp::And, _, _))
    ));

    // a << 1 + 2  =>  a << (1 + 2)
    let e3 = require_ok(extract_expr("fn f() { let x: bool = a << 1 + 2; }"));
    assert!(matches!(
        e3,
        Expr::BinOp(BinOp::Shl, _, right) if matches!(right.node, Expr::BinOp(BinOp::Add, _, _))
    ));

    // a < b < c  =>  SyntaxError
    let e4 = extract_expr("fn f() { let x: bool = a < b < c; }");
    assert!(e4.is_err());

    // x ==> y ==> z  =>  x ==> (y ==> z)
    let s1 = require_ok(extract_spec("fn f()\nrequires x ==> y ==> z;\n{}"));
    assert!(matches!(
        s1,
        Spec::Implies(_, right) if matches!(right.node, Spec::Implies(_, _))
    ));

    // forall i in 0..n: a[i] > 0 ==> b  =>  forall i in 0..n: (a[i] > 0 ==> b)
    let s2 = require_ok(extract_spec(
        "fn f()\nrequires forall i in 0..n: a[i] > 0 ==> b;\n{}",
    ));
    assert!(matches!(
        s2,
        Spec::ForAll { body, .. } if matches!(body.node, Spec::Implies(_, _))
    ));
}

#[test]
fn test_mut_parameter_is_rejected() {
    let res1 = parse("fn f(mut x: u8) -> u8 { return x; }");
    assert!(res1.is_err(), "mut parameter must be rejected by parser");
    let err = match res1 {
        Err(e) => e,
        Ok(_) => panic!("mut parameter must be rejected by parser"),
    };
    assert!(
        format!("{err:?}").contains("UnexpectedToken") || format!("{err:?}").contains("Mut"),
        "error should indicate unexpected Mut token: {err:?}"
    );

    let res2 = parse("fn g(a: u8, mut b: u8) -> u8 { return a + b; }");
    assert!(
        res2.is_err(),
        "mut parameter must be rejected on second argument"
    );
}
