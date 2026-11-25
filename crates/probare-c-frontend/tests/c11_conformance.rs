//! C11/C17, GNU/Clang, and Linux kernel frontend conformance tests.

use probare_c_frontend::{
    compile_c_to_llvm_ir, lookup_builtin, lookup_builtin_header, parse_c_source, ExternalDecl,
    Keyword, PragmaKind, PreprocConfig, BUILTIN_TABLE, STANDARD_C11_HEADERS,
};

#[test]
fn test_all_121_keywords_and_24_standard_headers_present() {
    assert_eq!(Keyword::ALL.len(), 121);
    assert!(BUILTIN_TABLE.len() >= 80);
    for &hdr in STANDARD_C11_HEADERS {
        assert!(
            lookup_builtin_header(hdr).is_some(),
            "missing built-in C11 standard header: {hdr}"
        );
    }
    assert!(lookup_builtin("__builtin_expect").is_some());
    assert!(lookup_builtin("__builtin_prefetch").is_some());
    assert!(lookup_builtin("__builtin_constant_p").is_some());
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
