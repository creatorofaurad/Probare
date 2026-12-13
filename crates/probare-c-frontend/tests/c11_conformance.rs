//! C11/C17, GNU/Clang, and Linux kernel frontend conformance tests.

use probare_c_frontend::{
    compile_c_to_llvm_ir, lookup_builtin_header, parse_c_source, ExternalDecl, Keyword, PragmaKind,
    PreprocConfig, STANDARD_C11_HEADERS,
};

#[test]
fn test_all_121_keywords_and_24_standard_headers_present() {
    assert_eq!(Keyword::ALL.len(), 121);
    for &hdr in STANDARD_C11_HEADERS {
        assert!(
            lookup_builtin_header(hdr).is_some(),
            "missing built-in C11 standard header: {hdr}"
        );
    }
}

#[test]
fn test_c11_generic_attributes_asm_kernel_macros_and_pragma_preservation() {
    let src = r#"
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <limits.h>

#pragma pack(push, 1)
struct __attribute__((packed)) packet_hdr {
    uint16_t len;
    uint32_t seq;
};
#pragma pack(pop)

_Static_assert(sizeof(uint64_t) == 8, "64-bit invariant");

#define LOG(fmt, ...) ((void)0)

struct dev_ctx {
    void __iomem *mmio_base;
    void __user *user_buf;
    int count;
};

static inline __attribute__((always_inline)) int
kernel_probe(struct dev_ctx *ctx, int __force flags) {
    #pragma unroll 4
    for (int i = 0; i < 4; i++) {
        if (likely(flags > 0)) {
            ctx->count += _Generic((i), int: 1, long: 2, default: 0);
        }
    }
    __asm__ __volatile__("mfence" : : : "memory");
    size_t fsz = sizeof_field(struct dev_ctx, mmio_base);
    int *cnt_ptr = &ctx->count;
    struct dev_ctx *recovered = container_of(cnt_ptr, struct dev_ctx, count);
    LOG("probe %zu", fsz);
    return recovered->count + (int)fsz;
}
"#;

    let mut cfg = PreprocConfig::linux_x86_64();
    cfg.enable_kernel_macros = true;

    let tu = match parse_c_source(src, "kernel_probe.c", &cfg) {
        Ok(t) => t,
        Err(e) => panic!("kernel C11 parse failed: {e}"),
    };

    // Confirm #pragma directives were preserved in the AST rather than silently dropped!
    let top_pragmas: Vec<&PragmaKind> = tu
        .items
        .iter()
        .filter_map(|it| match it {
            ExternalDecl::Pragma(p) => Some(&p.kind),
            _ => None,
        })
        .collect();
    assert_eq!(
        top_pragmas,
        vec![&PragmaKind::PackPush(Some(1)), &PragmaKind::PackPop]
    );

    let lowered = match compile_c_to_llvm_ir(src, "kernel_probe.c", &cfg) {
        Ok(l) => l,
        Err(e) => panic!("lowering failed: {e}"),
    };
    assert!(lowered.metrics.functions.contains_key("kernel_probe"));
    assert!(lowered.llvm_ir.contains("!probare.pragmas"));
    assert!(lowered.llvm_ir.contains("pack(push, 1)"));
    assert!(lowered.llvm_ir.contains("unroll 4"));
}

#[test]
fn test_deterministic_byte_identical_ir_output() {
    let src = r#"
#include <stdio.h>
int add(int a, int b) {
    int sum = a + b;
    if (sum < 0) return -sum;
    return sum;
}
"#;
    let cfg = PreprocConfig::linux_x86_64();
    let r1 = match compile_c_to_llvm_ir(src, "det.c", &cfg) {
        Ok(m) => m.llvm_ir,
        Err(e) => panic!("run 1 failed: {e}"),
    };
    for _ in 0..5 {
        let r2 = match compile_c_to_llvm_ir(src, "det.c", &cfg) {
            Ok(m) => m.llvm_ir,
            Err(e) => panic!("repeat run failed: {e}"),
        };
        assert_eq!(r1, r2, "C frontend LLVM IR output must be byte-identical");
    }
}

/// Extracts a single `define ... @<fn_name>(...) { ... }` function body from LLVM IR.
fn extract_fn_ir<'a>(ir: &'a str, fn_name: &str) -> &'a str {
    let needle = format!("@{fn_name}(");
    let start = ir
        .find(&needle)
        .unwrap_or_else(|| panic!("function @{fn_name} not found in IR:\n{ir}"));
    let def_start = ir[..start].rfind("define ").unwrap_or(start);
    let rest = &ir[def_start..];
    let end = rest.find("\n}\n").map(|i| i + 3).unwrap_or(rest.len());
    &rest[..end]
}

/// Extracts the instructions inside a named basic block `<label>:` from a function IR slice.
fn extract_block_ir<'a>(fn_ir: &'a str, label_prefix: &str) -> Vec<(&'a str, &'a str)> {
    let mut blocks = Vec::new();
    let mut cur_label: Option<&'a str> = None;
    let mut cur_start = 0usize;
    let mut offset = 0usize;

    for line in fn_ir.split_inclusive('\n') {
        let trimmed = line.trim();
        if !line.starts_with(' ') && !line.starts_with('\t') && trimmed.ends_with(':') {
            if let Some(lbl) = cur_label {
                if lbl.starts_with(label_prefix) {
                    blocks.push((lbl, &fn_ir[cur_start..offset]));
                }
            }
            cur_label = Some(&trimmed[..trimmed.len() - 1]);
            cur_start = offset + line.len();
        } else if trimmed == "}" {
            if let Some(lbl) = cur_label {
                if lbl.starts_with(label_prefix) {
                    blocks.push((lbl, &fn_ir[cur_start..offset]));
                }
            }
            cur_label = None;
        }
        offset += line.len();
    }
    blocks
}

#[test]
fn test_break_inside_switch_in_loop_and_loop_in_switch() {
    let src = r#"
int switch_in_for(int n) {
    int sum = 0;
    int after = 0;
    for (int i = 0; i < n; i++) {
        switch (i) {
            case 0:
                sum += 1;
                break;
            case 1:
                continue;
            default:
                sum += 2;
                break;
        }
        after++;
    }
    return sum + after;
}

int switch_in_while(int n) {
    int acc = 0;
    while (n > 0) {
        switch (n) {
            case 1:
                acc += 10;
                break;
            default:
                acc += 1;
                break;
        }
        if (n == 2) {
            break;
        }
        n--;
    }
    return acc;
}

int loop_in_switch(int x, int n) {
    int res = 0;
    switch (x) {
        case 1:
            while (n > 0) {
                if (n == 3) {
                    break;
                }
                n--;
            }
            res = 42;
            break;
        case 2:
            for (int j = 0; j < n; j++) {
                if (j == 2) {
                    break;
                }
            }
            res = 99;
            break;
        default:
            res = -1;
            break;
    }
    return res;
}
"#;
    let cfg = PreprocConfig::linux_x86_64();
    let lowered = match compile_c_to_llvm_ir(src, "break_nesting.c", &cfg) {
        Ok(m) => m,
        Err(e) => panic!("nested switch/loop lowering must succeed: {e}"),
    };

    // 1. switch inside for loop:
    //    - case 0 `break` jumps to `%sw.epilog*`, NOT `%for.end*`
    //    - case 1 `continue` jumps to `%for.inc*`
    //    - default `break` jumps to `%sw.epilog*`, NOT `%for.end*`
    //    - `sw.epilog*` continues the loop body and jumps to `%for.inc*`
    let fn1 = extract_fn_ir(&lowered.llvm_ir, "switch_in_for");
    let sw_bbs = extract_block_ir(fn1, "sw.bb");
    assert_eq!(
        sw_bbs.len(),
        2,
        "expected 2 case blocks in switch_in_for:\n{fn1}"
    );
    assert!(
        sw_bbs[0].1.contains("br label %sw.epilog"),
        "case 0 break must target sw.epilog, got:\n{}",
        sw_bbs[0].1
    );
    assert!(
        !sw_bbs[0].1.contains("for.end"),
        "case 0 break must NOT exit outer for loop:\n{}",
        sw_bbs[0].1
    );
    assert!(
        sw_bbs[1].1.contains("br label %for.inc"),
        "case 1 continue must target for.inc, got:\n{}",
        sw_bbs[1].1
    );
    let sw_defs = extract_block_ir(fn1, "sw.default");
    assert_eq!(sw_defs.len(), 1);
    assert!(
        sw_defs[0].1.contains("br label %sw.epilog"),
        "default break must target sw.epilog, got:\n{}",
        sw_defs[0].1
    );
    let sw_epilogs = extract_block_ir(fn1, "sw.epilog");
    assert_eq!(sw_epilogs.len(), 1);
    assert!(
        sw_epilogs[0].1.contains("br label %for.inc"),
        "sw.epilog must resume outer for loop iteration:\n{}",
        sw_epilogs[0].1
    );

    // 2. switch inside while loop:
    //    - switch breaks jump to `%sw.epilog*`
    //    - outer `if (n == 2) break;` jumps to `%while.end*`
    let fn2 = extract_fn_ir(&lowered.llvm_ir, "switch_in_while");
    for (lbl, body) in extract_block_ir(fn2, "sw.bb")
        .into_iter()
        .chain(extract_block_ir(fn2, "sw.default"))
    {
        assert!(
            body.contains("br label %sw.epilog") && !body.contains("while.end"),
            "{lbl} break must target sw.epilog, not while.end:\n{body}"
        );
    }
    let if_thens = extract_block_ir(fn2, "if.then");
    assert_eq!(if_thens.len(), 1);
    assert!(
        if_thens[0].1.contains("br label %while.end"),
        "break outside switch must target while.end:\n{}",
        if_thens[0].1
    );

    // 3. loop inside switch:
    //    - break inside inner while breaks to `%while.end*` (NOT `%sw.epilog*`)
    //    - while.end then executes `res = 42; break;` jumping to `%sw.epilog*`
    //    - break inside inner for breaks to `%for.end*` (NOT `%sw.epilog*`)
    //    - for.end then executes `res = 99; break;` jumping to `%sw.epilog*`
    let fn3 = extract_fn_ir(&lowered.llvm_ir, "loop_in_switch");
    let fn3_if_thens = extract_block_ir(fn3, "if.then");
    assert_eq!(
        fn3_if_thens.len(),
        2,
        "expected 2 inner if.then blocks:\n{fn3}"
    );
    assert!(
        fn3_if_thens[0].1.contains("br label %while.end")
            && !fn3_if_thens[0].1.contains("sw.epilog"),
        "break inside inner while must target while.end:\n{}",
        fn3_if_thens[0].1
    );
    assert!(
        fn3_if_thens[1].1.contains("br label %for.end") && !fn3_if_thens[1].1.contains("sw.epilog"),
        "break inside inner for must target for.end:\n{}",
        fn3_if_thens[1].1
    );
    let fn3_while_ends = extract_block_ir(fn3, "while.end");
    assert_eq!(fn3_while_ends.len(), 1);
    assert!(
        fn3_while_ends[0].1.contains("br label %sw.epilog"),
        "outer break after inner while must target sw.epilog:\n{}",
        fn3_while_ends[0].1
    );
    let fn3_for_ends = extract_block_ir(fn3, "for.end");
    assert_eq!(fn3_for_ends.len(), 1);
    assert!(
        fn3_for_ends[0].1.contains("br label %sw.epilog"),
        "outer break after inner for must target sw.epilog:\n{}",
        fn3_for_ends[0].1
    );
}

#[test]
fn test_ptr_subtraction_element_scaling() {
    let src = r#"
#include <stddef.h>

struct S {
    long a;
    long b;
};

ptrdiff_t sub_int(int *p, int *q) {
    ptrdiff_t d = p - q;
    return d;
}

ptrdiff_t sub_struct(struct S *s1, struct S *s2) {
    return s1 - s2;
}

ptrdiff_t sub_short(short *p, short *q) {
    return p - q;
}

ptrdiff_t sub_char(char *p, char *q) {
    return p - q;
}

ptrdiff_t sub_void(void *p, void *q) {
    return p - q;
}

ptrdiff_t sub_arr_ptr(int (*p)[4], int (*q)[4]) {
    return p - q;
}
"#;
    let cfg = PreprocConfig::linux_x86_64();
    let lowered = match compile_c_to_llvm_ir(src, "ptr_sub.c", &cfg) {
        Ok(m) => m,
        Err(e) => panic!("ptr subtraction lowering must pass: {e}"),
    };

    let fn_int = extract_fn_ir(&lowered.llvm_ir, "sub_int");
    assert!(
        fn_int.contains("sdiv i64 ") && fn_int.contains(", 4\n"),
        "int* - int* must emit `sdiv i64 ..., 4`:\n{fn_int}"
    );

    let fn_struct = extract_fn_ir(&lowered.llvm_ir, "sub_struct");
    assert!(
        fn_struct.contains("sdiv i64 ") && fn_struct.contains(", 16\n"),
        "struct S* - struct S* must emit `sdiv i64 ..., 16`:\n{fn_struct}"
    );

    let fn_short = extract_fn_ir(&lowered.llvm_ir, "sub_short");
    assert!(
        fn_short.contains("sdiv i64 ") && fn_short.contains(", 2\n"),
        "short* - short* must emit `sdiv i64 ..., 2`:\n{fn_short}"
    );

    let fn_char = extract_fn_ir(&lowered.llvm_ir, "sub_char");
    assert!(
        fn_char.contains("sub i64 ") && !fn_char.contains("sdiv "),
        "char* - char* has element size 1 and should not divide:\n{fn_char}"
    );

    let fn_void = extract_fn_ir(&lowered.llvm_ir, "sub_void");
    assert!(
        fn_void.contains("sub i64 ") && !fn_void.contains("sdiv "),
        "void* - void* (GNU 1-byte extension) must guard against div-by-0:\n{fn_void}"
    );

    let fn_arr = extract_fn_ir(&lowered.llvm_ir, "sub_arr_ptr");
    assert!(
        fn_arr.contains("sdiv i64 ") && fn_arr.contains(", 16\n"),
        "int (*)[4] subtraction must divide by 16:\n{fn_arr}"
    );
}

#[test]
fn test_bool_conversion_compares_against_zero_not_trunc() {
    let src = r#"
_Bool g_from_256 = 256;
_Bool g_from_zero = 0;

_Bool cast_256(void) {
    _Bool b = (_Bool)256;
    return b;
}

_Bool ret_int(int x) {
    return x;
}

_Bool from_uchar(unsigned char c) {
    return c;
}

_Bool from_ptr(int *p) {
    return p;
}

_Bool from_double(double d) {
    return d;
}

_Bool inc_bool(_Bool b) {
    b++;
    return b;
}
"#;
    let cfg = PreprocConfig::linux_x86_64();
    let lowered = match compile_c_to_llvm_ir(src, "bool_conv.c", &cfg) {
        Ok(m) => m,
        Err(e) => panic!("_Bool lowering must succeed: {e}"),
    };

    assert!(
        lowered
            .llvm_ir
            .contains("@g_from_256 = dso_local global i8 1, align 1"),
        "global `_Bool g_from_256 = 256` must normalize to 1:\n{}",
        lowered.llvm_ir
    );
    assert!(
        lowered
            .llvm_ir
            .contains("@g_from_zero = dso_local global i8 0, align 1"),
        "global `_Bool g_from_zero = 0` must remain 0:\n{}",
        lowered.llvm_ir
    );

    let fn_256 = extract_fn_ir(&lowered.llvm_ir, "cast_256");
    assert!(
        fn_256.contains("icmp ne i32 256, 0") && fn_256.contains("zext i1 "),
        "`_Bool b = (_Bool)256;` must emit `icmp ne i32 256, 0` + `zext i1 ... to i8`:\n{fn_256}"
    );
    assert!(
        !fn_256.contains("trunc "),
        "`_Bool b = (_Bool)256;` must NOT emit bare trunc:\n{fn_256}"
    );

    let fn_ret = extract_fn_ir(&lowered.llvm_ir, "ret_int");
    assert!(
        fn_ret.contains("icmp ne i32 ") && fn_ret.contains("zext i1 ") && fn_ret.contains("to i8"),
        "`_Bool ret_int(int x) {{ return x; }}` must emit `icmp ne ... 0` + `zext i1 ... to i8`:\n{fn_ret}"
    );
    assert!(
        !fn_ret.contains("trunc "),
        "`ret_int` must NOT emit bare trunc:\n{fn_ret}"
    );

    let fn_uchar = extract_fn_ir(&lowered.llvm_ir, "from_uchar");
    assert!(
        fn_uchar.contains("icmp ne i8 ")
            && fn_uchar.contains(", 0\n")
            && fn_uchar.contains("zext i1 "),
        "`unsigned char -> _Bool` must normalize via `icmp ne i8 ..., 0` + `zext i1`:\n{fn_uchar}"
    );

    let fn_ptr = extract_fn_ir(&lowered.llvm_ir, "from_ptr");
    assert!(
        fn_ptr.contains("icmp ne ptr ") && fn_ptr.contains(", null") && fn_ptr.contains("zext i1 "),
        "`int * -> _Bool` must compare `icmp ne ptr ..., null` + `zext i1`:\n{fn_ptr}"
    );

    let fn_dbl = extract_fn_ir(&lowered.llvm_ir, "from_double");
    assert!(
        fn_dbl.contains("fcmp une double ")
            && fn_dbl.contains(", 0.0")
            && fn_dbl.contains("zext i1 "),
        "`double -> _Bool` must compare `fcmp une double ..., 0.0` + `zext i1`:\n{fn_dbl}"
    );

    let fn_inc = extract_fn_ir(&lowered.llvm_ir, "inc_bool");
    assert!(
        fn_inc.contains("icmp ne i32 ") && fn_inc.contains("zext i1 "),
        "`_Bool` increment must re-normalize to 0/1:\n{fn_inc}"
    );
}

#[test]
fn test_typeof_expr_resolution_and_unresolvable_errors() {
    let src = r#"
#include <stddef.h>

struct Box {
    short tag;
    char flags;
    double weight;
};

char g_ch = 7;
typeof(g_ch) g_ch2 = 9;
short helper_short(void);

int typeof_locals_and_exprs(float param_f, struct Box *bp) {
    int x = 1;
    typeof(x) y = 2;

    short s = 3;
    size_t sz_s = sizeof(typeof(s));

    typeof(g_ch) lc = g_ch;
    typeof(param_f) lf = param_f;

    int *ip = &x;
    typeof(*ip) deref_v = 4;

    short arr[4] = {1, 2, 3, 4};
    typeof(arr[0]) elem_v = 5;

    struct Box box = {1, 2, 3.0};
    typeof(box.tag) mem_dot = 6;
    typeof(bp->flags) mem_arrow = 7;
    typeof(bp->weight) mem_dbl = 8.0;

    typeof(s + 1) promoted_int = 9;
    typeof(x + 1L) promoted_long = 10;
    typeof(1.0f) flt_lit = 1.5f;
    typeof((char)x) cast_ch = 11;
    typeof(helper_short()) call_ret = 12;
    int sized_arr[sizeof(typeof(s))];
    typedef typeof(s) my_short_t;
    my_short_t td_s = 13;

    return y + (int)sz_s + lc + (int)lf + deref_v + elem_v + mem_dot + mem_arrow
        + (int)mem_dbl + promoted_int + (int)promoted_long + (int)flt_lit + cast_ch + call_ret
        + sized_arr[0] + td_s;
}

size_t sizeof_typeof_short(void) {
    short s = 0;
    return sizeof(typeof(s));
}
"#;
    let cfg = PreprocConfig::linux_x86_64();
    let lowered = match compile_c_to_llvm_ir(src, "typeof_valid.c", &cfg) {
        Ok(m) => m,
        Err(e) => panic!("valid typeof expressions must lower cleanly: {e}"),
    };

    assert!(
        lowered
            .llvm_ir
            .contains("@g_ch2 = dso_local global i8 9, align 1"),
        "top-level `typeof(g_ch)` must resolve to i8:\n{}",
        lowered.llvm_ir
    );

    let fn_main = extract_fn_ir(&lowered.llvm_ir, "typeof_locals_and_exprs");
    assert!(
        fn_main.contains("%y.") && fn_main.contains("= alloca i32, align 4"),
        "`typeof(x) y` where `int x` must allocate `i32, align 4` (not i64):\n{fn_main}"
    );
    // Verify each variable's exact resolved LLVM type (never hardcoded i64!)
    for (var, expected_alloca) in [
        ("%y.", "alloca i32, align 4"),
        ("%lc.", "alloca i8, align 1"),
        ("%lf.", "alloca float, align 4"),
        ("%deref_v.", "alloca i32, align 4"),
        ("%elem_v.", "alloca i16, align 2"),
        ("%mem_dot.", "alloca i16, align 2"),
        ("%mem_arrow.", "alloca i8, align 1"),
        ("%mem_dbl.", "alloca double, align 8"),
        ("%promoted_int.", "alloca i32, align 4"),
        ("%promoted_long.", "alloca i64, align 8"),
        ("%flt_lit.", "alloca float, align 4"),
        ("%cast_ch.", "alloca i8, align 1"),
        ("%call_ret.", "alloca i16, align 2"),
        ("%sized_arr.", "alloca [2 x i32]"),
        ("%td_s.", "alloca i16, align 2"),
    ] {
        let line = fn_main
            .lines()
            .find(|l| l.contains(var) && l.contains("alloca "))
            .unwrap_or_else(|| panic!("missing alloca for {var} in:\n{fn_main}"));
        assert!(
            line.contains(expected_alloca),
            "expected `{expected_alloca}` for {var}, got `{line}`"
        );
    }
    assert!(
        fn_main.contains("store i64 2, ptr %sz_s."),
        "`sizeof(typeof(s))` for `short s` must evaluate to 2:\n{fn_main}"
    );

    let fn_sz = extract_fn_ir(&lowered.llvm_ir, "sizeof_typeof_short");
    assert!(
        fn_sz.contains("ret i64 2"),
        "`return sizeof(typeof(s));` must emit `ret i64 2`:\n{fn_sz}"
    );

    // Unresolvable typeof expressions MUST return Err(...), NEVER silently fall back to i64!
    let bad_cases = [
        (
            "undeclared_local",
            "int f(void) { typeof(does_not_exist) y = 1; return 0; }",
        ),
        (
            "undeclared_in_sizeof_typeof",
            "int f(void) { return (int)sizeof(typeof(no_such_sym)); }",
        ),
        (
            "deref_non_pointer",
            "int f(void) { int x = 1; typeof(*x) y = 0; return 0; }",
        ),
        (
            "missing_struct_field",
            "struct S { int a; }; int f(struct S s) { typeof(s.missing_field) y = 0; return 0; }",
        ),
        (
            "undeclared_call",
            "int f(void) { typeof(unknown_func()) y = 0; return 0; }",
        ),
        ("top_level_undeclared", "typeof(unknown_global) g = 1;"),
    ];
    for (name, bad_src) in bad_cases {
        let res = compile_c_to_llvm_ir(bad_src, &format!("{name}.c"), &cfg);
        assert!(
            res.is_err(),
            "unresolvable typeof case `{name}` MUST return Err, got Ok:\n{}",
            res.map(|m| m.llvm_ir).unwrap_or_default()
        );
    }
}
