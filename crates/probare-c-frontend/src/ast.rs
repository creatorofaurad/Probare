//! Complete ISO C11/C17 + GNU/Clang + Linux kernel Abstract Syntax Tree (AST).

use crate::lexer::{FloatSuffix, IntSuffix, SourceSpan, StrPrefix};

/// Root AST node for a single preprocessed C translation unit.
#[derive(Clone, Debug, PartialEq)]
pub struct TranslationUnit {
    /// Logical source filename.
    pub filename: String,
    /// Top-level declarations, function definitions, static assertions, and preserved pragmas.
    pub items: Vec<ExternalDecl>,
}

/// Top-level item inside a [`TranslationUnit`].
#[derive(Clone, Debug, PartialEq)]
pub enum ExternalDecl {
    /// Function definition with body.
    FunctionDef(FunctionDef),
    /// Global variable, function prototype, struct/union/enum tag, or `typedef` declaration.
    Declaration(Declaration),
    /// Compile-time `_Static_assert(expr, msg)`.
    StaticAssert {
        /// Constant condition expression.
        cond: Expr,
        /// Optional diagnostic message string.
        message: Option<String>,
        /// Source location.
        span: SourceSpan,
    },
    /// Preserved top-level `#pragma` directive (never silently dropped).
    Pragma(PragmaDirective),
    /// File-scope GNU inline assembly `asm("...");`.
    TopLevelAsm {
        /// Assembly template string.
        template: String,
        /// Source location.
        span: SourceSpan,
    },
    /// Stray top-level semicolon `;`.
    Empty(SourceSpan),
}

/// Structured classification of a `#pragma` directive preserved in the AST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PragmaKind {
    /// `#pragma once`
    Once,
    /// `#pragma pack(push, N)`
    PackPush(Option<u32>),
    /// `#pragma pack(pop)`
    PackPop,
    /// `#pragma pack(N)` or `#pragma pack()`
    PackSet(Option<u32>),
    /// `#pragma GCC ...`
    Gcc(String),
    /// `#pragma clang ...` / `#pragma Clang ...`
    Clang(String),
    /// `#pragma STDC ...`
    Stdc(String),
    /// `#pragma unroll [N]` / `#pragma nounroll`
    Unroll(Option<u32>),
    /// Any other vendor or user pragma preserved verbatim.
    Other(String),
}

/// A preserved `#pragma` directive carrying both raw text and structured classification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PragmaDirective {
    /// Raw text following `#pragma`.
    pub raw: String,
    /// Parsed structured kind.
    pub kind: PragmaKind,
    /// Source span of the directive.
    pub span: SourceSpan,
}

impl PragmaDirective {
    /// Parses raw pragma text into a structured [`PragmaDirective`].
    pub fn from_raw(raw: String, span: SourceSpan) -> Self {
        let trimmed = raw.trim();
        let kind = if trimmed == "once" {
            PragmaKind::Once
        } else if let Some(rest) = trimmed.strip_prefix("pack") {
            let inner = rest
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .trim();
            if inner == "pop" || inner.starts_with("pop,") {
                PragmaKind::PackPop
            } else if let Some(after_push) = inner.strip_prefix("push") {
                let n = after_push
                    .trim()
                    .strip_prefix(',')
                    .and_then(|s| s.trim().parse::<u32>().ok());
                PragmaKind::PackPush(n)
            } else if inner.is_empty() {
                PragmaKind::PackSet(None)
            } else {
                PragmaKind::PackSet(inner.parse::<u32>().ok())
            }
        } else if let Some(rest) = trimmed.strip_prefix("GCC") {
            PragmaKind::Gcc(rest.trim().to_string())
        } else if let Some(rest) = trimmed
            .strip_prefix("clang")
            .or_else(|| trimmed.strip_prefix("Clang"))
        {
            PragmaKind::Clang(rest.trim().to_string())
        } else if let Some(rest) = trimmed.strip_prefix("STDC") {
            PragmaKind::Stdc(rest.trim().to_string())
        } else if let Some(rest) = trimmed.strip_prefix("unroll") {
            PragmaKind::Unroll(rest.trim().parse::<u32>().ok())
        } else if trimmed == "nounroll" {
            PragmaKind::Unroll(Some(1))
        } else {
            PragmaKind::Other(trimmed.to_string())
        };
        Self { raw, kind, span }
    }
}

/// Type qualifiers (ISO C11 + GNU + Linux kernel address-space qualifiers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TypeQuals {
    /// `const`
    pub is_const: bool,
    /// `volatile`
    pub is_volatile: bool,
    /// `restrict`
    pub is_restrict: bool,
    /// `_Atomic`
    pub is_atomic: bool,
    /// Linux kernel `__user` address space qualifier.
    pub kernel_user: bool,
    /// Linux kernel `__iomem` address space qualifier.
    pub kernel_iomem: bool,
    /// Linux kernel `__force` cast qualifier.
    pub kernel_force: bool,
    /// Linux kernel `__rcu` pointer qualifier.
    pub kernel_rcu: bool,
    /// Linux kernel `__percpu` address space qualifier.
    pub kernel_percpu: bool,
    /// Linux kernel `__bitwise` endianness qualifier.
    pub kernel_bitwise: bool,
}

impl TypeQuals {
    /// Merges two qualifier sets via logical OR.
    pub fn merge(self, other: Self) -> Self {
        Self {
            is_const: self.is_const || other.is_const,
            is_volatile: self.is_volatile || other.is_volatile,
            is_restrict: self.is_restrict || other.is_restrict,
            is_atomic: self.is_atomic || other.is_atomic,
            kernel_user: self.kernel_user || other.kernel_user,
            kernel_iomem: self.kernel_iomem || other.kernel_iomem,
            kernel_force: self.kernel_force || other.kernel_force,
            kernel_rcu: self.kernel_rcu || other.kernel_rcu,
            kernel_percpu: self.kernel_percpu || other.kernel_percpu,
            kernel_bitwise: self.kernel_bitwise || other.kernel_bitwise,
        }
    }

    /// Returns `true` if no qualifiers are set.
    pub const fn is_empty(self) -> bool {
        !(self.is_const
            || self.is_volatile
            || self.is_restrict
            || self.is_atomic
            || self.kernel_user
            || self.kernel_iomem
            || self.kernel_force
            || self.kernel_rcu
            || self.kernel_percpu
            || self.kernel_bitwise)
    }
}

/// Storage-class specifier on a declaration or function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageClass {
    /// `typedef`
    Typedef,
    /// `extern`
    Extern,
    /// `static`
    Static,
    /// `auto`
    Auto,
    /// `register`
    Register,
    /// `_Thread_local` / `__thread`
    ThreadLocal,
}

/// Parsed GCC/Clang `__attribute__((name(args...)))` or kernel attribute annotation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    /// Canonical attribute name (with surrounding `__` stripped when present).
    pub name: String,
    /// Raw argument text inside `(...)`, if any.
    pub args: Vec<String>,
    /// Source location.
    pub span: SourceSpan,
}

/// Declaration specifiers attached to a declaration or function definition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeclSpec {
    /// Optional storage class (`static`, `extern`, `typedef`, etc.).
    pub storage: Option<StorageClass>,
    /// Whether `inline` / `__always_inline` was specified.
    pub is_inline: bool,
    /// Whether `_Noreturn` / `__attribute__((noreturn))` was specified.
    pub is_noreturn: bool,
    /// Optional explicit alignment (`_Alignas(N)` or `__attribute__((aligned(N)))`).
    pub align_as: Option<u32>,
    /// Collected GCC/Clang/kernel attributes.
    pub attributes: Vec<Attribute>,
    /// Base C type built from type specifiers and qualifiers.
    pub base_type: CType,
}

/// Array dimension specification.
#[derive(Clone, Debug, PartialEq)]
pub enum ArraySize {
    /// Incomplete array `T[]`.
    Incomplete,
    /// Compile-time constant array size `T[N]`.
    Fixed(u64),
    /// Non-constant / VLA expression `T[expr]`.
    Expr(Box<Expr>),
}

/// Struct or union field declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordField {
    /// Field identifier (`None` for anonymous struct/union or padding bitfield).
    pub name: Option<String>,
    /// Field C type.
    pub ty: CType,
    /// Optional bitfield width expression.
    pub bitfield: Option<Expr>,
    /// Source span.
    pub span: SourceSpan,
}

/// Struct or union type definition or forward tag reference.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordDef {
    /// Optional struct/union tag name.
    pub tag: Option<String>,
    /// `Some(fields)` if defined with `{ ... }`, `None` if forward reference `struct Foo`.
    pub fields: Option<Vec<RecordField>>,
    /// Whether `__attribute__((packed))` or `__packed` applies.
    pub is_packed: bool,
    /// Source span.
    pub span: SourceSpan,
}

/// One enumerator constant inside an `enum`.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumVariant {
    /// Enumerator name.
    pub name: String,
    /// Optional explicit initializer expression.
    pub value: Option<Expr>,
    /// Source span.
    pub span: SourceSpan,
}

/// Enum type definition or forward tag reference.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumDef {
    /// Optional enum tag name.
    pub tag: Option<String>,
    /// Enumerator list if `{ ... }` body is present.
    pub variants: Option<Vec<EnumVariant>>,
    /// Source span.
    pub span: SourceSpan,
}

/// Function parameter declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDecl {
    /// Optional parameter identifier.
    pub name: Option<String>,
    /// Parameter type (array parameters decay to pointers during lowering).
    pub ty: CType,
    /// Source span.
    pub span: SourceSpan,
}

/// Complete ISO C11/C17 + GNU/kernel type AST.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CType {
    /// `void`
    Void,
    /// `_Bool` / `bool`
    Bool,
    /// Plain `char`
    Char,
    /// `signed char`
    SChar,
    /// `unsigned char`
    UChar,
    /// `short` / `signed short`
    Short,
    /// `unsigned short`
    UShort,
    /// `int` / `signed int` (default fallback)
    #[default]
    Int,
    /// `unsigned int`
    UInt,
    /// `long` (64-bit on LP64)
    Long,
    /// `unsigned long`
    ULong,
    /// `long long`
    LongLong,
    /// `unsigned long long`
    ULongLong,
    /// `__int128`
    Int128,
    /// `unsigned __int128`
    UInt128,
    /// `float` (32-bit IEEE-754)
    Float,
    /// `double` (64-bit IEEE-754)
    Double,
    /// `long double`
    LongDouble,
    /// `_Complex T`
    Complex(Box<CType>),
    /// `__builtin_va_list`
    VaList,
    /// Pointer `T *quals`
    Pointer {
        /// Pointee type.
        pointee: Box<CType>,
        /// Qualifiers on the pointer itself.
        quals: TypeQuals,
    },
    /// Array `T[size]`
    Array {
        /// Element type.
        elem: Box<CType>,
        /// Array dimension.
        size: ArraySize,
    },
    /// Function type `ret(params..., ...)`
    Function {
        /// Return type.
        ret: Box<CType>,
        /// Parameter declarations.
        params: Vec<ParamDecl>,
        /// Whether trailing `...` variadic arguments are accepted.
        is_variadic: bool,
    },
    /// `struct ...`
    Struct(RecordDef),
    /// `union ...`
    Union(RecordDef),
    /// `enum ...`
    Enum(EnumDef),
    /// Resolved or unresolved `typedef` alias name.
    TypedefName(String),
    /// GNU/C23 `typeof(expr)`.
    TypeofExpr(Box<Expr>),
    /// Type with attached qualifiers.
    Qualified {
        /// Inner type.
        inner: Box<CType>,
        /// Applied qualifiers.
        quals: TypeQuals,
    },
}

impl CType {
    /// Strips outer [`CType::Qualified`] wrappers to inspect the unqualified core type.
    pub fn unqualified(&self) -> &CType {
        match self {
            CType::Qualified { inner, .. } => inner.unqualified(),
            other => other,
        }
    }

    /// Wraps `self` in [`CType::Qualified`] if `quals` is non-empty.
    pub fn with_quals(self, quals: TypeQuals) -> CType {
        if quals.is_empty() {
            self
        } else {
            CType::Qualified {
                inner: Box::new(self),
                quals,
            }
        }
    }
}

/// Complete C function definition.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionDef {
    /// Function name.
    pub name: String,
    /// Declaration specifiers (`static`, `inline`, `_Noreturn`, attributes).
    pub spec: DeclSpec,
    /// Return type.
    pub return_type: CType,
    /// Ordered parameter list.
    pub params: Vec<ParamDecl>,
    /// Whether the function accepts variadic `...` arguments.
    pub is_variadic: bool,
    /// Function body (always a [`Stmt::Compound`]).
    pub body: Stmt,
    /// Source span of the function definition.
    pub span: SourceSpan,
}

/// Single declarator + optional initializer inside a [`Declaration`].
#[derive(Clone, Debug, PartialEq)]
pub struct InitDeclarator {
    /// Declared identifier name.
    pub name: String,
    /// Full derived C type (combining base spec + pointer/array/function wrappers).
    pub ty: CType,
    /// Optional initializer.
    pub init: Option<Initializer>,
    /// Attributes attached specifically to this declarator.
    pub attributes: Vec<Attribute>,
    /// Source span.
    pub span: SourceSpan,
}

/// Variable, typedef, prototype, or tag-only declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Declaration specifiers.
    pub spec: DeclSpec,
    /// Zero or more declarators (zero for standalone `struct Foo { ... };`).
    pub declarators: Vec<InitDeclarator>,
    /// Source span.
    pub span: SourceSpan,
}

/// Initializer for a scalar, array, struct, or union object.
#[derive(Clone, Debug, PartialEq)]
pub enum Initializer {
    /// Single assignment expression initializer.
    Expr(Expr),
    /// Brace-enclosed initializer list `{ item, ... }`.
    List(Vec<InitializerItem>),
}

/// Designator prefix inside a C99/C11 brace initializer (`[idx]` or `.field`).
#[derive(Clone, Debug, PartialEq)]
pub enum Designator {
    /// Array element designator `[expr]` (or GNU range `[lo ... hi]`).
    Index(Expr, Option<Expr>),
    /// Struct/union member designator `.field`.
    Field(String),
}

/// One element inside an [`Initializer::List`].
#[derive(Clone, Debug, PartialEq)]
pub struct InitializerItem {
    /// Optional chain of designators (`{.a[0].b = val}`).
    pub designators: Vec<Designator>,
    /// Initializer value.
    pub init: Initializer,
}

/// Mixed declaration, statement, static assertion, or pragma inside a `{ ... }` compound block.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockItem {
    /// Local declaration.
    Decl(Declaration),
    /// Executable statement.
    Stmt(Stmt),
    /// Local `_Static_assert`.
    StaticAssert {
        /// Constant condition.
        cond: Expr,
        /// Optional message.
        message: Option<String>,
        /// Span.
        span: SourceSpan,
    },
}

/// Initializer clause of a `for (init; cond; step)` statement.
#[derive(Clone, Debug, PartialEq)]
pub enum ForInit {
    /// Expression initializer (`for (i = 0; ...)`).
    Expr(Expr),
    /// C99/C11 declaration initializer (`for (int i = 0; ...)`).
    Decl(Declaration),
}

/// Operand inside a GNU inline assembly statement (`[sym] "constraint" (expr)`).
#[derive(Clone, Debug, PartialEq)]
pub struct AsmOperand {
    /// Optional symbolic operand name (`[out]`).
    pub symbolic_name: Option<String>,
    /// Constraint string (e.g. `"=r"`, `"m"`, `"0"`).
    pub constraint: String,
    /// Bound C expression.
    pub expr: Expr,
}

/// Complete GNU inline assembly statement (`asm [volatile|inline|goto] (...)`).
#[derive(Clone, Debug, PartialEq)]
pub struct AsmStmt {
    /// Whether `volatile` was specified.
    pub is_volatile: bool,
    /// Whether `inline` was specified.
    pub is_inline: bool,
    /// Whether `goto` was specified.
    pub is_goto: bool,
    /// Assembly instruction template string.
    pub template: String,
    /// Output operands.
    pub outputs: Vec<AsmOperand>,
    /// Input operands.
    pub inputs: Vec<AsmOperand>,
    /// Clobber register/memory strings (`"memory"`, `"cc"`, `"eax"`).
    pub clobbers: Vec<String>,
    /// Target labels for `asm goto`.
    pub goto_labels: Vec<String>,
    /// Source span.
    pub span: SourceSpan,
}

/// C11/C17 executable statement AST.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// Compound block `{ item* }`.
    Compound {
        /// Ordered declarations and statements.
        items: Vec<BlockItem>,
        /// Source span.
        span: SourceSpan,
    },
    /// Expression statement `expr;` or null statement `;`.
    Expr {
        /// Optional expression.
        expr: Option<Expr>,
        /// Source span.
        span: SourceSpan,
    },
    /// `if (cond) then_branch [else else_branch]`
    If {
        /// Branch condition.
        cond: Expr,
        /// Taken branch.
        then_branch: Box<Stmt>,
        /// Optional else branch.
        else_branch: Option<Box<Stmt>>,
        /// Source span.
        span: SourceSpan,
    },
    /// `switch (expr) body`
    Switch {
        /// Controlling expression.
        expr: Expr,
        /// Switch body statement.
        body: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `case low [... high]: stmt`
    Case {
        /// Case constant expression (lower bound for GNU range).
        low: Expr,
        /// Optional upper bound for GNU `case lo ... hi:`.
        high: Option<Expr>,
        /// Labeled statement.
        stmt: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `default: stmt`
    Default {
        /// Labeled statement.
        stmt: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `while (cond) body`
    While {
        /// Loop condition.
        cond: Expr,
        /// Loop body.
        body: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `do body while (cond);`
    DoWhile {
        /// Loop body.
        body: Box<Stmt>,
        /// Post-loop condition.
        cond: Expr,
        /// Source span.
        span: SourceSpan,
    },
    /// `for (init; cond; step) body`
    For {
        /// Optional init expression or C99 declaration.
        init: Option<Box<ForInit>>,
        /// Optional loop condition.
        cond: Option<Expr>,
        /// Optional loop increment expression.
        step: Option<Expr>,
        /// Loop body.
        body: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `goto label;`
    Goto {
        /// Target label identifier.
        label: String,
        /// Source span.
        span: SourceSpan,
    },
    /// GNU computed `goto *expr;`
    ComputedGoto {
        /// Label pointer expression.
        target: Expr,
        /// Source span.
        span: SourceSpan,
    },
    /// `label: stmt`
    Label {
        /// Label name.
        name: String,
        /// Labeled statement.
        stmt: Box<Stmt>,
        /// Source span.
        span: SourceSpan,
    },
    /// `break;`
    Break(SourceSpan),
    /// `continue;`
    Continue(SourceSpan),
    /// `return [expr];`
    Return {
        /// Optional return value expression.
        value: Option<Expr>,
        /// Source span.
        span: SourceSpan,
    },
    /// GNU inline assembly statement.
    Asm(AsmStmt),
    /// Preserved statement-level `#pragma` directive.
    Pragma(PragmaDirective),
}

/// Unary operator kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// `+x`
    Plus,
    /// `-x`
    Neg,
    /// `~x`
    BitNot,
    /// `!x`
    LogNot,
    /// `&x`
    AddrOf,
    /// `*x`
    Deref,
    /// `++x`
    PreInc,
    /// `--x`
    PreDec,
    /// `x++`
    PostInc,
    /// `x--`
    PostDec,
    /// `__real x`
    RealPart,
    /// `__imag x`
    ImagPart,
}

/// Binary and compound assignment operator kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `&`
    BitAnd,
    /// `^`
    BitXor,
    /// `|`
    BitOr,
    /// `&&`
    LogAnd,
    /// `||`
    LogOr,
    /// `=`
    Assign,
    /// `+=`
    AddAssign,
    /// `-=`
    SubAssign,
    /// `*=`
    MulAssign,
    /// `/=`
    DivAssign,
    /// `%=`
    RemAssign,
    /// `<<=`
    ShlAssign,
    /// `>>=`
    ShrAssign,
    /// `&=`
    BitAndAssign,
    /// `^=`
    BitXorAssign,
    /// `|=`
    BitOrAssign,
    /// `,`
    Comma,
}

/// One association inside a C11 `_Generic(ctrl, type: expr, default: expr)` selection.
#[derive(Clone, Debug, PartialEq)]
pub struct GenericAssoc {
    /// `Some(ty)` for a typed association, `None` for `default:`.
    pub ty: Option<CType>,
    /// Selected expression.
    pub expr: Expr,
}

/// C11/C17 + GNU expression AST node with exact source span.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// Expression payload.
    pub kind: ExprKind,
    /// Source span.
    pub span: SourceSpan,
}

/// Expression node payload covering all 14 C11 precedence levels and GNU/kernel extensions.
#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// Variable, function, or enumerator identifier.
    Ident(String),
    /// Integer literal.
    IntLit {
        /// Unsigned magnitude.
        value: u128,
        /// Type suffix.
        suffix: IntSuffix,
    },
    /// Floating-point literal.
    FloatLit {
        /// Parsed value.
        value: f64,
        /// Precision suffix.
        suffix: FloatSuffix,
    },
    /// Character literal.
    CharLit(u32),
    /// Narrow or wide string literal (adjacent literals already concatenated).
    StrLit {
        /// Decoded byte payload (excluding trailing NUL).
        bytes: Vec<u8>,
        /// Encoding prefix.
        prefix: StrPrefix,
    },
    /// Unary prefix or postfix operation.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// Binary or assignment operation.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left-hand side.
        lhs: Box<Expr>,
        /// Right-hand side.
        rhs: Box<Expr>,
    },
    /// Conditional ternary expression `cond ? then_expr : else_expr` (or GNU `cond ?: else_expr`).
    Conditional {
        /// Condition.
        cond: Box<Expr>,
        /// Optional then-branch (`None` for GNU Elvis `cond ?: else_expr`).
        then_expr: Option<Box<Expr>>,
        /// Else-branch.
        else_expr: Box<Expr>,
    },
    /// Explicit C type cast `(ty)expr`.
    Cast {
        /// Target C type.
        ty: CType,
        /// Inner expression.
        expr: Box<Expr>,
    },
    /// Function or function-pointer call `callee(args...)`.
    Call {
        /// Callee expression.
        callee: Box<Expr>,
        /// Ordered argument expressions.
        args: Vec<Expr>,
    },
    /// Array subscript `base[index]`.
    Index {
        /// Base pointer or array expression.
        base: Box<Expr>,
        /// Index expression.
        index: Box<Expr>,
    },
    /// Struct/union member access (`base.field` or `base->field`).
    Member {
        /// Base struct/union or pointer expression.
        base: Box<Expr>,
        /// Member field name.
        field: String,
        /// `true` for `->`, `false` for `.`.
        is_arrow: bool,
    },
    /// `sizeof(Type)`
    SizeofType(CType),
    /// `sizeof expr`
    SizeofExpr(Box<Expr>),
    /// `_Alignof(Type)` / `__alignof__(Type)`
    AlignofType(CType),
    /// `__alignof__(expr)`
    AlignofExpr(Box<Expr>),
    /// C99/C11 compound literal `(Type){ init_list }`.
    CompoundLiteral {
        /// Target type.
        ty: CType,
        /// Brace initializer.
        init: Box<Initializer>,
    },
    /// C11 `_Generic(controlling, assoc...)`.
    Generic {
        /// Controlling expression.
        controlling: Box<Expr>,
        /// Ordered type/default associations.
        associations: Vec<GenericAssoc>,
    },
    /// GNU statement expression `({ block_items... })`.
    StmtExpr(Vec<BlockItem>),
    /// `__builtin_offsetof(Type, field_path...)`.
    BuiltinOffsetof {
        /// Target struct/union type.
        ty: CType,
        /// Field access chain.
        fields: Vec<String>,
    },
    /// `__builtin_types_compatible_p(Type1, Type2)`.
    BuiltinTypesCompatibleP(CType, CType),
    /// `__builtin_choose_expr(cond, e1, e2)`.
    BuiltinChooseExpr {
        /// Constant condition.
        cond: Box<Expr>,
        /// True expression.
        then_expr: Box<Expr>,
        /// False expression.
        else_expr: Box<Expr>,
    },
    /// GNU label address `&&label`.
    LabelAddr(String),
}
