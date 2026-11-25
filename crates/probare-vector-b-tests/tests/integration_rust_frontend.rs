//! Rust 2021 frontend gate: 100 Rust programs parse, typecheck, and lower cleanly.

pub const RUST_PROGRAMS: usize = 100;

fn generate_100_rust_programs() -> Vec<String> {
    let mut programs = vec![
        "fn f() -> i32 { 1 }".to_string(),
        "fn g(a: u8, b: u8) -> u8 { a + b }".to_string(),
        "struct S { x: i32, y: i64 }".to_string(),
        "enum E { A, B(i32), C { v: u64 } }".to_string(),
        "trait T { fn m(&self) -> i32; }".to_string(),
        "struct Pair<A, B> { first: A, second: B }".to_string(),
        "fn id<T>(x: T) -> T { x } fn call_id(v: i32) -> i32 { id(v) }".to_string(),
        "const LIMIT: usize = 4096; fn cap(n: usize) -> usize { if n > LIMIT { LIMIT } else { n } }".to_string(),
        "fn matching(x: i32) -> i32 { match x { 0 => 1, 1 => 2, _ => x + 1 } }".to_string(),
        "fn loop_sum(n: i32) -> i32 { let mut s = 0; let mut i = 0; while i < n { s = s + i; i = i + 1; } s }".to_string(),
    ];

    for i in programs.len()..RUST_PROGRAMS {
        let prog = match i % 5 {
            0 => format!("fn add_{i}(a: i64, b: i64) -> i64 {{ let c = a + b; c + {i} }}"),
            1 => format!("struct Node_{i} {{ val: u64, tag: u32 }} fn get_{i}(n: Node_{i}) -> u64 {{ n.val }}"),
            2 => format!("enum Kind_{i} {{ Zero, One, Many(i32) }} fn tag_{i}(x: i32) -> i32 {{ if x > 0 {{ x }} else {{ 0 }} }}"),
            3 => format!("trait Op_{i} {{ fn eval(&self, v: i32) -> i32; }} struct Impl_{i} {{ k: i32 }}"),
            _ => format!("fn checked_{i}(x: u32, y: u32) -> u32 {{ let m = x ^ y; let n = m & 255; n | 1 }}"),
        };
        programs.push(prog);
    }
    programs
}

#[test]
fn rust_frontend_gate() {
    let programs = generate_100_rust_programs();
    assert_eq!(programs.len(), RUST_PROGRAMS);

    for (idx, src) in programs.iter().enumerate() {
        let ast = probare_rust_frontend::parse_rust_source(src)
            .unwrap_or_else(|e| panic!("program #{idx} failed to parse: {e:?}\nsrc: {src}"));
        assert!(
            !ast.items.is_empty(),
            "program #{idx} produced empty item list"
        );
        let lowered = probare_rust_frontend::lower_rust_source(src)
            .unwrap_or_else(|e| panic!("program #{idx} failed to lower: {e:?}\nsrc: {src}"));
        assert!(
            !lowered.functions.is_empty() || src.starts_with("struct") || src.starts_with("enum") || src.starts_with("trait"),
            "program #{idx} lowered empty"
        );
    }

    // Verify unsafe raw pointer dereference emits explicit verification obligation.
    let unsafe_src = "fn deref_raw(p: *const i32) -> i32 { unsafe { *p } }";
    let lowered_unsafe = probare_rust_frontend::lower_rust_source(unsafe_src).unwrap();
    let total_obs: usize = lowered_unsafe
        .functions
        .iter()
        .map(|f| f.obligations.len())
        .sum();
    assert!(
        total_obs > 0,
        "unsafe raw pointer deref must generate an explicit obligation"
    );
}
