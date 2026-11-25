//! Registry of 85 GCC/Clang `__builtin_*` intrinsics and Linux kernel helper metadata.

use std::collections::BTreeMap;

/// Semantic category for a compiler builtin intrinsic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuiltinCategory {
    /// Branch prediction & compiler hint (`expect`, `unreachable`, `assume`, `prefetch`, `constant_p`).
    Hint,
    /// Bit manipulation (`clz`, `ctz`, `popcount`, `bswap`, `ffs`, `parity`, `bitreverse`).
    BitManipulation,
    /// Checked overflow arithmetic (`add_overflow`, `sub_overflow`, `mul_overflow`).
    OverflowArithmetic,
    /// Memory & string intrinsics (`memcpy`, `memmove`, `memset`, `memcmp`, `strlen`, `strcpy`, `object_size`).
    MemoryString,
    /// Atomic & memory ordering intrinsics (`__atomic_*`, `__sync_*`).
    Atomic,
    /// Floating-point & math builtins (`fabs`, `sqrt`, `isnan`, `isinf`, `huge_val`, `inf`, `nan`).
    MathFp,
    /// Frame, varargs, and low-level runtime builtins (`va_start`, `va_end`, `va_copy`, `alloca`, `return_address`, `trap`).
    Runtime,
}

/// Static descriptor for a recognized `__builtin_*` compiler intrinsic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinSpec {
    /// Full builtin identifier (e.g. `"__builtin_expect"`).
    pub name: &'static str,
    /// Semantic category.
    pub category: BuiltinCategory,
    /// Minimum argument count.
    pub min_args: u8,
    /// Whether this builtin maps directly to an LLVM intrinsic or inline IR lowering.
    pub llvm_intrinsic: Option<&'static str>,
}

/// Complete static table of 85 GCC/Clang `__builtin_*` intrinsics supported by the frontend.
pub const BUILTIN_TABLE: &[BuiltinSpec] = &[
    // Hints & compile-time queries (10)
    BuiltinSpec {
        name: "__builtin_expect",
        category: BuiltinCategory::Hint,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_expect_with_probability",
        category: BuiltinCategory::Hint,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_prefetch",
        category: BuiltinCategory::Hint,
        min_args: 1,
        llvm_intrinsic: Some("llvm.prefetch"),
    },
    BuiltinSpec {
        name: "__builtin_constant_p",
        category: BuiltinCategory::Hint,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_unreachable",
        category: BuiltinCategory::Hint,
        min_args: 0,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_trap",
        category: BuiltinCategory::Runtime,
        min_args: 0,
        llvm_intrinsic: Some("llvm.trap"),
    },
    BuiltinSpec {
        name: "__builtin_debugtrap",
        category: BuiltinCategory::Runtime,
        min_args: 0,
        llvm_intrinsic: Some("llvm.debugtrap"),
    },
    BuiltinSpec {
        name: "__builtin_assume",
        category: BuiltinCategory::Hint,
        min_args: 1,
        llvm_intrinsic: Some("llvm.assume"),
    },
    BuiltinSpec {
        name: "__builtin_assume_aligned",
        category: BuiltinCategory::Hint,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_classify_type",
        category: BuiltinCategory::Hint,
        min_args: 1,
        llvm_intrinsic: None,
    },
    // Bit manipulation (24)
    BuiltinSpec {
        name: "__builtin_clz",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctlz.i32"),
    },
    BuiltinSpec {
        name: "__builtin_clzl",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctlz.i64"),
    },
    BuiltinSpec {
        name: "__builtin_clzll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctlz.i64"),
    },
    BuiltinSpec {
        name: "__builtin_ctz",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.cttz.i32"),
    },
    BuiltinSpec {
        name: "__builtin_ctzl",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.cttz.i64"),
    },
    BuiltinSpec {
        name: "__builtin_ctzll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.cttz.i64"),
    },
    BuiltinSpec {
        name: "__builtin_popcount",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctpop.i32"),
    },
    BuiltinSpec {
        name: "__builtin_popcountl",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctpop.i64"),
    },
    BuiltinSpec {
        name: "__builtin_popcountll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.ctpop.i64"),
    },
    BuiltinSpec {
        name: "__builtin_ffs",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_ffsl",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_ffsll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_parity",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_parityl",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_parityll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_bswap16",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bswap.i16"),
    },
    BuiltinSpec {
        name: "__builtin_bswap32",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bswap.i32"),
    },
    BuiltinSpec {
        name: "__builtin_bswap64",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bswap.i64"),
    },
    BuiltinSpec {
        name: "__builtin_bitreverse8",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bitreverse.i8"),
    },
    BuiltinSpec {
        name: "__builtin_bitreverse16",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bitreverse.i16"),
    },
    BuiltinSpec {
        name: "__builtin_bitreverse32",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bitreverse.i32"),
    },
    BuiltinSpec {
        name: "__builtin_bitreverse64",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: Some("llvm.bitreverse.i64"),
    },
    BuiltinSpec {
        name: "__builtin_clrsb",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_clrsbll",
        category: BuiltinCategory::BitManipulation,
        min_args: 1,
        llvm_intrinsic: None,
    },
    // Overflow arithmetic (12)
    BuiltinSpec {
        name: "__builtin_add_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_sub_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_mul_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_sadd_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.sadd.with.overflow.i32"),
    },
    BuiltinSpec {
        name: "__builtin_saddl_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.sadd.with.overflow.i64"),
    },
    BuiltinSpec {
        name: "__builtin_saddll_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.sadd.with.overflow.i64"),
    },
    BuiltinSpec {
        name: "__builtin_uadd_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.uadd.with.overflow.i32"),
    },
    BuiltinSpec {
        name: "__builtin_uaddl_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.uadd.with.overflow.i64"),
    },
    BuiltinSpec {
        name: "__builtin_uaddll_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.uadd.with.overflow.i64"),
    },
    BuiltinSpec {
        name: "__builtin_smul_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.smul.with.overflow.i32"),
    },
    BuiltinSpec {
        name: "__builtin_umul_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.umul.with.overflow.i32"),
    },
    BuiltinSpec {
        name: "__builtin_umull_overflow",
        category: BuiltinCategory::OverflowArithmetic,
        min_args: 3,
        llvm_intrinsic: Some("llvm.umul.with.overflow.i64"),
    },
    // Memory & string builtins (15)
    BuiltinSpec {
        name: "__builtin_memcpy",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: Some("llvm.memcpy.p0.p0.i64"),
    },
    BuiltinSpec {
        name: "__builtin_memmove",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: Some("llvm.memmove.p0.p0.i64"),
    },
    BuiltinSpec {
        name: "__builtin_memset",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: Some("llvm.memset.p0.i64"),
    },
    BuiltinSpec {
        name: "__builtin_memcmp",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_bzero",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strlen",
        category: BuiltinCategory::MemoryString,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strcpy",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strncpy",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strcmp",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strncmp",
        category: BuiltinCategory::MemoryString,
        min_args: 3,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strchr",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_strcat",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_object_size",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: Some("llvm.objectsize.i64.p0"),
    },
    BuiltinSpec {
        name: "__builtin_dynamic_object_size",
        category: BuiltinCategory::MemoryString,
        min_args: 2,
        llvm_intrinsic: Some("llvm.objectsize.i64.p0"),
    },
    BuiltinSpec {
        name: "__builtin_alloca",
        category: BuiltinCategory::Runtime,
        min_args: 1,
        llvm_intrinsic: None,
    },
    // Math / FP builtins (12)
    BuiltinSpec {
        name: "__builtin_abs",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.abs.i32"),
    },
    BuiltinSpec {
        name: "__builtin_labs",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.abs.i64"),
    },
    BuiltinSpec {
        name: "__builtin_llabs",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.abs.i64"),
    },
    BuiltinSpec {
        name: "__builtin_fabs",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.fabs.f64"),
    },
    BuiltinSpec {
        name: "__builtin_fabsf",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.fabs.f32"),
    },
    BuiltinSpec {
        name: "__builtin_sqrt",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.sqrt.f64"),
    },
    BuiltinSpec {
        name: "__builtin_sqrtf",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: Some("llvm.sqrt.f32"),
    },
    BuiltinSpec {
        name: "__builtin_isnan",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_isinf",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_isfinite",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_huge_val",
        category: BuiltinCategory::MathFp,
        min_args: 0,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_inf",
        category: BuiltinCategory::MathFp,
        min_args: 0,
        llvm_intrinsic: None,
    },
    // Runtime, varargs, frame, and atomic builtins (12)
    BuiltinSpec {
        name: "__builtin_nan",
        category: BuiltinCategory::MathFp,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_va_start",
        category: BuiltinCategory::Runtime,
        min_args: 2,
        llvm_intrinsic: Some("llvm.va_start"),
    },
    BuiltinSpec {
        name: "__builtin_va_end",
        category: BuiltinCategory::Runtime,
        min_args: 1,
        llvm_intrinsic: Some("llvm.va_end"),
    },
    BuiltinSpec {
        name: "__builtin_va_copy",
        category: BuiltinCategory::Runtime,
        min_args: 2,
        llvm_intrinsic: Some("llvm.va_copy"),
    },
    BuiltinSpec {
        name: "__builtin_return_address",
        category: BuiltinCategory::Runtime,
        min_args: 1,
        llvm_intrinsic: Some("llvm.returnaddress"),
    },
    BuiltinSpec {
        name: "__builtin_frame_address",
        category: BuiltinCategory::Runtime,
        min_args: 1,
        llvm_intrinsic: Some("llvm.frameaddress"),
    },
    BuiltinSpec {
        name: "__builtin_extract_return_addr",
        category: BuiltinCategory::Runtime,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_clear_cache",
        category: BuiltinCategory::Runtime,
        min_args: 2,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_ia32_pause",
        category: BuiltinCategory::Runtime,
        min_args: 0,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_speculation_safe_value",
        category: BuiltinCategory::Hint,
        min_args: 1,
        llvm_intrinsic: None,
    },
    BuiltinSpec {
        name: "__builtin_readcyclecounter",
        category: BuiltinCategory::Runtime,
        min_args: 0,
        llvm_intrinsic: Some("llvm.readcyclecounter"),
    },
    BuiltinSpec {
        name: "__builtin_memset_chk",
        category: BuiltinCategory::MemoryString,
        min_args: 4,
        llvm_intrinsic: None,
    },
];

/// Looks up a `__builtin_*` specification by name.
pub fn lookup_builtin(name: &str) -> Option<&'static BuiltinSpec> {
    BUILTIN_TABLE.iter().find(|b| b.name == name)
}

/// Returns a deterministic [`BTreeMap`] indexing all 85+ supported builtins by name.
pub fn builtin_registry() -> BTreeMap<&'static str, BuiltinSpec> {
    let mut map = BTreeMap::new();
    for spec in BUILTIN_TABLE {
        map.insert(spec.name, *spec);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_over_80_builtins_registered() {
        let reg = builtin_registry();
        assert!(
            reg.len() >= 80,
            "expected >= 80 builtins, got {}",
            reg.len()
        );
        assert!(lookup_builtin("__builtin_expect").is_some());
        assert!(lookup_builtin("__builtin_prefetch").is_some());
        assert!(lookup_builtin("__builtin_constant_p").is_some());
        assert!(lookup_builtin("__builtin_popcountll").is_some());
        assert!(lookup_builtin("__builtin_sadd_overflow").is_some());
    }
}
