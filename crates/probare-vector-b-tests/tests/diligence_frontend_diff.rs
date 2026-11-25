//! Diligence Gate 5/5: Live External Compiler Differential Conformance.
//!
//! 1. C11 Semantic Execution Differential Test vs `clang`:
//!    Compiles 25 diverse C11 programs through BOTH `probare_c_frontend::compile_c_to_llvm_ir`
//!    (linking our emitted `.ll` via `clang`) AND `clang` directly from `.c`, executes both
//!    native x86-64 binaries on the host CPU, and asserts 25/25 bit-exact 32-bit return parity.
//! 2. Rust 2021 Frontend Differential Test vs live `rustc`:
//!    Runs 12 valid `no_std`-style Rust 2021 programs and 8 ill-typed / borrow-error / syntax-error
//!    Rust programs through BOTH `probare_rust_frontend::check_rust_source` AND real `rustc`,
//!    asserting 20/20 accept/reject consensus.

use std::process::Command;

use probare_c_frontend::{compile_c_to_llvm_ir, PreprocConfig};
use probare_rust_frontend::check_rust_source;

const C11_DIFFERENTIAL_SUITE: &[(&str, &str)] = &[
    (
        "01_arith_signed_unsigned",
        "int entry(void) {\n\
           int a = 1234, b = -567;\n\
           unsigned int u = 40000u, v = 137u;\n\
           return (a + b) * 3 - (a / 7) + (int)((u / v) + (u % v));\n\
         }\n",
    ),
    (
        "02_bitwise_and_shifts",
        "int entry(void) {\n\
           unsigned int x = 0x12345678u, y = 0x9abcdef0u;\n\
           unsigned int r = ((x & y) ^ ((x | y) >> 4)) + ((x << 3) & 0xffffu);\n\
           return (int)(r ^ (~y & 0xffu));\n\
         }\n",
    ),
    (
        "03_precedence_assoc",
        "int entry(void) {\n\
           int a = 10, b = 20, c = 3, d = 4;\n\
           return a + b * c - d / 2 + (a - b) * (c + d);\n\
         }\n",
    ),
    (
        "04_short_circuit_and_or",
        "int entry(void) {\n\
           int x = 0, y = 5, hits = 0;\n\
           if (x != 0 && (10 / x) > 1) { hits += 100; }\n\
           if (y == 5 || (10 / x) > 1) { hits += 7; }\n\
           if (y != 0 && (20 / y) == 4) { hits += 13; }\n\
           return hits;\n\
         }\n",
    ),
    (
        "05_nested_ternary",
        "int entry(void) {\n\
           int sum = 0;\n\
           for (int i = -3; i <= 5; i++) {\n\
             sum += (i < 0) ? -i * 2 : ((i % 2 == 0) ? i * 3 : i + 10);\n\
           }\n\
           return sum;\n\
         }\n",
    ),
    (
        "06_if_else_ladder",
        "int classify(int x) {\n\
           if (x < 0) return -10;\n\
           else if (x == 0) return 1;\n\
           else if (x < 10) return x * x;\n\
           else if (x < 50) return x + 100;\n\
           else return 999;\n\
         }\n\
         int entry(void) {\n\
           return classify(-4) + classify(0) + classify(7) + classify(25) + classify(80);\n\
         }\n",
    ),
    (
        "07_while_gauss_factorial",
        "int entry(void) {\n\
           int i = 1, sum = 0, fact = 1;\n\
           while (i <= 10) {\n\
             sum += i;\n\
             if (i <= 7) fact *= i;\n\
             i = i + 1;\n\
           }\n\
           return sum + fact;\n\
         }\n",
    ),
    (
        "08_for_break_continue",
        "int entry(void) {\n\
           int acc = 0;\n\
           for (int i = 0; i < 40; i++) {\n\
             if (i % 3 == 0) continue;\n\
             if (i == 29) break;\n\
             acc += i * 2;\n\
           }\n\
           return acc;\n\
         }\n",
    ),
    (
        "09_do_while_once",
        "int entry(void) {\n\
           int x = 100, count = 0;\n\
           do { count += 1; x += 5; } while (x < 50);\n\
           int y = 0;\n\
           do { y += count; count += 2; } while (count < 10);\n\
           return x + y;\n\
         }\n",
    ),
    (
        "10_switch_fallthrough",
        "int dispatch(int k) {\n\
           int r = 0;\n\
           switch (k) {\n\
             case 1: r += 10;\n\
             case 2: r += 20; break;\n\
             case 3: r = 77; break;\n\
             default: r = -5; break;\n\
           }\n\
           return r;\n\
         }\n\
         int entry(void) {\n\
           return dispatch(1) + dispatch(2) + dispatch(3) + dispatch(9);\n\
         }\n",
    ),
    (
        "11_local_array_sum",
        "int entry(void) {\n\
           int a[8];\n\
           for (int i = 0; i < 8; i++) a[i] = i * i + 3;\n\
           int total = 0;\n\
           for (int i = 0; i < 8; i++) total += a[i] * (i + 1);\n\
           return total;\n\
         }\n",
    ),
    (
        "12_multi_arg_functions",
        "int mix4(int a, int b, int c, int d) {\n\
           return (a * 3 + b * 5) ^ (c * 7 - d);\n\
         }\n\
         int entry(void) {\n\
           return mix4(11, 22, 33, 44) + mix4(-7, 13, 29, -5);\n\
         }\n",
    ),
    (
        "13_recursion_fib_gcd",
        "int fib(int n) {\n\
           if (n <= 1) return n;\n\
           return fib(n - 1) + fib(n - 2);\n\
         }\n\
         int gcd(int a, int b) {\n\
           if (b == 0) return a;\n\
           return gcd(b, a % b);\n\
         }\n\
         int entry(void) {\n\
           return fib(11) * 100 + gcd(1071, 462);\n\
         }\n",
    ),
    (
        "14_helper_chain",
        "int sq(int x) { return x * x; }\n\
         int hypot2(int a, int b) { return sq(a) + sq(b); }\n\
         int entry(void) { return hypot2(3, 4) + hypot2(5, 12) + hypot2(8, 15); }\n",
    ),
    (
        "15_pointer_mutation",
        "void swap_and_add(int *p, int *q, int delta) {\n\
           int tmp = *p;\n\
           *p = *q + delta;\n\
           *q = tmp - delta;\n\
         }\n\
         int entry(void) {\n\
           int a = 42, b = 17;\n\
           swap_and_add(&a, &b, 5);\n\
           return a * 10 + b;\n\
         }\n",
    ),
    (
        "16_pointer_arith_array",
        "int entry(void) {\n\
           int arr[6];\n\
           for (int i = 0; i < 6; i++) arr[i] = (i + 1) * 11;\n\
           int *p = &arr[0];\n\
           int s = 0;\n\
           for (int i = 0; i < 6; i++) s += *(p + i);\n\
           return s;\n\
         }\n",
    ),
    (
        "17_struct_fields",
        "struct Pair { int x; int y; int z; };\n\
         int entry(void) {\n\
           struct Pair p;\n\
           p.x = 19; p.y = -7; p.z = p.x * p.y;\n\
           return p.x + p.y * 2 + p.z;\n\
         }\n",
    ),
    (
        "18_struct_pointer_arrow",
        "struct Acc { int sum; int count; };\n\
         void acc_push(struct Acc *a, int v) {\n\
           a->sum += v;\n\
           a->count += 1;\n\
         }\n\
         int entry(void) {\n\
           struct Acc a;\n\
           a.sum = 0; a.count = 0;\n\
           acc_push(&a, 14); acc_push(&a, 28); acc_push(&a, -6);\n\
           return a.sum * 10 + a.count;\n\
         }\n",
    ),
    (
        "19_enum_dispatch",
        "enum State { ST_INIT = 1, ST_RUN = 4, ST_DONE = 9 };\n\
         int entry(void) {\n\
           enum State s = ST_INIT;\n\
           int v = (int)s;\n\
           s = ST_RUN; v += (int)s * 2;\n\
           s = ST_DONE; v += (int)s * 3;\n\
           return v;\n\
         }\n",
    ),
    (
        "20_preprocessor_macros",
        "#define SCALE 7\n\
         #define FMA(a, b, c) (((a) * (b)) + (c))\n\
         #define USE_BONUS 1\n\
         int entry(void) {\n\
           int r = FMA(SCALE, 6, 5);\n\
         #if USE_BONUS\n\
           r += 100;\n\
         #else\n\
           r -= 100;\n\
         #endif\n\
           return r;\n\
         }\n",
    ),
    (
        "21_compound_assign",
        "int entry(void) {\n\
           unsigned int x = 15u;\n\
           x += 25u; x -= 7u; x *= 3u; x ^= 0x5au; x |= 0x101u; x &= 0xfffu; x <<= 2; x >>= 1;\n\
           return (int)x;\n\
         }\n",
    ),
    (
        "22_pre_post_inc_dec",
        "int entry(void) {\n\
           int a = 5;\n\
           int r1 = a++;\n\
           int r2 = ++a;\n\
           int r3 = a--;\n\
           int r4 = --a;\n\
           return r1 * 1000 + r2 * 100 + r3 * 10 + r4 + a;\n\
         }\n",
    ),
    (
        "23_integer_truncation_casts",
        "int entry(void) {\n\
           unsigned int big = 0x12345678u;\n\
           unsigned char b = (unsigned char)big;\n\
           short s = (short)0xfffe;\n\
           return (int)b + (int)s * 10;\n\
         }\n",
    ),
    (
        "24_bubble_sort_6",
        "int entry(void) {\n\
           int a[6];\n\
           a[0] = 42; a[1] = 7; a[2] = 99; a[3] = 3; a[4] = 18; a[5] = 11;\n\
           for (int i = 0; i < 6; i++) {\n\
             for (int j = 0; j < 5 - i; j++) {\n\
               if (a[j] > a[j + 1]) {\n\
                 int t = a[j]; a[j] = a[j + 1]; a[j + 1] = t;\n\
               }\n\
             }\n\
           }\n\
           int hash = 0;\n\
           for (int i = 0; i < 6; i++) hash = hash * 31 + a[i];\n\
           return hash;\n\
         }\n",
    ),
    (
        "25_popcount_and_fnv1a",
        "unsigned int popcnt(unsigned int x) {\n\
           unsigned int c = 0u;\n\
           while (x != 0u) { c += (x & 1u); x >>= 1; }\n\
           return c;\n\
         }\n\
         int entry(void) {\n\
           unsigned int h = 2166136261u;\n\
           for (unsigned int i = 1u; i <= 12u; i++) {\n\
             h ^= (i * 17u + popcnt(i * 37u));\n\
             h *= 16777619u;\n\
           }\n\
           return (int)(h & 0x7fffffffu);\n\
         }\n",
    ),
];

#[test]
fn c11_native_execution_differential_parity_vs_clang() {
    let tmp_dir = std::env::temp_dir().join(format!("probare_c_diff_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    let driver_c = "#include <stdio.h>\nextern int entry(void);\nint main(void) { printf(\"%d\\n\", entry()); return 0; }\n";
    let driver_path = tmp_dir.join("driver.c");
    std::fs::write(&driver_path, driver_c).expect("write driver.c");

    let cfg = PreprocConfig::linux_x86_64();
    let mut passed = 0usize;

    for (name, src) in C11_DIFFERENTIAL_SUITE {
        let lowered = compile_c_to_llvm_ir(src, &format!("{name}.c"), &cfg)
            .unwrap_or_else(|e| panic!("probare-c-frontend failed on {name}: {e}"));

        let ll_path = tmp_dir.join(format!("{name}.ll"));
        let c_path = tmp_dir.join(format!("{name}.c"));
        let our_bin = tmp_dir.join(format!("{name}_ours"));
        let ref_bin = tmp_dir.join(format!("{name}_clang"));

        std::fs::write(&ll_path, &lowered.llvm_ir).expect("write .ll");
        std::fs::write(&c_path, src).expect("write .c");

        let cc_ours = Command::new("/usr/bin/clang")
            .args([
                "-Wno-override-module",
                ll_path.to_str().unwrap(),
                driver_path.to_str().unwrap(),
                "-o",
                our_bin.to_str().unwrap(),
            ])
            .output()
            .expect("compile our .ll via clang");
        assert!(
            cc_ours.status.success(),
            "clang failed to compile our LLVM IR for {name}:\nstderr: {}\nIR:\n{}",
            String::from_utf8_lossy(&cc_ours.stderr),
            lowered.llvm_ir
        );

        let cc_ref = Command::new("/usr/bin/clang")
            .args([
                c_path.to_str().unwrap(),
                driver_path.to_str().unwrap(),
                "-o",
                ref_bin.to_str().unwrap(),
            ])
            .output()
            .expect("compile ref .c via clang");
        assert!(
            cc_ref.status.success(),
            "clang failed on ref {name}:\n{}",
            String::from_utf8_lossy(&cc_ref.stderr)
        );

        let out_ours = Command::new(&our_bin).output().expect("run our binary");
        let out_ref = Command::new(&ref_bin).output().expect("run clang binary");
        assert!(out_ours.status.success(), "{name}: our binary crashed");
        assert!(out_ref.status.success(), "{name}: clang binary crashed");

        let s_ours = String::from_utf8_lossy(&out_ours.stdout).trim().to_string();
        let s_ref = String::from_utf8_lossy(&out_ref.stdout).trim().to_string();
        if s_ours != s_ref {
            eprintln!("=== DIVERGENCE ON {} ===\nOUR LLVM IR:\n{}\n", name, lowered.llvm_ir);
        }
        assert_eq!(
            s_ours, s_ref,
            "SEMANTIC DIVERGENCE on {name}: probare-c-frontend={s_ours} vs clang={s_ref}"
        );
        passed += 1;
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(passed, C11_DIFFERENTIAL_SUITE.len());
    eprintln!(
        "[DILIGENCE 5/5] C11 native execution differential parity vs clang: {passed}/{passed} (100.0% bit-exact)"
    );
}

fn find_rustc() -> String {
    for c in ["/home/charles/.cargo/bin/rustc", "/usr/bin/rustc", "rustc"] {
        if std::path::Path::new(c).is_file() {
            return c.to_string();
        }
    }
    "rustc".to_string()
}

fn rustc_accepts(rustc: &str, tmp_dir: &std::path::Path, name: &str, src: &str) -> bool {
    let rs_path = tmp_dir.join(format!("{name}.rs"));
    let rmeta_path = tmp_dir.join(format!("lib{name}.rmeta"));
    std::fs::write(&rs_path, src).expect("write rust snippet");
    let out = Command::new(rustc)
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--emit=metadata",
            "-o",
            rmeta_path.to_str().unwrap(),
            rs_path.to_str().unwrap(),
        ])
        .output()
        .expect("invoke rustc");
    out.status.success()
}

#[test]
fn rust_2021_differential_accept_reject_vs_live_rustc() {
    let rustc = find_rustc();
    let tmp_dir = std::env::temp_dir().join(format!("probare_rust_diff_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    let valid_cases: &[(&str, &str)] = &[
        ("ok_01_add", "pub fn add(a: i32, b: i32) -> i32 { a + b }"),
        ("ok_02_u64_ops", "pub fn mix(a: u64, b: u64) -> u64 { (a ^ b) + (a & b) }"),
        ("ok_03_bool_if", "pub fn max2(a: i32, b: i32) -> i32 { if a > b { a } else { b } }"),
        ("ok_04_while", "pub fn sum_to(n: i32) -> i32 { let mut i: i32 = 0; let mut s: i32 = 0; while i < n { s = s + i; i = i + 1; } s }"),
        ("ok_05_struct", "pub struct Pt { pub x: i32, pub y: i32 }\npub fn manhattan(p: Pt) -> i32 { p.x + p.y }"),
        ("ok_06_enum_match", "pub enum Dir { North, South }\npub fn delta(d: Dir) -> i32 { match d { Dir::North => 1, Dir::South => -1 } }"),
        ("ok_07_generic_id", "pub fn id<T>(x: T) -> T { x }\npub fn use_id(v: i32) -> i32 { id(v) }"),
        ("ok_08_refs", "pub fn read_ref(x: &i32) -> i32 { *x }"),
        ("ok_09_mut_ref", "pub fn inc(x: &mut i32) { *x = *x + 1; }"),
        ("ok_10_tuple", "pub fn pair_sum(t: (i32, i32)) -> i32 { t.0 + t.1 }"),
        ("ok_11_const_fn", "pub const LIMIT: u32 = 64;\npub fn bounded(x: u32) -> bool { x < LIMIT }"),
        ("ok_12_unsafe_ptr", "pub fn deref_raw(p: *const i32) -> i32 { unsafe { *p } }"),
    ];

    let invalid_cases: &[(&str, &str)] = &[
        ("err_01_type_mismatch", "pub fn bad(a: i32, b: bool) -> i32 { a + b }"),
        ("err_02_ret_mismatch", "pub fn bad_ret() -> i32 { true }"),
        ("err_03_unknown_ident", "pub fn bad_id() -> i32 { nonexistent_var }"),
        ("err_04_if_branch_mismatch", "pub fn bad_if(c: bool) -> i32 { if c { 1i32 } else { false } }"),
        ("err_05_use_after_move", "pub struct NonCopy { pub v: i32 }\npub fn consume(_x: NonCopy) {}\npub fn bad_move(a: NonCopy) { consume(a); consume(a); }"),
        ("err_06_double_mut_borrow", "pub fn bad_borrow(x: &mut i32) { let a = &mut *x; let b = &mut *x; *a = 1; *b = 2; }"),
        ("err_07_syntax_unclosed", "pub fn broken(a: i32 -> i32 { a }"),
        ("err_08_arity_mismatch", "pub fn f(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { f(1) }"),
    ];

    let mut agree = 0usize;
    let total = valid_cases.len() + invalid_cases.len();

    for (name, src) in valid_cases {
        let rustc_ok = rustc_accepts(&rustc, &tmp_dir, name, src);
        let ours_res = check_rust_source(src);
        assert!(rustc_ok, "valid test case {name} was rejected by rustc!");
        assert!(
            ours_res.is_ok(),
            "probare-rust-frontend rejected valid Rust case {name}: {:?}",
            ours_res.err()
        );
        agree += 1;
    }

    for (name, src) in invalid_cases {
        let rustc_ok = rustc_accepts(&rustc, &tmp_dir, name, src);
        let ours_res = check_rust_source(src);
        assert!(!rustc_ok, "invalid test case {name} was unexpectedly accepted by rustc!");
        assert!(
            ours_res.is_err(),
            "probare-rust-frontend accepted invalid Rust case {name} that rustc rejected!"
        );
        agree += 1;
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(agree, total);
    eprintln!(
        "[DILIGENCE 5/5] Rust 2021 differential accept/reject parity vs live rustc: {agree}/{total} (12 valid accepted, 8 ill-typed/borrow-error rejected)"
    );
}
