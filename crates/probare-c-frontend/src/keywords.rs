//! Complete 121-keyword C11/C17, GNU/Clang extension, and Linux kernel keyword table.

use std::fmt;

/// Every C11/C17, C23 compatibility, GNU/Clang, and Linux kernel keyword recognized by the lexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Keyword {
    // --- ISO C89 / C99 / C11 / C17 (44 keywords) ---
    /// `auto`
    Auto,
    /// `break`
    Break,
    /// `case`
    Case,
    /// `char`
    Char,
    /// `const`
    Const,
    /// `continue`
    Continue,
    /// `default`
    Default,
    /// `do`
    Do,
    /// `double`
    Double,
    /// `else`
    Else,
    /// `enum`
    Enum,
    /// `extern`
    Extern,
    /// `float`
    Float,
    /// `for`
    For,
    /// `goto`
    Goto,
    /// `if`
    If,
    /// `inline`
    Inline,
    /// `int`
    Int,
    /// `long`
    Long,
    /// `register`
    Register,
    /// `restrict`
    Restrict,
    /// `return`
    Return,
    /// `short`
    Short,
    /// `signed`
    Signed,
    /// `sizeof`
    Sizeof,
    /// `static`
    Static,
    /// `struct`
    Struct,
    /// `switch`
    Switch,
    /// `typedef`
    Typedef,
    /// `union`
    Union,
    /// `unsigned`
    Unsigned,
    /// `void`
    Void,
    /// `volatile`
    Volatile,
    /// `while`
    While,
    /// `_Alignas`
    Alignas,
    /// `_Alignof`
    Alignof,
    /// `_Atomic`
    Atomic,
    /// `_Bool`
    Bool,
    /// `_Complex`
    Complex,
    /// `_Generic`
    Generic,
    /// `_Imaginary`
    Imaginary,
    /// `_Noreturn`
    Noreturn,
    /// `_Static_assert`
    StaticAssert,
    /// `_Thread_local`
    ThreadLocal,

    // --- C23 spelling compatibility (11 keywords) ---
    /// `alignas`
    AlignasLower,
    /// `alignof`
    AlignofLower,
    /// `bool`
    BoolLower,
    /// `constexpr`
    Constexpr,
    /// `false`
    False,
    /// `nullptr`
    Nullptr,
    /// `static_assert`
    StaticAssertLower,
    /// `thread_local`
    ThreadLocalLower,
    /// `true`
    True,
    /// `typeof`
    Typeof,
    /// `typeof_unqual`
    TypeofUnqual,

    // --- Extended scalar / floating-point types (12 keywords) ---
    /// `_BitInt`
    BitInt,
    /// `_Decimal32`
    Decimal32,
    /// `_Decimal64`
    Decimal64,
    /// `_Decimal128`
    Decimal128,
    /// `_Float16`
    Float16,
    /// `_Float32`
    Float32,
    /// `_Float64`
    Float64,
    /// `_Float128`
    Float128,
    /// `__bf16`
    Bf16,
    /// `__float80`
    Float80,
    /// `__float128`
    GnuFloat128,
    /// `__int128`
    Int128,

    // --- GNU / Clang syntax & qualifier aliases (28 keywords) ---
    /// `asm`
    Asm,
    /// `__asm`
    GnuAsm,
    /// `__asm__`
    GnuAsm2,
    /// `__attribute`
    Attribute,
    /// `__attribute__`
    Attribute2,
    /// `__inline`
    GnuInline,
    /// `__inline__`
    GnuInline2,
    /// `__restrict`
    GnuRestrict,
    /// `__restrict__`
    GnuRestrict2,
    /// `__volatile`
    GnuVolatile,
    /// `__volatile__`
    GnuVolatile2,
    /// `__const`
    GnuConst,
    /// `__const__`
    GnuConst2,
    /// `__signed`
    GnuSigned,
    /// `__signed__`
    GnuSigned2,
    /// `__typeof`
    GnuTypeof,
    /// `__typeof__`
    GnuTypeof2,
    /// `__extension__`
    Extension,
    /// `__alignof`
    GnuAlignof,
    /// `__alignof__`
    GnuAlignof2,
    /// `__label__`
    GnuLabel,
    /// `__thread`
    GnuThread,
    /// `__auto_type`
    AutoType,
    /// `__complex`
    GnuComplex,
    /// `__complex__`
    GnuComplex2,
    /// `__real`
    GnuReal,
    /// `__real__`
    GnuReal2,
    /// `__imag`
    GnuImag,

    // --- Remaining GNU & Linux kernel extensions (26 keywords -> total 121) ---
    /// `__imag__`
    GnuImag2,
    /// `__func__`
    FuncName,
    /// `__FUNCTION__`
    FunctionName,
    /// `__PRETTY_FUNCTION__`
    PrettyFunctionName,
    /// `__null`
    GnuNull,
    /// `__builtin_va_list`
    BuiltinVaList,
    /// `__builtin_offsetof`
    BuiltinOffsetof,
    /// `__builtin_types_compatible_p`
    BuiltinTypesCompatibleP,
    /// `__builtin_choose_expr`
    BuiltinChooseExpr,
    /// `__user` (Linux kernel address space qualifier)
    KernelUser,
    /// `__kernel` (Linux kernel address space qualifier)
    KernelSpace,
    /// `__iomem` (Linux kernel MMIO address space qualifier)
    KernelIomem,
    /// `__force` (Linux kernel sparse cast qualifier)
    KernelForce,
    /// `__bitwise` (Linux kernel endianness type qualifier)
    KernelBitwise,
    /// `__rcu` (Linux kernel RCU pointer qualifier)
    KernelRcu,
    /// `__percpu` (Linux kernel per-CPU address space qualifier)
    KernelPercpu,
    /// `__must_check`
    KernelMustCheck,
    /// `__always_inline`
    KernelAlwaysInline,
    /// `__init`
    KernelInit,
    /// `__exit`
    KernelExit,
    /// `__cold`
    KernelCold,
    /// `__hot`
    KernelHot,
    /// `__packed`
    KernelPacked,
    /// `__read_mostly`
    KernelReadMostly,
    /// `__maybe_unused`
    KernelMaybeUnused,
    /// `asmlinkage`
    KernelAsmlinkage,
}

impl Keyword {
    /// Total count of distinct C11/C17/GNU/Linux-kernel keywords in the frontend table (`121`).
    pub const COUNT: usize = 121;

    /// All 121 keywords in canonical order.
    pub const ALL: [Keyword; Self::COUNT] = [
        Self::Auto,
        Self::Break,
        Self::Case,
        Self::Char,
        Self::Const,
        Self::Continue,
        Self::Default,
        Self::Do,
        Self::Double,
        Self::Else,
        Self::Enum,
        Self::Extern,
        Self::Float,
        Self::For,
        Self::Goto,
        Self::If,
        Self::Inline,
        Self::Int,
        Self::Long,
        Self::Register,
        Self::Restrict,
        Self::Return,
        Self::Short,
        Self::Signed,
        Self::Sizeof,
        Self::Static,
        Self::Struct,
        Self::Switch,
        Self::Typedef,
        Self::Union,
        Self::Unsigned,
        Self::Void,
        Self::Volatile,
        Self::While,
        Self::Alignas,
        Self::Alignof,
        Self::Atomic,
        Self::Bool,
        Self::Complex,
        Self::Generic,
        Self::Imaginary,
        Self::Noreturn,
        Self::StaticAssert,
        Self::ThreadLocal,
        Self::AlignasLower,
        Self::AlignofLower,
        Self::BoolLower,
        Self::Constexpr,
        Self::False,
        Self::Nullptr,
        Self::StaticAssertLower,
        Self::ThreadLocalLower,
        Self::True,
        Self::Typeof,
        Self::TypeofUnqual,
        Self::BitInt,
        Self::Decimal32,
        Self::Decimal64,
        Self::Decimal128,
        Self::Float16,
        Self::Float32,
        Self::Float64,
        Self::Float128,
        Self::Bf16,
        Self::Float80,
        Self::GnuFloat128,
        Self::Int128,
        Self::Asm,
        Self::GnuAsm,
        Self::GnuAsm2,
        Self::Attribute,
        Self::Attribute2,
        Self::GnuInline,
        Self::GnuInline2,
        Self::GnuRestrict,
        Self::GnuRestrict2,
        Self::GnuVolatile,
        Self::GnuVolatile2,
        Self::GnuConst,
        Self::GnuConst2,
        Self::GnuSigned,
        Self::GnuSigned2,
        Self::GnuTypeof,
        Self::GnuTypeof2,
        Self::Extension,
        Self::GnuAlignof,
        Self::GnuAlignof2,
        Self::GnuLabel,
        Self::GnuThread,
        Self::AutoType,
        Self::GnuComplex,
        Self::GnuComplex2,
        Self::GnuReal,
        Self::GnuReal2,
        Self::GnuImag,
        Self::GnuImag2,
        Self::FuncName,
        Self::FunctionName,
        Self::PrettyFunctionName,
        Self::GnuNull,
        Self::BuiltinVaList,
        Self::BuiltinOffsetof,
        Self::BuiltinTypesCompatibleP,
        Self::BuiltinChooseExpr,
        Self::KernelUser,
        Self::KernelSpace,
        Self::KernelIomem,
        Self::KernelForce,
        Self::KernelBitwise,
        Self::KernelRcu,
        Self::KernelPercpu,
        Self::KernelMustCheck,
        Self::KernelAlwaysInline,
        Self::KernelInit,
        Self::KernelExit,
        Self::KernelCold,
        Self::KernelHot,
        Self::KernelPacked,
        Self::KernelReadMostly,
        Self::KernelMaybeUnused,
        Self::KernelAsmlinkage,
    ];

    /// Looks up a keyword by its exact C spelling.
    pub fn lookup(ident: &str) -> Option<Self> {
        match ident {
            "auto" => Some(Self::Auto),
            "break" => Some(Self::Break),
            "case" => Some(Self::Case),
            "char" => Some(Self::Char),
            "const" => Some(Self::Const),
            "continue" => Some(Self::Continue),
            "default" => Some(Self::Default),
            "do" => Some(Self::Do),
            "double" => Some(Self::Double),
            "else" => Some(Self::Else),
            "enum" => Some(Self::Enum),
            "extern" => Some(Self::Extern),
            "float" => Some(Self::Float),
            "for" => Some(Self::For),
            "goto" => Some(Self::Goto),
            "if" => Some(Self::If),
            "inline" => Some(Self::Inline),
            "int" => Some(Self::Int),
            "long" => Some(Self::Long),
            "register" => Some(Self::Register),
            "restrict" => Some(Self::Restrict),
            "return" => Some(Self::Return),
            "short" => Some(Self::Short),
            "signed" => Some(Self::Signed),
            "sizeof" => Some(Self::Sizeof),
            "static" => Some(Self::Static),
            "struct" => Some(Self::Struct),
            "switch" => Some(Self::Switch),
            "typedef" => Some(Self::Typedef),
            "union" => Some(Self::Union),
            "unsigned" => Some(Self::Unsigned),
            "void" => Some(Self::Void),
            "volatile" => Some(Self::Volatile),
            "while" => Some(Self::While),
            "_Alignas" => Some(Self::Alignas),
            "_Alignof" => Some(Self::Alignof),
            "_Atomic" => Some(Self::Atomic),
            "_Bool" => Some(Self::Bool),
            "_Complex" => Some(Self::Complex),
            "_Generic" => Some(Self::Generic),
            "_Imaginary" => Some(Self::Imaginary),
            "_Noreturn" => Some(Self::Noreturn),
            "_Static_assert" => Some(Self::StaticAssert),
            "_Thread_local" => Some(Self::ThreadLocal),
            "alignas" => Some(Self::AlignasLower),
            "alignof" => Some(Self::AlignofLower),
            "bool" => Some(Self::BoolLower),
            "constexpr" => Some(Self::Constexpr),
            "false" => Some(Self::False),
            "nullptr" => Some(Self::Nullptr),
            "static_assert" => Some(Self::StaticAssertLower),
            "thread_local" => Some(Self::ThreadLocalLower),
            "true" => Some(Self::True),
            "typeof" => Some(Self::Typeof),
            "typeof_unqual" => Some(Self::TypeofUnqual),
            "_BitInt" => Some(Self::BitInt),
            "_Decimal32" => Some(Self::Decimal32),
            "_Decimal64" => Some(Self::Decimal64),
            "_Decimal128" => Some(Self::Decimal128),
            "_Float16" => Some(Self::Float16),
            "_Float32" => Some(Self::Float32),
            "_Float64" => Some(Self::Float64),
            "_Float128" => Some(Self::Float128),
            "__bf16" => Some(Self::Bf16),
            "__float80" => Some(Self::Float80),
            "__float128" => Some(Self::GnuFloat128),
            "__int128" => Some(Self::Int128),
            "asm" => Some(Self::Asm),
            "__asm" => Some(Self::GnuAsm),
            "__asm__" => Some(Self::GnuAsm2),
            "__attribute" => Some(Self::Attribute),
            "__attribute__" => Some(Self::Attribute2),
            "__inline" => Some(Self::GnuInline),
            "__inline__" => Some(Self::GnuInline2),
            "__restrict" => Some(Self::GnuRestrict),
            "__restrict__" => Some(Self::GnuRestrict2),
            "__volatile" => Some(Self::GnuVolatile),
            "__volatile__" => Some(Self::GnuVolatile2),
            "__const" => Some(Self::GnuConst),
            "__const__" => Some(Self::GnuConst2),
            "__signed" => Some(Self::GnuSigned),
            "__signed__" => Some(Self::GnuSigned2),
            "__typeof" => Some(Self::GnuTypeof),
            "__typeof__" => Some(Self::GnuTypeof2),
            "__extension__" => Some(Self::Extension),
            "__alignof" => Some(Self::GnuAlignof),
            "__alignof__" => Some(Self::GnuAlignof2),
            "__label__" => Some(Self::GnuLabel),
            "__thread" => Some(Self::GnuThread),
            "__auto_type" => Some(Self::AutoType),
            "__complex" => Some(Self::GnuComplex),
            "__complex__" => Some(Self::GnuComplex2),
            "__real" => Some(Self::GnuReal),
            "__real__" => Some(Self::GnuReal2),
            "__imag" => Some(Self::GnuImag),
            "__imag__" => Some(Self::GnuImag2),
            "__func__" => Some(Self::FuncName),
            "__FUNCTION__" => Some(Self::FunctionName),
            "__PRETTY_FUNCTION__" => Some(Self::PrettyFunctionName),
            "__null" => Some(Self::GnuNull),
            "__builtin_va_list" => Some(Self::BuiltinVaList),
            "__builtin_offsetof" => Some(Self::BuiltinOffsetof),
            "__builtin_types_compatible_p" => Some(Self::BuiltinTypesCompatibleP),
            "__builtin_choose_expr" => Some(Self::BuiltinChooseExpr),
            "__user" => Some(Self::KernelUser),
            "__kernel" => Some(Self::KernelSpace),
            "__iomem" => Some(Self::KernelIomem),
            "__force" => Some(Self::KernelForce),
            "__bitwise" => Some(Self::KernelBitwise),
            "__rcu" => Some(Self::KernelRcu),
            "__percpu" => Some(Self::KernelPercpu),
            "__must_check" => Some(Self::KernelMustCheck),
            "__always_inline" => Some(Self::KernelAlwaysInline),
            "__init" => Some(Self::KernelInit),
            "__exit" => Some(Self::KernelExit),
            "__cold" => Some(Self::KernelCold),
            "__hot" => Some(Self::KernelHot),
            "__packed" => Some(Self::KernelPacked),
            "__read_mostly" => Some(Self::KernelReadMostly),
            "__maybe_unused" => Some(Self::KernelMaybeUnused),
            "asmlinkage" => Some(Self::KernelAsmlinkage),
            _ => None,
        }
    }

    /// Returns the canonical source spelling of this keyword.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Break => "break",
            Self::Case => "case",
            Self::Char => "char",
            Self::Const => "const",
            Self::Continue => "continue",
            Self::Default => "default",
            Self::Do => "do",
            Self::Double => "double",
            Self::Else => "else",
            Self::Enum => "enum",
            Self::Extern => "extern",
            Self::Float => "float",
            Self::For => "for",
            Self::Goto => "goto",
            Self::If => "if",
            Self::Inline => "inline",
            Self::Int => "int",
            Self::Long => "long",
            Self::Register => "register",
            Self::Restrict => "restrict",
            Self::Return => "return",
            Self::Short => "short",
            Self::Signed => "signed",
            Self::Sizeof => "sizeof",
            Self::Static => "static",
            Self::Struct => "struct",
            Self::Switch => "switch",
            Self::Typedef => "typedef",
            Self::Union => "union",
            Self::Unsigned => "unsigned",
            Self::Void => "void",
            Self::Volatile => "volatile",
            Self::While => "while",
            Self::Alignas => "_Alignas",
            Self::Alignof => "_Alignof",
            Self::Atomic => "_Atomic",
            Self::Bool => "_Bool",
            Self::Complex => "_Complex",
            Self::Generic => "_Generic",
            Self::Imaginary => "_Imaginary",
            Self::Noreturn => "_Noreturn",
            Self::StaticAssert => "_Static_assert",
            Self::ThreadLocal => "_Thread_local",
            Self::AlignasLower => "alignas",
            Self::AlignofLower => "alignof",
            Self::BoolLower => "bool",
            Self::Constexpr => "constexpr",
            Self::False => "false",
            Self::Nullptr => "nullptr",
            Self::StaticAssertLower => "static_assert",
            Self::ThreadLocalLower => "thread_local",
            Self::True => "true",
            Self::Typeof => "typeof",
            Self::TypeofUnqual => "typeof_unqual",
            Self::BitInt => "_BitInt",
            Self::Decimal32 => "_Decimal32",
            Self::Decimal64 => "_Decimal64",
            Self::Decimal128 => "_Decimal128",
            Self::Float16 => "_Float16",
            Self::Float32 => "_Float32",
            Self::Float64 => "_Float64",
            Self::Float128 => "_Float128",
            Self::Bf16 => "__bf16",
            Self::Float80 => "__float80",
            Self::GnuFloat128 => "__float128",
            Self::Int128 => "__int128",
            Self::Asm => "asm",
            Self::GnuAsm => "__asm",
            Self::GnuAsm2 => "__asm__",
            Self::Attribute => "__attribute",
            Self::Attribute2 => "__attribute__",
            Self::GnuInline => "__inline",
            Self::GnuInline2 => "__inline__",
            Self::GnuRestrict => "__restrict",
            Self::GnuRestrict2 => "__restrict__",
            Self::GnuVolatile => "__volatile",
            Self::GnuVolatile2 => "__volatile__",
            Self::GnuConst => "__const",
            Self::GnuConst2 => "__const__",
            Self::GnuSigned => "__signed",
            Self::GnuSigned2 => "__signed__",
            Self::GnuTypeof => "__typeof",
            Self::GnuTypeof2 => "__typeof__",
            Self::Extension => "__extension__",
            Self::GnuAlignof => "__alignof",
            Self::GnuAlignof2 => "__alignof__",
            Self::GnuLabel => "__label__",
            Self::GnuThread => "__thread",
            Self::AutoType => "__auto_type",
            Self::GnuComplex => "__complex",
            Self::GnuComplex2 => "__complex__",
            Self::GnuReal => "__real",
            Self::GnuReal2 => "__real__",
            Self::GnuImag => "__imag",
            Self::GnuImag2 => "__imag__",
            Self::FuncName => "__func__",
            Self::FunctionName => "__FUNCTION__",
            Self::PrettyFunctionName => "__PRETTY_FUNCTION__",
            Self::GnuNull => "__null",
            Self::BuiltinVaList => "__builtin_va_list",
            Self::BuiltinOffsetof => "__builtin_offsetof",
            Self::BuiltinTypesCompatibleP => "__builtin_types_compatible_p",
            Self::BuiltinChooseExpr => "__builtin_choose_expr",
            Self::KernelUser => "__user",
            Self::KernelSpace => "__kernel",
            Self::KernelIomem => "__iomem",
            Self::KernelForce => "__force",
            Self::KernelBitwise => "__bitwise",
            Self::KernelRcu => "__rcu",
            Self::KernelPercpu => "__percpu",
            Self::KernelMustCheck => "__must_check",
            Self::KernelAlwaysInline => "__always_inline",
            Self::KernelInit => "__init",
            Self::KernelExit => "__exit",
            Self::KernelCold => "__cold",
            Self::KernelHot => "__hot",
            Self::KernelPacked => "__packed",
            Self::KernelReadMostly => "__read_mostly",
            Self::KernelMaybeUnused => "__maybe_unused",
            Self::KernelAsmlinkage => "asmlinkage",
        }
    }

    /// Returns `true` if this keyword is a C11/GNU/kernel type qualifier.
    pub const fn is_qualifier(self) -> bool {
        matches!(
            self,
            Self::Const
                | Self::GnuConst
                | Self::GnuConst2
                | Self::Volatile
                | Self::GnuVolatile
                | Self::GnuVolatile2
                | Self::Restrict
                | Self::GnuRestrict
                | Self::GnuRestrict2
                | Self::Atomic
                | Self::KernelUser
                | Self::KernelSpace
                | Self::KernelIomem
                | Self::KernelForce
                | Self::KernelBitwise
                | Self::KernelRcu
                | Self::KernelPercpu
        )
    }

    /// Returns `true` if this keyword is an inline-assembly keyword (`asm`, `__asm`, `__asm__`).
    pub const fn is_asm(self) -> bool {
        matches!(self, Self::Asm | Self::GnuAsm | Self::GnuAsm2)
    }
}

impl fmt::Display for Keyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn test_all_121_keywords_unique_and_roundtrip() {
        assert_eq!(Keyword::ALL.len(), 121);
        let mut seen = BTreeSet::new();
        for kw in Keyword::ALL {
            let s = kw.as_str();
            assert!(seen.insert(s), "duplicate keyword spelling: {s}");
            assert_eq!(Keyword::lookup(s), Some(kw));
        }
    }
}
