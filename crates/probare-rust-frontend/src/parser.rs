//! Rust 2021 parser. Recursive descent for items/types/patterns; Pratt
//! (precedence climbing) for expressions with the normative 14-level table.

use crate::lexer::{Kw, LexError, Span, Token, TokenKind};
use crate::macros::{self, TokenTree};

/// Stable node identity for typecheck/lower side-tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Every parse failure mode.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum RustParseError {
    /// Token did not match expectation; `expected` lists human-readable kinds.
    UnexpectedToken {
        expected: Vec<String>,
        found: TokenKind,
        span: Span,
    },
    /// Delimiter opened, never closed.
    UnclosedDelimiter { open: Span, expected: TokenKind },
    /// Literal not valid in this position (e.g. float pattern).
    InvalidLiteral { span: Span },
    /// Pattern grammar violation (e.g. range in let without bounds).
    InvalidPattern { span: Span, why: String },
    /// Type grammar violation.
    InvalidType { span: Span, why: String },
    /// Syntax recognized but unsupported (feature-gated / reserved).
    UnsupportedSyntax { feature: String, span: Span },
    /// Parser recursion exceeded 256.
    RecursionLimitExceeded { span: Span },
    /// Chained non-associative operator (`a < b < c`, `a..b..c`).
    NonAssociativeChain { span: Span },
    /// Macro expansion failure surfaced into parsing.
    Macro(crate::macros::MacroError),
    /// Lex failure surfaced into parsing.
    Lex(LexError),
}

impl From<LexError> for RustParseError {
    fn from(e: LexError) -> Self {
        RustParseError::Lex(e)
    }
}
impl From<crate::macros::MacroError> for RustParseError {
    fn from(e: crate::macros::MacroError) -> Self {
        RustParseError::Macro(e)
    }
}

/// A parsed compilation unit (one file / one inline module tree).
#[derive(Debug, Clone)]
pub struct RustModule {
    /// Inner attributes (`#![...]`).
    pub attrs: Vec<Attr>,
    /// Top-level items in source order.
    pub items: Vec<Item>,
    /// Whole-file span.
    pub span: Span,
}

/// Attribute `#[path(tokens)]` or inner `#![...]`.
#[derive(Debug, Clone)]
pub struct Attr {
    /// True for `#![...]`.
    pub inner: bool,
    /// Attribute path, e.g. `derive`, `cfg`, `doc`.
    pub path: Path,
    /// Delimited argument tokens (unparsed).
    pub tokens: Vec<TokenTree>,
    /// Span.
    pub span: Span,
}

/// Visibility.
#[derive(Debug, Clone, PartialEq)]
pub enum Vis {
    /// No `pub`.
    Inherited,
    /// `pub`.
    Public,
    /// `pub(crate)`.
    Crate,
    /// `pub(super)`.
    Super,
    /// `pub(in path)`.
    In(Path),
}

/// An item with identity and span.
#[derive(Debug, Clone)]
pub struct Item {
    /// Node identity.
    pub id: NodeId,
    /// Outer attributes (incl. doc comments converted to `#[doc = "..."]`).
    pub attrs: Vec<Attr>,
    /// Item classification.
    pub kind: ItemKind,
    /// Span.
    pub span: Span,
}

/// Every item form.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum ItemKind {
    /// Function definition.
    Fn(FnItem),
    /// Struct (named / tuple / unit).
    Struct {
        vis: Vis,
        name: String,
        generics: Generics,
        kind: StructKind,
    },
    /// Union (weak keyword `union`).
    Union {
        vis: Vis,
        name: String,
        generics: Generics,
        fields: Vec<FieldDef>,
    },
    /// Enum.
    Enum {
        vis: Vis,
        name: String,
        generics: Generics,
        variants: Vec<VariantDef>,
    },
    /// Trait.
    Trait {
        vis: Vis,
        is_unsafe: bool,
        is_auto: bool,
        name: String,
        generics: Generics,
        supertraits: Vec<TypeBound>,
        items: Vec<AssocItem>,
    },
    /// Impl (inherent or trait).
    Impl(ImplItem),
    /// Module (inline body or file declaration).
    Mod {
        vis: Vis,
        name: String,
        body: Option<Vec<Item>>,
    },
    /// Use declaration.
    Use { vis: Vis, tree: UseTree },
    /// `extern crate name as alias;`
    ExternCrate {
        vis: Vis,
        name: String,
        alias: Option<String>,
    },
    /// `extern "ABI" { ... }` block.
    ExternBlock {
        abi: Option<String>,
        is_unsafe: bool,
        items: Vec<Item>,
    },
    /// `const NAME: Ty = expr;`
    Const {
        vis: Vis,
        name: String,
        ty: Ty,
        body: Option<Expr>,
    },
    /// `static [mut] NAME: Ty = expr;`
    Static {
        vis: Vis,
        name: String,
        is_mut: bool,
        ty: Ty,
        body: Option<Expr>,
    },
    /// `type Name = Ty;`
    TypeAlias {
        vis: Vis,
        name: String,
        generics: Generics,
        bounds: Vec<TypeBound>,
        ty: Option<Ty>,
    },
    /// `macro_rules! name { rules }` — captured, expanded by macros module.
    MacroRules(crate::macros::MacroRulesDef),
    /// Item-position macro invocation `name!(...)`.
    MacroCall(MacroInvocation),
    /// Tokens produced by expansion, awaiting re-parse (never survives final AST).
    ExpandedTokens(Vec<Token>),
    /// Recovery placeholder for an item that failed to parse.
    Recovered,
}

/// Function item, all qualifiers explicit.
#[derive(Debug, Clone)]
pub struct FnItem {
    /// Visibility.
    pub vis: Vis,
    /// `const fn`.
    pub is_const: bool,
    /// `async fn`.
    pub is_async: bool,
    /// `unsafe fn`.
    pub is_unsafe: bool,
    /// `extern "ABI"` if present.
    pub abi: Option<String>,
    /// Function name.
    pub name: String,
    /// Generic parameters + where clause.
    pub generics: Generics,
    /// Parameters (patterns include `self` forms).
    pub params: Vec<FnParam>,
    /// Return type (`None` = unit).
    pub ret: Option<Ty>,
    /// Body (`None` = declaration in trait/extern).
    pub body: Option<Block>,
}

/// One function parameter.
#[derive(Debug, Clone)]
pub struct FnParam {
    /// Binding pattern (may be `self`, `&mut self`, or irrefutable pat).
    pub pat: Pat,
    /// Declared type (`self` params carry a synthesized `Ty`).
    pub ty: Ty,
    /// Span.
    pub span: Span,
}

/// Struct body flavor.
#[derive(Debug, Clone)]
pub enum StructKind {
    /// `{ field: Ty, ... }`.
    Named(Vec<FieldDef>),
    /// `(Ty, Ty, ...)` with per-field visibility.
    Tuple(Vec<TupleField>),
    /// Unit struct.
    Unit,
}

/// Named field.
#[derive(Debug, Clone)]
pub struct FieldDef {
    /// Attributes.
    pub attrs: Vec<Attr>,
    /// Visibility.
    pub vis: Vis,
    /// Field name.
    pub name: String,
    /// Field type.
    pub ty: Ty,
    /// Span.
    pub span: Span,
}

/// Tuple-struct field.
#[derive(Debug, Clone)]
pub struct TupleField {
    /// Attributes.
    pub attrs: Vec<Attr>,
    /// Visibility.
    pub vis: Vis,
    /// Field type.
    pub ty: Ty,
    /// Span.
    pub span: Span,
}

/// Enum variant.
#[derive(Debug, Clone)]
pub struct VariantDef {
    /// Attributes.
    pub attrs: Vec<Attr>,
    /// Variant name.
    pub name: String,
    /// Payload shape.
    pub kind: StructKind,
    /// Explicit discriminant `= expr`.
    pub discriminant: Option<Expr>,
    /// Span.
    pub span: Span,
}

/// Trait/impl associated item.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum AssocItem {
    /// Associated function/method.
    Fn(FnItem),
    /// Associated type with bounds and optional default.
    Type {
        name: String,
        generics: Generics,
        bounds: Vec<TypeBound>,
        default: Option<Ty>,
    },
    /// Associated const.
    Const {
        name: String,
        ty: Ty,
        default: Option<Expr>,
    },
    /// Macro invocation in assoc position.
    MacroCall(MacroInvocation),
}

/// Impl block.
#[derive(Debug, Clone)]
pub struct ImplItem {
    /// `unsafe impl`.
    pub is_unsafe: bool,
    /// Trait being implemented; `bool` = negative (`impl !Trait`).
    pub trait_: Option<(bool, Path)>,
    /// Self type.
    pub self_ty: Ty,
    /// Generics + where clause.
    pub generics: Generics,
    /// Associated items.
    pub items: Vec<AssocItem>,
}

/// Use tree (recursive).
#[derive(Debug, Clone)]
pub enum UseTree {
    /// `path` leaf.
    Path(Path),
    /// `path::*`.
    Glob(Path),
    /// `path::{a, b::{c, d}}`.
    Nested(Path, Vec<UseTree>),
    /// `path as name`.
    Rename(Path, String),
}

/// Generic parameter list + where clause.
#[derive(Debug, Clone, Default)]
pub struct Generics {
    /// Parameters in declaration order (lifetimes, then types/consts).
    pub params: Vec<GenericParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Span of `<...>` if present.
    pub span: Option<Span>,
}

/// One generic parameter.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum GenericParam {
    /// `'a: 'b + 'c`.
    Lifetime {
        attrs: Vec<Attr>,
        name: String,
        bounds: Vec<String>,
    },
    /// `T: Bound = Default`.
    Type {
        attrs: Vec<Attr>,
        name: String,
        bounds: Vec<TypeBound>,
        default: Option<Ty>,
    },
    /// `const N: usize` (const generics, incl. `{ expr }` defaults).
    Const {
        attrs: Vec<Attr>,
        name: String,
        ty: Ty,
        default: Option<Expr>,
    },
}

/// Where predicate.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum WherePredicate {
    /// `'a: 'b + 'c`.
    Lifetime { name: String, bounds: Vec<String> },
    /// `[for<'a>] Ty: Bounds` (HRTB on the type).
    Type {
        hrtb_lifetimes: Vec<String>,
        ty: Ty,
        bounds: Vec<TypeBound>,
    },
}

/// A trait bound: `[?] [for<'a>] Path` or a lifetime.
#[derive(Debug, Clone)]
pub struct TypeBound {
    /// `?Sized` relaxed flag.
    pub maybe: bool,
    /// `for<'a, 'b>` binders.
    pub hrtb: Vec<String>,
    /// Bound target: trait path or lifetime name.
    pub target: BoundTarget,
    /// Span.
    pub span: Span,
}

/// Bound target flavor.
#[derive(Debug, Clone)]
pub enum BoundTarget {
    /// Trait path with optional generic args.
    Trait(Path),
    /// Lifetime bound `'a`.
    Lifetime(String),
    /// `use<'a, T>` precise capture (parsed, flagged unsupported).
    Use(Vec<String>),
}

/// A syntactic path `::a::b::<T>::c`.
#[derive(Debug, Clone)]
pub struct Path {
    /// Leading `::`.
    pub leading_colon: bool,
    /// Segments.
    pub segments: Vec<PathSegment>,
    /// Span.
    pub span: Span,
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.leading_colon == other.leading_colon
            && self.segments.len() == other.segments.len()
            && self
                .segments
                .iter()
                .zip(&other.segments)
                .all(|(a, b)| a.ident == b.ident)
    }
}

/// One path segment.
#[derive(Debug, Clone)]
pub struct PathSegment {
    /// Segment identifier (or keyword-like `Self`).
    pub ident: String,
    /// Generic arguments if present.
    pub args: Option<GenericArgs>,
    /// Span.
    pub span: Span,
}

/// Generic argument list flavor.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum GenericArgs {
    /// `<T, 'a, N, Assoc = Ty>` (turbofish in exprs).
    AngleBracketed {
        args: Vec<GenericArg>,
        bindings: Vec<AssocBinding>,
    },
    /// `Fn(A, B) -> C` sugar.
    Parenthesized {
        inputs: Vec<Ty>,
        output: Option<Ty>,
    },
}

/// One generic argument.
#[derive(Debug, Clone)]
pub enum GenericArg {
    /// Lifetime argument.
    Lifetime(String),
    /// Type argument.
    Type(Ty),
    /// Const argument: literal, path, or `{ block }`.
    Const(Box<Expr>),
}

/// Associated-type binding `Assoc = Ty` or `Assoc: Bounds`.
#[derive(Debug, Clone)]
pub struct AssocBinding {
    /// Associated item name.
    pub name: String,
    /// Binding flavor.
    pub kind: AssocBindingKind,
    /// Span.
    pub span: Span,
}

/// Binding flavor.
#[derive(Debug, Clone)]
pub enum AssocBindingKind {
    /// `= Ty`.
    Equal(Ty),
    /// `: Bounds` (associated type bounds).
    Bounds(Vec<TypeBound>),
}

/// A type with identity and span.
#[derive(Debug, Clone)]
pub struct Ty {
    /// Node identity.
    pub id: NodeId,
    /// Type classification.
    pub kind: TyKind,
    /// Span.
    pub span: Span,
}

/// Every Rust 2021 type form.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum TyKind {
    /// Path type incl. primitives, `Self`, generic instantiations.
    Path(Path),
    /// `&'a mut T` / `&'a T`.
    Ref {
        lifetime: Option<String>,
        is_mut: bool,
        inner: Box<Ty>,
    },
    /// `*const T` / `*mut T`.
    RawPtr { is_mut: bool, inner: Box<Ty> },
    /// `[T; N]`.
    Array { elem: Box<Ty>, len: Box<Expr> },
    /// `[T]`.
    Slice(Box<Ty>),
    /// `(A, B)`; `(T,)` tuple; `()` unit.
    Tuple(Vec<Ty>),
    /// `[unsafe] [extern "ABI"] fn(A) -> B` (variadic flag).
    FnPtr {
        is_unsafe: bool,
        abi: Option<String>,
        params: Vec<Ty>,
        ret: Option<Box<Ty>>,
        variadic: bool,
    },
    /// `dyn Trait + 'a`.
    TraitObject {
        bounds: Vec<TypeBound>,
        lifetime: Option<String>,
    },
    /// `impl Trait` (argument/return position).
    ImplTrait { bounds: Vec<TypeBound> },
    /// `for<'a> Ty` HRTB wrapper.
    ForHrtb {
        lifetimes: Vec<String>,
        inner: Box<Ty>,
    },
    /// `_` inferred.
    Infer,
    /// `!` never.
    Never,
    /// Parenthesized type.
    Paren(Box<Ty>),
    /// Type-position macro call.
    MacroCall(MacroInvocation),
    /// Recovery placeholder.
    Recovered,
}

/// A pattern with identity and span.
#[derive(Debug, Clone)]
pub struct Pat {
    /// Node identity.
    pub id: NodeId,
    /// Pattern classification.
    pub kind: PatKind,
    /// Span.
    pub span: Span,
}

/// Binding mode for identifier patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindMode {
    /// `x` / `mut x`.
    ByValue,
    /// `ref x`.
    Ref,
    /// `ref mut x`.
    RefMut,
}

/// Every pattern form.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum PatKind {
    /// `_`.
    Wild,
    /// Literal pattern, `neg` for `-1`.
    Lit { neg: bool, lit: Lit },
    /// `x`, `mut x`, `ref x`, `name @ subpat`.
    Ident {
        mode: BindMode,
        is_mut: bool,
        name: String,
        subpat: Option<Box<Pat>>,
    },
    /// `(a, b, ..)`.
    Tuple(Vec<Pat>),
    /// `Path(a, b)`.
    TupleStruct { path: Path, pats: Vec<Pat> },
    /// `S { f: p, .. }`.
    Struct {
        path: Path,
        fields: Vec<(String, Option<Pat>)>,
        rest: bool,
    },
    /// `&p` / `&mut p`.
    Ref { is_mut: bool, inner: Box<Pat> },
    /// `box p` (feature-gated).
    BoxPat(Box<Pat>),
    /// `[a, mid @ .., b]`.
    Slice {
        front: Vec<Pat>,
        middle: Option<Box<Pat>>,
        back: Vec<Pat>,
    },
    /// `p | q` (leading `|` allowed).
    Or(Vec<Pat>),
    /// `lo..=hi` / `lo..hi` / open ranges.
    Range {
        lo: Option<Box<Pat>>,
        hi: Option<Box<Pat>>,
        inclusive: bool,
    },
    /// Const path pattern.
    ConstPath(Path),
    /// `..` rest.
    Rest,
    /// Pattern-position macro.
    MacroCall(MacroInvocation),
    /// Parenthesized.
    Paren(Box<Pat>),
    /// Recovery placeholder.
    Recovered,
}

/// An expression with identity and span.
#[derive(Debug, Clone)]
pub struct Expr {
    /// Node identity.
    pub id: NodeId,
    /// Expression classification.
    pub kind: ExprKind,
    /// Span.
    pub span: Span,
}

/// Every expression form (40+ kinds).
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum ExprKind {
    Lit(Lit),
    Path(Path),
    Paren(Box<Expr>),
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Assign {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    AssignOp {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Range {
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
    },
    Cast {
        expr: Box<Expr>,
        ty: Ty,
    },
    Ref {
        is_mut: bool,
        expr: Box<Expr>,
    },
    Call {
        func: Box<Expr>,
        args: Vec<Expr>,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        turbofish: Option<GenericArgs>,
        args: Vec<Expr>,
    },
    Field {
        receiver: Box<Expr>,
        name: FieldName,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    ArrayRepeat {
        elem: Box<Expr>,
        count: Box<Expr>,
    },
    StructLit {
        path: Path,
        fields: Vec<(String, Expr)>,
        base: Option<Box<Expr>>,
    },
    If {
        cond: Box<Expr>,
        then_blk: Block,
        else_blk: Option<Box<Expr>>,
    },
    IfLet {
        pat: Pat,
        scrutinee: Box<Expr>,
        then_blk: Block,
        else_blk: Option<Box<Expr>>,
    },
    While {
        label: Option<String>,
        cond: Box<Expr>,
        body: Block,
    },
    WhileLet {
        label: Option<String>,
        pat: Pat,
        scrutinee: Box<Expr>,
        body: Block,
    },
    For {
        label: Option<String>,
        pat: Pat,
        iter: Box<Expr>,
        body: Block,
    },
    Loop {
        label: Option<String>,
        body: Block,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Block(Block),
    UnsafeBlock(Block),
    AsyncBlock {
        is_move: bool,
        body: Block,
    },
    TryBlock(Block),
    ConstBlock(Block),
    Closure {
        is_move: bool,
        is_async: bool,
        params: Vec<FnParam>,
        ret: Option<Ty>,
        body: Box<Expr>,
    },
    Await(Box<Expr>),
    TryOp(Box<Expr>),
    Let {
        pat: Pat,
        init: Option<Box<Expr>>,
        else_blk: Option<Block>,
    },
    Return(Option<Box<Expr>>),
    Break {
        label: Option<String>,
        value: Option<Box<Expr>>,
    },
    Continue {
        label: Option<String>,
    },
    MacroCall(MacroInvocation),
    InlineAsm {
        tokens: Vec<TokenTree>,
    },
    Underscore,
    Recovered,
}

/// Field name: identifier or tuple index.
#[derive(Debug, Clone)]
pub enum FieldName {
    /// Named field.
    Named(String),
    /// Tuple index.
    Index(u32),
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum UnOp {
    Neg,
    Not,
    Deref,
}

/// Binary operators (also used for compound assignment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// A literal with span.
#[derive(Debug, Clone)]
pub struct Lit {
    /// Literal flavor.
    pub kind: LitKind,
    /// Span.
    pub span: Span,
}

/// Literal flavors mirroring lexer output.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum LitKind {
    Int {
        value: u128,
        base: u8,
        suffix: Option<crate::lexer::IntSuffix>,
    },
    Float {
        text: String,
        suffix: Option<crate::lexer::FloatSuffix>,
    },
    Str {
        value: String,
        kind: crate::lexer::StrKind,
    },
    ByteStr {
        value: Vec<u8>,
        kind: crate::lexer::StrKind,
    },
    Char(char),
    Byte(u8),
    Bool(bool),
}

/// A block: statements plus optional tail expression.
#[derive(Debug, Clone)]
pub struct Block {
    /// Node identity.
    pub id: NodeId,
    /// Statements in order.
    pub stmts: Vec<Stmt>,
    /// Tail expression (block value).
    pub tail: Option<Box<Expr>>,
    /// Span.
    pub span: Span,
}

/// A statement.
#[derive(Debug, Clone)]
pub struct Stmt {
    /// Statement classification.
    pub kind: StmtKind,
    /// Span.
    pub span: Span,
}

/// Statement flavors.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum StmtKind {
    Let {
        pat: Pat,
        ty: Option<Ty>,
        init: Option<Expr>,
        else_blk: Option<Block>,
    },
    Item(Item),
    Expr(Expr, bool),
    Empty,
}

/// One match arm.
#[derive(Debug, Clone)]
pub struct MatchArm {
    /// Attributes (incl. cfg).
    pub attrs: Vec<Attr>,
    /// Pattern (or-patterns flattened into `PatKind::Or`).
    pub pat: Pat,
    /// `if guard`.
    pub guard: Option<Expr>,
    /// Arm body.
    pub body: Expr,
    /// Span.
    pub span: Span,
}

/// Macro invocation `path!(delimited tokens)`.
#[derive(Debug, Clone)]
pub struct MacroInvocation {
    /// Macro path.
    pub path: Path,
    /// Delimiter used.
    pub delim: macros::Delim,
    /// Argument token trees.
    pub tokens: Vec<TokenTree>,
    /// Span.
    pub span: Span,
}

/// Path parsing context for disambiguating turbofish vs `Fn(...) -> R` sugar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathCtx {
    Expr,
    Type,
    Pattern,
    Plain,
}

/// The parser: token cursor, depth guards, diagnostics, node counter.
pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    depth: u32,
    next_id: u32,
    /// Struct literals forbidden in scrutinee position (`if`/`while`/`for`/`match` head).
    no_struct_literal: bool,
    /// Collected hard errors (recovery continues).
    pub errors: Vec<RustParseError>,
}

/// Re-parse `ExpandedTokens` items after macro expansion (called from `lib.rs`).
pub fn reparse_expanded_items(module: RustModule) -> Result<RustModule, RustParseError> {
    let mut out = Vec::with_capacity(module.items.len());
    for item in module.items {
        match item.kind {
            ItemKind::ExpandedTokens(mut toks) => {
                if !matches!(toks.last().map(|t| &t.kind), Some(TokenKind::Eof)) {
                    toks.push(Token {
                        kind: TokenKind::Eof,
                        span: item.span,
                        text: String::new(),
                    });
                }
                let mut p = Parser::new(toks);
                let sub = p.parse_module();
                if let Some(e) = p.errors.into_iter().next() {
                    return Err(e);
                }
                out.extend(sub.items);
            }
            ItemKind::Mod {
                vis,
                name,
                body: Some(inner),
            } => {
                let reparsed = reparse_expanded_items(RustModule {
                    attrs: Vec::new(),
                    items: inner,
                    span: item.span,
                })?;
                out.push(Item {
                    id: item.id,
                    attrs: item.attrs,
                    kind: ItemKind::Mod {
                        vis,
                        name,
                        body: Some(reparsed.items),
                    },
                    span: item.span,
                });
            }
            _ => out.push(item),
        }
    }
    Ok(RustModule {
        attrs: module.attrs,
        items: out,
        span: module.span,
    })
}

impl Parser {
    /// Construct from a token vector (guaranteed non-empty via sentinel Eof).
    pub fn new(mut toks: Vec<Token>) -> Parser {
        if !matches!(toks.last().map(|t| &t.kind), Some(TokenKind::Eof)) {
            toks.push(Token {
                kind: TokenKind::Eof,
                span: Span::default(),
                text: String::new(),
            });
        }
        Parser {
            toks,
            pos: 0,
            depth: 0,
            next_id: 0,
            no_struct_literal: false,
            errors: Vec::new(),
        }
    }

    pub(crate) fn pos(&self) -> usize {
        self.pos
    }
    pub(crate) fn peek_public(&self) -> &TokenKind {
        self.peek()
    }
    pub(crate) fn bump_public(&mut self) -> Token {
        self.bump()
    }
    pub(crate) fn expect_public(&mut self, k: &TokenKind) -> Result<Token, ()> {
        self.expect(k)
    }
    pub(crate) fn peek_span_public(&self) -> Span {
        self.span()
    }
    pub(crate) fn parse_stmt_public(&mut self) -> Result<Option<Stmt>, ()> {
        self.parse_stmt()
    }
    pub(crate) fn parse_item_public(&mut self) -> Option<Item> {
        self.parse_item()
    }
    pub(crate) fn parse_path_public(&mut self) -> Result<Path, ()> {
        self.parse_path_ctx(PathCtx::Plain)
    }
    pub(crate) fn parse_vis_public(&mut self) -> Vis {
        self.parse_vis()
    }
    pub(crate) fn parse_expr_public(&mut self) -> Result<Expr, ()> {
        self.parse_expr(0)
    }

    fn fresh(&mut self) -> NodeId {
        let id = self.next_id;
        self.next_id += 1;
        NodeId(id)
    }
    fn peek(&self) -> &TokenKind {
        &self.toks[self.pos.min(self.toks.len() - 1)].kind
    }
    fn peek_at(&self, n: usize) -> &TokenKind {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].kind
    }
    fn span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }
    fn bump(&mut self) -> Token {
        let idx = self.pos.min(self.toks.len() - 1);
        let t = self.toks[idx].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn at(&self, k: &TokenKind) -> bool {
        self.peek() == k
    }
    fn at_kw(&self, k: Kw) -> bool {
        self.peek() == &TokenKind::Kw(k)
    }
    fn eat(&mut self, k: &TokenKind) -> bool {
        if self.at(k) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn eat_kw(&mut self, k: Kw) -> bool {
        if self.at_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, k: &TokenKind) -> Result<Token, ()> {
        if self.at(k) {
            Ok(self.bump())
        } else {
            self.errors.push(RustParseError::UnexpectedToken {
                expected: vec![format!("{k:?}")],
                found: self.peek().clone(),
                span: self.span(),
            });
            Err(())
        }
    }

    fn ident(&mut self) -> Result<String, ()> {
        match self.peek().clone() {
            TokenKind::Ident(s) | TokenKind::RawIdent(s) => {
                self.bump();
                Ok(s)
            }
            TokenKind::Kw(Kw::Union) | TokenKind::Kw(Kw::MacroRules) => {
                let t = self.bump();
                Ok(t.text)
            }
            _ => {
                self.errors.push(RustParseError::UnexpectedToken {
                    expected: vec!["identifier".into()],
                    found: self.peek().clone(),
                    span: self.span(),
                });
                Err(())
            }
        }
    }

    /// Depth guard: every recursive entry point calls this. Limit 256.
    fn enter(&mut self) -> Result<(), ()> {
        self.depth += 1;
        if self.depth > 256 {
            self.errors.push(RustParseError::RecursionLimitExceeded { span: self.span() });
            self.depth -= 1;
            return Err(());
        }
        Ok(())
    }
    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Error recovery: advance to `;`, matching `}`, or an item-start keyword.
    fn synchronize(&mut self) {
        let mut brace_depth = 0i32;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::Semi if brace_depth == 0 => {
                    self.bump();
                    return;
                }
                TokenKind::LBrace => {
                    brace_depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if brace_depth == 0 {
                        return;
                    }
                    brace_depth -= 1;
                    self.bump();
                    if brace_depth == 0 {
                        return;
                    }
                }
                TokenKind::Kw(
                    Kw::Fn
                    | Kw::Struct
                    | Kw::Enum
                    | Kw::Impl
                    | Kw::Mod
                    | Kw::Use
                    | Kw::Trait
                    | Kw::Const
                    | Kw::Static
                    | Kw::Type,
                ) if brace_depth == 0 => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Parse a full module: inner attrs, then items until Eof.
    pub fn parse_module(&mut self) -> RustModule {
        let start = self.span();
        let attrs = self.parse_attrs(true);
        let mut items = Vec::new();
        while !self.at(&TokenKind::Eof) {
            let before = self.pos;
            match self.parse_item() {
                Some(item) => items.push(item),
                None => self.synchronize(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        let span = start.to(self.span());
        RustModule { attrs, items, span }
    }

    fn parse_attrs(&mut self, inner_only: bool) -> Vec<Attr> {
        let mut out = Vec::new();
        loop {
            match (self.peek(), self.peek_at(1)) {
                (TokenKind::Pound, TokenKind::Not) if inner_only => {}
                (TokenKind::Pound, TokenKind::LBracket) if !inner_only => {}
                (TokenKind::DocComment { inner, .. }, _) if *inner == inner_only => {
                    let t = self.bump();
                    let (is_inner, raw_text) = match t.kind {
                        TokenKind::DocComment { inner, text } => (inner, text),
                        _ => (false, String::new()),
                    };
                    let doc_body = raw_text
                        .trim_start_matches("///")
                        .trim_start_matches("//!")
                        .trim_start_matches("/**")
                        .trim_start_matches("/*!")
                        .trim_end_matches("*/")
                        .trim()
                        .to_string();
                    let eq_tok = Token {
                        kind: TokenKind::Eq,
                        span: t.span,
                        text: "=".to_string(),
                    };
                    let str_tok = Token {
                        kind: TokenKind::Str {
                            value: doc_body.clone(),
                            kind: crate::lexer::StrKind::Normal,
                        },
                        span: t.span,
                        text: format!("\"{doc_body}\""),
                    };
                    out.push(Attr {
                        inner: is_inner,
                        path: Path::simple("doc", t.span),
                        tokens: vec![TokenTree::Leaf(eq_tok), TokenTree::Leaf(str_tok)],
                        span: t.span,
                    });
                    continue;
                }
                _ => break,
            }
            let start = self.span();
            let inner = self.eat(&TokenKind::Pound) && self.eat(&TokenKind::Not);
            if self.expect(&TokenKind::LBracket).is_err() {
                self.synchronize();
                break;
            }
            let path = self
                .parse_path_ctx(PathCtx::Plain)
                .unwrap_or_else(|_| Path::simple("?", start));
            let tokens = macros::capture_delimited_until(self, &TokenKind::RBracket);
            let _ = self.expect(&TokenKind::RBracket);
            out.push(Attr {
                inner,
                path,
                tokens,
                span: start.to(self.span()),
            });
        }
        out
    }

    fn parse_vis(&mut self) -> Vis {
        if !self.eat_kw(Kw::Pub) {
            return Vis::Inherited;
        }
        if self.eat(&TokenKind::LParen) {
            let v = match self.peek() {
                TokenKind::Kw(Kw::Crate) => {
                    self.bump();
                    Vis::Crate
                }
                TokenKind::Kw(Kw::Super) => {
                    self.bump();
                    Vis::Super
                }
                TokenKind::Kw(Kw::In) => {
                    self.bump();
                    Vis::In(
                        self.parse_path_ctx(PathCtx::Plain)
                            .unwrap_or_else(|_| Path::simple("?", self.span())),
                    )
                }
                TokenKind::Kw(Kw::SelfLower) => {
                    self.bump();
                    Vis::Inherited
                }
                _ => Vis::Public,
            };
            let _ = self.expect(&TokenKind::RParen);
            v
        } else {
            Vis::Public
        }
    }

    /// Item dispatch: every item keyword arm listed.
    fn parse_item(&mut self) -> Option<Item> {
        self.enter().ok()?;
        let start = self.span();
        let attrs = self.parse_attrs(false);
        let vis = self.parse_vis();
        // Contextual `default` specialization qualifier (parsed and flagged unsupported).
        if matches!(self.peek(), TokenKind::Ident(s) if s == "default")
            && matches!(
                self.peek_at(1),
                TokenKind::Kw(Kw::Fn | Kw::Const | Kw::Type | Kw::Async | Kw::Unsafe)
            )
        {
            let dspan = self.span();
            self.bump();
            self.errors.push(RustParseError::UnsupportedSyntax {
                feature: "specialization".into(),
                span: dspan,
            });
        }
        // Contextual `auto trait`.
        if matches!(self.peek(), TokenKind::Ident(s) if s == "auto")
            && self.peek_at(1) == &TokenKind::Kw(Kw::Trait)
        {
            self.bump();
            let kind = self.parse_trait(vis, false, true).ok();
            self.leave();
            return kind.map(|kind| Item {
                id: self.fresh(),
                attrs,
                kind,
                span: start.to(self.span()),
            });
        }
        let kind = match self.peek() {
            TokenKind::Kw(Kw::Fn) => self.parse_fn(vis, false, false, false, None).ok().map(ItemKind::Fn),
            TokenKind::Kw(Kw::Const) => {
                self.bump();
                if self.at_kw(Kw::Fn) {
                    self.parse_fn(vis, true, false, false, None).ok().map(ItemKind::Fn)
                } else if self.at_kw(Kw::Unsafe) {
                    self.bump();
                    self.parse_fn(vis, true, false, true, None).ok().map(ItemKind::Fn)
                } else {
                    self.parse_const_static(vis, false).ok()
                }
            }
            TokenKind::Kw(Kw::Async) => {
                self.bump();
                if self.at_kw(Kw::Unsafe) {
                    self.bump();
                    self.parse_fn(vis, false, true, true, None).ok().map(ItemKind::Fn)
                } else {
                    self.parse_fn(vis, false, true, false, None).ok().map(ItemKind::Fn)
                }
            }
            TokenKind::Kw(Kw::Unsafe) => {
                self.bump();
                match self.peek() {
                    TokenKind::Kw(Kw::Fn) => self.parse_fn(vis, false, false, true, None).ok().map(ItemKind::Fn),
                    TokenKind::Kw(Kw::Impl) => self.parse_impl(true).ok(),
                    TokenKind::Kw(Kw::Trait) => self.parse_trait(vis, true, false).ok(),
                    TokenKind::Kw(Kw::Extern) => self.parse_extern_block(true).ok(),
                    _ => {
                        self.errors.push(RustParseError::UnexpectedToken {
                            expected: vec!["fn/impl/trait/extern".into()],
                            found: self.peek().clone(),
                            span: self.span(),
                        });
                        None
                    }
                }
            }
            TokenKind::Kw(Kw::Extern) => {
                self.bump();
                if self.at_kw(Kw::Crate) {
                    self.parse_extern_crate(vis).ok()
                } else {
                    let abi = match self.peek() {
                        TokenKind::Str { .. } => Some(self.bump().text),
                        _ => None,
                    };
                    if self.at(&TokenKind::LBrace) {
                        self.parse_extern_block_body(false, abi).ok()
                    } else {
                        self.parse_fn(vis, false, false, false, abi).ok().map(ItemKind::Fn)
                    }
                }
            }
            TokenKind::Kw(Kw::Struct) => self.parse_struct(vis).ok(),
            TokenKind::Kw(Kw::Union) if matches!(self.peek_at(1), TokenKind::Ident(_) | TokenKind::RawIdent(_)) => {
                self.parse_union(vis).ok()
            }
            TokenKind::Kw(Kw::Enum) => self.parse_enum(vis).ok(),
            TokenKind::Kw(Kw::Trait) => self.parse_trait(vis, false, false).ok(),
            TokenKind::Kw(Kw::Impl) => self.parse_impl(false).ok(),
            TokenKind::Kw(Kw::Mod) => self.parse_mod(vis).ok(),
            TokenKind::Kw(Kw::Use) => self.parse_use(vis).ok(),
            TokenKind::Kw(Kw::Static) => self.parse_const_static(vis, true).ok(),
            TokenKind::Kw(Kw::Type) => self.parse_type_alias(vis).ok(),
            TokenKind::Kw(Kw::MacroRules) => self.parse_macro_rules().ok(),
            TokenKind::Ident(_) | TokenKind::RawIdent(_) | TokenKind::PathSep => {
                self.parse_item_macro(vis).ok()
            }
            _ => {
                self.errors.push(RustParseError::UnexpectedToken {
                    expected: vec!["item".into()],
                    found: self.peek().clone(),
                    span: self.span(),
                });
                None
            }
        };
        self.leave();
        kind.map(|kind| Item {
            id: self.fresh(),
            attrs,
            kind,
            span: start.to(self.span()),
        })
    }

    /// Parse a self parameter (`self`, `mut self`, `&self`, `&'a self`, `&mut self`, `&'a mut self`, `self: Ty`).
    fn try_parse_self_param(&mut self) -> Result<Option<FnParam>, ()> {
        let start = self.span();
        match (self.peek().clone(), self.peek_at(1).clone()) {
            // `&self`, `&mut self`, `&'a self`, `&'a mut self`
            (TokenKind::And, TokenKind::Kw(Kw::SelfLower))
            | (TokenKind::And, TokenKind::Kw(Kw::Mut))
            | (TokenKind::And, TokenKind::Lifetime(_)) => {
                let save = self.pos;
                self.bump(); // &
                let lifetime = match self.peek().clone() {
                    TokenKind::Lifetime(l) => {
                        self.bump();
                        Some(l)
                    }
                    _ => None,
                };
                let is_mut = self.eat_kw(Kw::Mut);
                if self.eat_kw(Kw::SelfLower) {
                    let span = start.to(self.span());
                    let self_ty = Ty {
                        id: self.fresh(),
                        kind: TyKind::Path(Path::simple("Self", span)),
                        span,
                    };
                    let ref_ty = Ty {
                        id: self.fresh(),
                        kind: TyKind::Ref {
                            lifetime,
                            is_mut,
                            inner: Box::new(self_ty),
                        },
                        span,
                    };
                    let pat = Pat {
                        id: self.fresh(),
                        kind: PatKind::Ident {
                            mode: BindMode::ByValue,
                            is_mut: false,
                            name: "self".into(),
                            subpat: None,
                        },
                        span,
                    };
                    return Ok(Some(FnParam {
                        pat,
                        ty: ref_ty,
                        span,
                    }));
                }
                self.pos = save;
                Ok(None)
            }
            (TokenKind::Kw(Kw::SelfLower), _) => {
                self.bump();
                let ty = if self.eat(&TokenKind::Colon) {
                    self.parse_ty()?
                } else {
                    Ty {
                        id: self.fresh(),
                        kind: TyKind::Path(Path::simple("Self", start)),
                        span: start,
                    }
                };
                let span = start.to(ty.span);
                let pat = Pat {
                    id: self.fresh(),
                    kind: PatKind::Ident {
                        mode: BindMode::ByValue,
                        is_mut: false,
                        name: "self".into(),
                        subpat: None,
                    },
                    span: start,
                };
                Ok(Some(FnParam { pat, ty, span }))
            }
            (TokenKind::Kw(Kw::Mut), TokenKind::Kw(Kw::SelfLower)) => {
                self.bump();
                self.bump();
                let ty = if self.eat(&TokenKind::Colon) {
                    self.parse_ty()?
                } else {
                    Ty {
                        id: self.fresh(),
                        kind: TyKind::Path(Path::simple("Self", start)),
                        span: start,
                    }
                };
                let span = start.to(ty.span);
                let pat = Pat {
                    id: self.fresh(),
                    kind: PatKind::Ident {
                        mode: BindMode::ByValue,
                        is_mut: true,
                        name: "self".into(),
                        subpat: None,
                    },
                    span: start,
                };
                Ok(Some(FnParam { pat, ty, span }))
            }
            _ => Ok(None),
        }
    }

    fn parse_fn(
        &mut self,
        vis: Vis,
        is_const: bool,
        is_async: bool,
        is_unsafe: bool,
        abi: Option<String>,
    ) -> Result<FnItem, ()> {
        self.expect(&TokenKind::Kw(Kw::Fn))?;
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
            let _ = self.parse_attrs(false);
            if params.is_empty() {
                if let Some(sp) = self.try_parse_self_param()? {
                    params.push(sp);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    continue;
                }
            }
            if self.eat(&TokenKind::DotDotDot) {
                break;
            }
            let pat = self.parse_pat_single()?;
            self.expect(&TokenKind::Colon)?;
            let ty = self.parse_ty()?;
            let span = pat.span.to(ty.span);
            params.push(FnParam { pat, ty, span });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        let ret = if self.eat(&TokenKind::RArrow) {
            Some(self.parse_ty()?)
        } else {
            None
        };
        let where_more = self.parse_where();
        generics.where_clause.extend(where_more);
        let body = if self.at(&TokenKind::LBrace) {
            Some(self.parse_block()?)
        } else {
            self.expect(&TokenKind::Semi)?;
            None
        };
        Ok(FnItem {
            vis,
            is_const,
            is_async,
            is_unsafe,
            abi,
            name,
            generics,
            params,
            ret,
            body,
        })
    }

    fn parse_struct(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Struct))?;
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        let where_clause = self.parse_where();
        generics.where_clause.extend(where_clause);
        let kind = if self.eat(&TokenKind::LBrace) {
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                let fstart = self.span();
                let attrs = self.parse_attrs(false);
                let fvis = self.parse_vis();
                let fname = self.ident()?;
                self.expect(&TokenKind::Colon)?;
                let ty = self.parse_ty()?;
                fields.push(FieldDef {
                    attrs,
                    vis: fvis,
                    name: fname,
                    span: fstart.to(ty.span),
                    ty,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace)?;
            StructKind::Named(fields)
        } else if self.eat(&TokenKind::LParen) {
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                let fstart = self.span();
                let attrs = self.parse_attrs(false);
                let fvis = self.parse_vis();
                let ty = self.parse_ty()?;
                fields.push(TupleField {
                    attrs,
                    vis: fvis,
                    span: fstart.to(ty.span),
                    ty,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RParen)?;
            let w = self.parse_where();
            generics.where_clause.extend(w);
            self.expect(&TokenKind::Semi)?;
            StructKind::Tuple(fields)
        } else {
            self.expect(&TokenKind::Semi)?;
            StructKind::Unit
        };
        Ok(ItemKind::Struct {
            vis,
            name,
            generics,
            kind,
        })
    }

    fn parse_union(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.bump(); // union (weak kw)
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        let w = self.parse_where();
        generics.where_clause.extend(w);
        self.expect(&TokenKind::LBrace)?;
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let fstart = self.span();
            let attrs = self.parse_attrs(false);
            let fvis = self.parse_vis();
            let fname = self.ident()?;
            self.expect(&TokenKind::Colon)?;
            let ty = self.parse_ty()?;
            fields.push(FieldDef {
                attrs,
                vis: fvis,
                name: fname,
                span: fstart.to(ty.span),
                ty,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(ItemKind::Union {
            vis,
            name,
            generics,
            fields,
        })
    }

    fn parse_enum(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Enum))?;
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        let w = self.parse_where();
        generics.where_clause.extend(w);
        self.expect(&TokenKind::LBrace)?;
        let mut variants = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let attrs = self.parse_attrs(false);
            let vstart = self.span();
            let vname = self.ident()?;
            let kind = if self.eat(&TokenKind::LBrace) {
                let mut fs = Vec::new();
                while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                    let fstart = self.span();
                    let fa = self.parse_attrs(false);
                    let fvis = self.parse_vis();
                    let n = self.ident()?;
                    self.expect(&TokenKind::Colon)?;
                    let t = self.parse_ty()?;
                    fs.push(FieldDef {
                        attrs: fa,
                        vis: fvis,
                        name: n,
                        span: fstart.to(t.span),
                        ty: t,
                    });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                StructKind::Named(fs)
            } else if self.eat(&TokenKind::LParen) {
                let mut fs = Vec::new();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    let fstart = self.span();
                    let fa = self.parse_attrs(false);
                    let fvis = self.parse_vis();
                    let t = self.parse_ty()?;
                    fs.push(TupleField {
                        attrs: fa,
                        vis: fvis,
                        span: fstart.to(t.span),
                        ty: t,
                    });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen)?;
                StructKind::Tuple(fs)
            } else {
                StructKind::Unit
            };
            let discriminant = if self.eat(&TokenKind::Eq) {
                Some(self.parse_expr(0)?)
            } else {
                None
            };
            variants.push(VariantDef {
                attrs,
                name: vname,
                kind,
                discriminant,
                span: vstart.to(self.span()),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(ItemKind::Enum {
            vis,
            name,
            generics,
            variants,
        })
    }

    fn parse_assoc_items(&mut self) -> Vec<AssocItem> {
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let before = self.pos;
            match self.parse_item() {
                Some(Item {
                    kind: ItemKind::Fn(f),
                    ..
                }) => items.push(AssocItem::Fn(f)),
                Some(Item {
                    kind:
                        ItemKind::TypeAlias {
                            name: n,
                            generics: g,
                            bounds,
                            ty,
                            ..
                        },
                    ..
                }) => {
                    if !g.params.is_empty() {
                        self.errors.push(RustParseError::UnsupportedSyntax {
                            feature: "generic_associated_types".into(),
                            span: g.span.unwrap_or_else(|| self.span()),
                        });
                    }
                    items.push(AssocItem::Type {
                        name: n,
                        generics: g,
                        bounds,
                        default: ty,
                    });
                }
                Some(Item {
                    kind:
                        ItemKind::Const {
                            name: n, ty, body, ..
                        },
                    ..
                }) => items.push(AssocItem::Const {
                    name: n,
                    ty,
                    default: body,
                }),
                Some(Item {
                    kind: ItemKind::MacroCall(m),
                    ..
                }) => items.push(AssocItem::MacroCall(m)),
                Some(other) => {
                    self.errors.push(RustParseError::UnexpectedToken {
                        expected: vec!["assoc item".into()],
                        found: self.peek().clone(),
                        span: other.span,
                    });
                    self.synchronize();
                }
                None => self.synchronize(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        items
    }

    fn parse_trait(&mut self, vis: Vis, is_unsafe: bool, is_auto: bool) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Trait))?;
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        let mut supertraits = Vec::new();
        if self.eat(&TokenKind::Colon) {
            while !self.at(&TokenKind::LBrace) && !self.at_kw(Kw::Where) && !self.at(&TokenKind::Eof)
            {
                supertraits.push(self.parse_bound()?);
                if !self.eat(&TokenKind::Plus) {
                    break;
                }
            }
        }
        let where_more = self.parse_where();
        generics.where_clause.extend(where_more);
        self.expect(&TokenKind::LBrace)?;
        let items = self.parse_assoc_items();
        self.expect(&TokenKind::RBrace)?;
        Ok(ItemKind::Trait {
            vis,
            is_unsafe,
            is_auto,
            name,
            generics,
            supertraits,
            items,
        })
    }

    fn parse_impl(&mut self, is_unsafe: bool) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Impl))?;
        let mut generics = self.parse_generics();
        let negative = self.eat(&TokenKind::Not);
        let first_ty = self.parse_ty()?;
        let (trait_, self_ty) = if self.eat_kw(Kw::For) {
            let path = match first_ty.kind {
                TyKind::Path(p) => p,
                _ => {
                    self.errors.push(RustParseError::InvalidType {
                        span: first_ty.span,
                        why: "trait path".into(),
                    });
                    Path::simple("?", first_ty.span)
                }
            };
            (Some((negative, path)), self.parse_ty()?)
        } else {
            (None, first_ty)
        };
        let where_more = self.parse_where();
        generics.where_clause.extend(where_more);
        self.expect(&TokenKind::LBrace)?;
        let items = self.parse_assoc_items();
        self.expect(&TokenKind::RBrace)?;
        Ok(ItemKind::Impl(ImplItem {
            is_unsafe,
            trait_,
            self_ty,
            generics,
            items,
        }))
    }

    fn parse_mod(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Mod))?;
        let name = self.ident()?;
        let body = if self.eat(&TokenKind::LBrace) {
            let _ = self.parse_attrs(true);
            let mut items = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                let before = self.pos;
                match self.parse_item() {
                    Some(i) => items.push(i),
                    None => self.synchronize(),
                }
                if self.pos == before {
                    self.bump();
                }
            }
            self.expect(&TokenKind::RBrace)?;
            Some(items)
        } else {
            self.expect(&TokenKind::Semi)?;
            None
        };
        Ok(ItemKind::Mod { vis, name, body })
    }

    fn parse_use(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Use))?;
        let tree = self.parse_use_tree()?;
        self.expect(&TokenKind::Semi)?;
        Ok(ItemKind::Use { vis, tree })
    }

    fn parse_use_tree(&mut self) -> Result<UseTree, ()> {
        self.enter()?;
        let start = self.span();
        if self.eat(&TokenKind::Star) {
            self.leave();
            return Ok(UseTree::Glob(Path {
                leading_colon: false,
                segments: Vec::new(),
                span: start,
            }));
        }
        if self.eat(&TokenKind::LBrace) {
            let mut subs = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                subs.push(self.parse_use_tree()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace)?;
            self.leave();
            return Ok(UseTree::Nested(
                Path {
                    leading_colon: false,
                    segments: Vec::new(),
                    span: start,
                },
                subs,
            ));
        }
        let path = self.parse_path_ctx(PathCtx::Plain)?;
        let tree = if self.eat(&TokenKind::PathSep) {
            if self.eat(&TokenKind::Star) {
                UseTree::Glob(path)
            } else if self.eat(&TokenKind::LBrace) {
                let mut subs = Vec::new();
                while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                    subs.push(self.parse_use_tree()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                UseTree::Nested(path, subs)
            } else {
                self.leave();
                return Err(());
            }
        } else if self.eat_kw(Kw::As) {
            let alias = self.ident()?;
            UseTree::Rename(path, alias)
        } else {
            UseTree::Path(path)
        };
        self.leave();
        Ok(tree)
    }

    fn parse_extern_crate(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Crate))?;
        let name = self.ident()?;
        let alias = if self.eat_kw(Kw::As) {
            Some(self.ident()?)
        } else {
            None
        };
        self.expect(&TokenKind::Semi)?;
        Ok(ItemKind::ExternCrate { vis, name, alias })
    }

    fn parse_extern_block(&mut self, is_unsafe: bool) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Extern))?;
        let abi = match self.peek() {
            TokenKind::Str { .. } => Some(self.bump().text),
            _ => None,
        };
        self.parse_extern_block_body(is_unsafe, abi)
    }

    fn parse_extern_block_body(&mut self, is_unsafe: bool, abi: Option<String>) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::LBrace)?;
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let before = self.pos;
            match self.parse_item() {
                Some(i) => items.push(i),
                None => self.synchronize(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(ItemKind::ExternBlock {
            abi,
            is_unsafe,
            items,
        })
    }

    fn parse_const_static(&mut self, vis: Vis, is_static: bool) -> Result<ItemKind, ()> {
        if is_static {
            self.expect(&TokenKind::Kw(Kw::Static))?;
        }
        let is_mut = is_static && self.eat_kw(Kw::Mut);
        let name = self.ident()?;
        self.expect(&TokenKind::Colon)?;
        let ty = self.parse_ty()?;
        let body = if self.eat(&TokenKind::Eq) {
            Some(self.parse_expr(0)?)
        } else {
            None
        };
        self.expect(&TokenKind::Semi)?;
        Ok(if is_static {
            ItemKind::Static {
                vis,
                name,
                is_mut,
                ty,
                body,
            }
        } else {
            ItemKind::Const {
                vis,
                name,
                ty,
                body,
            }
        })
    }

    fn parse_type_alias(&mut self, vis: Vis) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Type))?;
        let name = self.ident()?;
        let mut generics = self.parse_generics();
        let mut bounds = Vec::new();
        if self.eat(&TokenKind::Colon) {
            loop {
                bounds.push(self.parse_bound()?);
                if !self.eat(&TokenKind::Plus) {
                    break;
                }
            }
        }
        let where_more = self.parse_where();
        generics.where_clause.extend(where_more);
        let ty = if self.eat(&TokenKind::Eq) {
            Some(self.parse_ty()?)
        } else {
            None
        };
        self.expect(&TokenKind::Semi)?;
        Ok(ItemKind::TypeAlias {
            vis,
            name,
            generics,
            bounds,
            ty,
        })
    }

    fn parse_macro_rules(&mut self) -> Result<ItemKind, ()> {
        self.expect(&TokenKind::Kw(Kw::MacroRules))?;
        self.expect(&TokenKind::Not)?;
        let name = self.ident()?;
        let def = macros::parse_rules_body(self, name)?;
        let _ = self.eat(&TokenKind::Semi);
        Ok(ItemKind::MacroRules(def))
    }

    fn parse_item_macro(&mut self, _vis: Vis) -> Result<ItemKind, ()> {
        let start = self.span();
        let path = self.parse_path_ctx(PathCtx::Plain)?;
        self.expect(&TokenKind::Not)?;
        let _ = match self.peek() {
            TokenKind::Ident(_) => self.ident().ok(),
            _ => None,
        };
        let (delim, tokens) = macros::capture_macro_args(self)?;
        if delim != macros::Delim::Brace {
            let _ = self.eat(&TokenKind::Semi);
        }
        Ok(ItemKind::MacroCall(MacroInvocation {
            path,
            delim,
            tokens,
            span: start.to(self.span()),
        }))
    }

    fn parse_generics(&mut self) -> Generics {
        let mut params = Vec::new();
        let mut span = None;
        if self.at(&TokenKind::Lt) {
            let start = self.span();
            self.bump();
            while !self.at(&TokenKind::Gt)
                && !self.at(&TokenKind::Shr)
                && !self.at(&TokenKind::Ge)
                && !self.at(&TokenKind::ShrEq)
                && !self.at(&TokenKind::Eof)
            {
                let attrs = self.parse_attrs(false);
                match self.peek().clone() {
                    TokenKind::Lifetime(name) => {
                        self.bump();
                        let mut bounds = Vec::new();
                        if self.eat(&TokenKind::Colon) {
                            while let TokenKind::Lifetime(b) = self.peek().clone() {
                                self.bump();
                                bounds.push(b);
                                if !self.eat(&TokenKind::Plus) {
                                    break;
                                }
                            }
                        }
                        params.push(GenericParam::Lifetime {
                            attrs,
                            name,
                            bounds,
                        });
                    }
                    TokenKind::Kw(Kw::Const) => {
                        self.bump();
                        let name = self.ident().unwrap_or_default();
                        let _ = self.expect(&TokenKind::Colon);
                        let ty = self.parse_ty().unwrap_or_else(|_| self.recovered_ty());
                        let default = if self.eat(&TokenKind::Eq) {
                            self.parse_expr(0).ok()
                        } else {
                            None
                        };
                        params.push(GenericParam::Const {
                            attrs,
                            name,
                            ty,
                            default,
                        });
                    }
                    _ => {
                        let name = self.ident().unwrap_or_default();
                        let mut bounds = Vec::new();
                        if self.eat(&TokenKind::Colon) {
                            while let Ok(b) = self.parse_bound() {
                                bounds.push(b);
                                if !self.eat(&TokenKind::Plus) {
                                    break;
                                }
                            }
                        }
                        let default = if self.eat(&TokenKind::Eq) {
                            self.parse_ty().ok()
                        } else {
                            None
                        };
                        params.push(GenericParam::Type {
                            attrs,
                            name,
                            bounds,
                            default,
                        });
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.split_close_angle();
            span = Some(start.to(self.span()));
        }
        let where_clause = self.parse_where();
        Generics {
            params,
            where_clause,
            span,
        }
    }

    fn parse_where(&mut self) -> Vec<WherePredicate> {
        let mut out = Vec::new();
        if !self.eat_kw(Kw::Where) {
            return out;
        }
        while !self.at(&TokenKind::LBrace)
            && !self.at(&TokenKind::Semi)
            && !self.at(&TokenKind::Eq)
            && !self.at(&TokenKind::Eof)
        {
            if let TokenKind::Lifetime(name) = self.peek().clone() {
                self.bump();
                let mut bounds = Vec::new();
                if self.eat(&TokenKind::Colon) {
                    while let TokenKind::Lifetime(b) = self.peek().clone() {
                        self.bump();
                        bounds.push(b);
                        if !self.eat(&TokenKind::Plus) {
                            break;
                        }
                    }
                }
                out.push(WherePredicate::Lifetime { name, bounds });
            } else {
                let mut hrtb = Vec::new();
                if self.eat_kw(Kw::For) {
                    hrtb = self.parse_hrtb_binders();
                }
                let ty = match self.parse_ty() {
                    Ok(t) => t,
                    Err(()) => break,
                };
                let mut bounds = Vec::new();
                if self.eat(&TokenKind::Colon) {
                    while let Ok(b) = self.parse_bound() {
                        bounds.push(b);
                        if !self.eat(&TokenKind::Plus) {
                            break;
                        }
                    }
                }
                out.push(WherePredicate::Type {
                    hrtb_lifetimes: hrtb,
                    ty,
                    bounds,
                });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        out
    }

    fn parse_hrtb_binders(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if self.expect(&TokenKind::Lt).is_ok() {
            while let TokenKind::Lifetime(name) = self.peek().clone() {
                self.bump();
                out.push(name);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.split_close_angle();
        }
        out
    }

    fn parse_bound(&mut self) -> Result<TypeBound, ()> {
        let start = self.span();
        let maybe = self.eat(&TokenKind::Question);
        let hrtb = if self.eat_kw(Kw::For) {
            self.parse_hrtb_binders()
        } else {
            Vec::new()
        };
        let target = match self.peek().clone() {
            TokenKind::Lifetime(name) => {
                self.bump();
                BoundTarget::Lifetime(name)
            }
            TokenKind::Kw(Kw::Use) if self.peek_at(1) == &TokenKind::Lt => {
                self.bump();
                self.bump();
                let mut caps = Vec::new();
                while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Eof) {
                    match self.peek().clone() {
                        TokenKind::Lifetime(l) => {
                            self.bump();
                            caps.push(l);
                        }
                        TokenKind::Ident(s) => {
                            self.bump();
                            caps.push(s);
                        }
                        _ => break,
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.split_close_angle();
                self.errors.push(RustParseError::UnsupportedSyntax {
                    feature: "precise_capturing".into(),
                    span: start.to(self.span()),
                });
                BoundTarget::Use(caps)
            }
            _ => BoundTarget::Trait(self.parse_path_ctx(PathCtx::Type)?),
        };
        Ok(TypeBound {
            maybe,
            hrtb,
            target,
            span: start.to(self.span()),
        })
    }

    /// Context-aware path parsing.
    fn parse_path_ctx(&mut self, ctx: PathCtx) -> Result<Path, ()> {
        self.enter()?;
        let start = self.span();
        let leading_colon = self.eat(&TokenKind::PathSep);
        let mut segments = Vec::new();
        loop {
            let seg_start = self.span();
            let ident = match self.peek().clone() {
                TokenKind::Ident(s) | TokenKind::RawIdent(s) => {
                    self.bump();
                    s
                }
                TokenKind::Kw(Kw::SelfUpper) => {
                    self.bump();
                    "Self".into()
                }
                TokenKind::Kw(Kw::SelfLower) => {
                    self.bump();
                    "self".into()
                }
                TokenKind::Kw(Kw::Crate) => {
                    self.bump();
                    "crate".into()
                }
                TokenKind::Kw(Kw::Super) => {
                    self.bump();
                    "super".into()
                }
                TokenKind::Kw(Kw::Union) | TokenKind::Kw(Kw::MacroRules) => self.bump().text,
                _ => {
                    self.errors.push(RustParseError::UnexpectedToken {
                        expected: vec!["path segment".into()],
                        found: self.peek().clone(),
                        span: seg_start,
                    });
                    self.leave();
                    return Err(());
                }
            };
            let args = if matches!(ctx, PathCtx::Expr | PathCtx::Pattern)
                && self.at(&TokenKind::PathSep)
                && self.peek_at(1) == &TokenKind::Lt
            {
                self.bump();
                self.parse_angle_args().ok()
            } else if ctx == PathCtx::Type && self.at(&TokenKind::Lt) {
                self.parse_angle_args().ok()
            } else if ctx == PathCtx::Type && self.at(&TokenKind::LParen) {
                // `Fn(A, B) -> C` sugar only in type/bound context.
                self.bump();
                let mut inputs = Vec::new();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    inputs.push(self.parse_ty()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen)?;
                let output = if self.eat(&TokenKind::RArrow) {
                    Some(self.parse_ty()?)
                } else {
                    None
                };
                Some(GenericArgs::Parenthesized { inputs, output })
            } else {
                None
            };
            segments.push(PathSegment {
                ident,
                args,
                span: seg_start.to(self.span()),
            });
            if self.at(&TokenKind::PathSep)
                && !matches!(
                    self.peek_at(1),
                    TokenKind::Lt | TokenKind::Star | TokenKind::LBrace
                )
            {
                self.bump();
                continue;
            }
            break;
        }
        self.leave();
        Ok(Path {
            leading_colon,
            segments,
            span: start.to(self.span()),
        })
    }

    fn parse_angle_args(&mut self) -> Result<GenericArgs, ()> {
        self.expect(&TokenKind::Lt)?;
        let mut args = Vec::new();
        let mut bindings = Vec::new();
        while !self.at(&TokenKind::Gt)
            && !self.at(&TokenKind::Shr)
            && !self.at(&TokenKind::Ge)
            && !self.at(&TokenKind::ShrEq)
            && !self.at(&TokenKind::Eof)
        {
            match self.peek().clone() {
                TokenKind::Lifetime(name) => {
                    self.bump();
                    args.push(GenericArg::Lifetime(name));
                }
                TokenKind::Ident(_) | TokenKind::RawIdent(_)
                    if self.peek_at(1) == &TokenKind::Eq || self.peek_at(1) == &TokenKind::Colon =>
                {
                    let name = self.ident()?;
                    let bstart = self.span();
                    let kind = if self.eat(&TokenKind::Eq) {
                        AssocBindingKind::Equal(self.parse_ty()?)
                    } else {
                        self.expect(&TokenKind::Colon)?;
                        let mut bs = Vec::new();
                        loop {
                            bs.push(self.parse_bound()?);
                            if !self.eat(&TokenKind::Plus) {
                                break;
                            }
                        }
                        AssocBindingKind::Bounds(bs)
                    };
                    bindings.push(AssocBinding {
                        name,
                        kind,
                        span: bstart.to(self.span()),
                    });
                }
                TokenKind::LBrace
                | TokenKind::Int { .. }
                | TokenKind::Kw(Kw::True)
                | TokenKind::Kw(Kw::False) => {
                    args.push(GenericArg::Const(Box::new(self.parse_expr(0)?)));
                }
                _ => args.push(GenericArg::Type(self.parse_ty()?)),
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.split_close_angle();
        Ok(GenericArgs::AngleBracketed { args, bindings })
    }

    /// `>>`, `>=`, `>>=` in generic position split by consuming one `>` and leaving the remainder.
    fn split_close_angle(&mut self) {
        match self.peek() {
            TokenKind::Gt => {
                self.bump();
            }
            TokenKind::Shr => {
                let t = &mut self.toks[self.pos];
                t.kind = TokenKind::Gt;
                t.text = ">".into();
                t.span.lo = t.span.lo.saturating_add(1);
            }
            TokenKind::Ge => {
                let t = &mut self.toks[self.pos];
                t.kind = TokenKind::Eq;
                t.text = "=".into();
                t.span.lo = t.span.lo.saturating_add(1);
            }
            TokenKind::ShrEq => {
                let t = &mut self.toks[self.pos];
                t.kind = TokenKind::Ge;
                t.text = ">=".into();
                t.span.lo = t.span.lo.saturating_add(1);
            }
            _ => {
                self.errors.push(RustParseError::UnexpectedToken {
                    expected: vec![">".into()],
                    found: self.peek().clone(),
                    span: self.span(),
                });
            }
        }
    }

    fn recovered_ty(&mut self) -> Ty {
        Ty {
            id: self.fresh(),
            kind: TyKind::Recovered,
            span: self.span(),
        }
    }

    /// Type grammar: every prefix form.
    #[allow(clippy::result_unit_err)]
    pub fn parse_ty(&mut self) -> Result<Ty, ()> {
        self.enter()?;
        let start = self.span();
        let kind = match self.peek().clone() {
            TokenKind::And | TokenKind::AndAnd => {
                if self.at(&TokenKind::AndAnd) {
                    let t = &mut self.toks[self.pos];
                    t.kind = TokenKind::And;
                    t.text = "&".into();
                    t.span.lo = t.span.lo.saturating_add(1);
                } else {
                    self.bump();
                }
                let lifetime = match self.peek().clone() {
                    TokenKind::Lifetime(l) => {
                        self.bump();
                        Some(l)
                    }
                    _ => None,
                };
                let is_mut = self.eat_kw(Kw::Mut);
                TyKind::Ref {
                    lifetime,
                    is_mut,
                    inner: Box::new(self.parse_ty()?),
                }
            }
            TokenKind::Star => {
                self.bump();
                let is_mut = if self.eat_kw(Kw::Mut) {
                    true
                } else {
                    let _ = self.expect(&TokenKind::Kw(Kw::Const));
                    false
                };
                TyKind::RawPtr {
                    is_mut,
                    inner: Box::new(self.parse_ty()?),
                }
            }
            TokenKind::LBracket => {
                self.bump();
                let elem = self.parse_ty()?;
                if self.eat(&TokenKind::Semi) {
                    let len = self.parse_expr(0)?;
                    self.expect(&TokenKind::RBracket)?;
                    TyKind::Array {
                        elem: Box::new(elem),
                        len: Box::new(len),
                    }
                } else {
                    self.expect(&TokenKind::RBracket)?;
                    TyKind::Slice(Box::new(elem))
                }
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    TyKind::Tuple(Vec::new())
                } else {
                    let first = self.parse_ty()?;
                    if self.eat(&TokenKind::Comma) {
                        let mut elems = vec![first];
                        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                            elems.push(self.parse_ty()?);
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RParen)?;
                        TyKind::Tuple(elems)
                    } else {
                        self.expect(&TokenKind::RParen)?;
                        TyKind::Paren(Box::new(first))
                    }
                }
            }
            TokenKind::Kw(Kw::Dyn) => {
                self.bump();
                let mut bounds = vec![self.parse_bound()?];
                let mut lifetime = None;
                while self.eat(&TokenKind::Plus) {
                    match self.peek().clone() {
                        TokenKind::Lifetime(l) => {
                            self.bump();
                            lifetime = Some(l);
                        }
                        _ => bounds.push(self.parse_bound()?),
                    }
                }
                TyKind::TraitObject { bounds, lifetime }
            }
            TokenKind::Kw(Kw::Impl) => {
                self.bump();
                let mut bounds = vec![self.parse_bound()?];
                while self.eat(&TokenKind::Plus) {
                    bounds.push(self.parse_bound()?);
                }
                TyKind::ImplTrait { bounds }
            }
            TokenKind::Kw(Kw::For) => {
                self.bump();
                let lifetimes = self.parse_hrtb_binders();
                TyKind::ForHrtb {
                    lifetimes,
                    inner: Box::new(self.parse_ty()?),
                }
            }
            TokenKind::Kw(Kw::Fn) | TokenKind::Kw(Kw::Unsafe) | TokenKind::Kw(Kw::Extern) => {
                let is_unsafe = self.eat_kw(Kw::Unsafe);
                let abi = if self.eat_kw(Kw::Extern) {
                    match self.peek() {
                        TokenKind::Str { .. } => Some(self.bump().text),
                        _ => None,
                    }
                } else {
                    None
                };
                self.expect(&TokenKind::Kw(Kw::Fn))?;
                self.expect(&TokenKind::LParen)?;
                let mut params = Vec::new();
                let mut variadic = false;
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    if self.eat(&TokenKind::DotDotDot) {
                        variadic = true;
                        break;
                    }
                    // Allow optional named fn-ptr params `name: Ty`.
                    if matches!(self.peek(), TokenKind::Ident(_))
                        && self.peek_at(1) == &TokenKind::Colon
                    {
                        self.bump();
                        self.bump();
                    }
                    params.push(self.parse_ty()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen)?;
                let ret = if self.eat(&TokenKind::RArrow) {
                    Some(Box::new(self.parse_ty()?))
                } else {
                    None
                };
                TyKind::FnPtr {
                    is_unsafe,
                    abi,
                    params,
                    ret,
                    variadic,
                }
            }
            TokenKind::Not => {
                self.bump();
                TyKind::Never
            }
            TokenKind::Ident(ref s) if s == "_" => {
                self.bump();
                TyKind::Infer
            }
            _ => {
                let path = self.parse_path_ctx(PathCtx::Type)?;
                if self.eat(&TokenKind::Not) {
                    let (delim, tokens) = macros::capture_macro_args(self)?;
                    TyKind::MacroCall(MacroInvocation {
                        path,
                        delim,
                        tokens,
                        span: start.to(self.span()),
                    })
                } else {
                    TyKind::Path(path)
                }
            }
        };
        self.leave();
        Ok(Ty {
            id: self.fresh(),
            kind,
            span: start.to(self.span()),
        })
    }

    /// Or-pattern entry: `p (| p)*` with optional leading `|`.
    #[allow(clippy::result_unit_err)]
    pub fn parse_pat(&mut self) -> Result<Pat, ()> {
        self.enter()?;
        let _ = self.eat(&TokenKind::Or);
        let first = self.parse_pat_single()?;
        let mut alts = vec![first];
        while self.eat(&TokenKind::Or) {
            alts.push(self.parse_pat_single()?);
        }
        self.leave();
        if alts.len() == 1 {
            Ok(alts.pop().unwrap_or(Pat {
                id: self.fresh(),
                kind: PatKind::Recovered,
                span: self.span(),
            }))
        } else {
            let span = alts[0].span.to(alts[alts.len() - 1].span);
            Ok(Pat {
                id: self.fresh(),
                kind: PatKind::Or(alts),
                span,
            })
        }
    }

    /// Single pattern: every form dispatched cleanly (including path vs ident disambiguation and ranges).
    fn parse_pat_single(&mut self) -> Result<Pat, ()> {
        self.enter()?;
        let start = self.span();
        let is_path_led = matches!(self.peek(), TokenKind::Ident(_) | TokenKind::RawIdent(_))
            && matches!(
                self.peek_at(1),
                TokenKind::PathSep | TokenKind::LParen | TokenKind::LBrace | TokenKind::Not
            );

        let kind = match self.peek().clone() {
            TokenKind::Ident(ref s) if s == "_" => {
                self.bump();
                PatKind::Wild
            }
            TokenKind::DotDot => {
                self.bump();
                if matches!(
                    self.peek(),
                    TokenKind::Int { .. }
                        | TokenKind::Char(_)
                        | TokenKind::Byte(_)
                        | TokenKind::Minus
                ) {
                    let hi = Box::new(self.parse_pat_atom_lit()?);
                    PatKind::Range {
                        lo: None,
                        hi: Some(hi),
                        inclusive: false,
                    }
                } else {
                    PatKind::Rest
                }
            }
            TokenKind::DotDotEq => {
                self.bump();
                let hi = Box::new(self.parse_pat_atom_lit()?);
                PatKind::Range {
                    lo: None,
                    hi: Some(hi),
                    inclusive: true,
                }
            }
            TokenKind::And | TokenKind::AndAnd => {
                if self.at(&TokenKind::AndAnd) {
                    let t = &mut self.toks[self.pos];
                    t.kind = TokenKind::And;
                    t.text = "&".into();
                    t.span.lo = t.span.lo.saturating_add(1);
                } else {
                    self.bump();
                }
                let is_mut = self.eat_kw(Kw::Mut);
                PatKind::Ref {
                    is_mut,
                    inner: Box::new(self.parse_pat_single()?),
                }
            }
            TokenKind::Kw(Kw::Box) => {
                self.bump();
                if !cfg!(feature = "ext-box-patterns") {
                    self.errors.push(RustParseError::UnsupportedSyntax {
                        feature: "box_patterns".into(),
                        span: start,
                    });
                }
                PatKind::BoxPat(Box::new(self.parse_pat_single()?))
            }
            TokenKind::Kw(Kw::Ref) | TokenKind::Kw(Kw::Mut) => {
                let mode = if self.eat_kw(Kw::Ref) {
                    if self.eat_kw(Kw::Mut) {
                        BindMode::RefMut
                    } else {
                        BindMode::Ref
                    }
                } else {
                    BindMode::ByValue
                };
                let is_mut = self.eat_kw(Kw::Mut);
                let name = self.ident()?;
                let subpat = if self.eat(&TokenKind::At) {
                    Some(Box::new(self.parse_pat_single()?))
                } else {
                    None
                };
                PatKind::Ident {
                    mode,
                    is_mut,
                    name,
                    subpat,
                }
            }
            TokenKind::Ident(_) | TokenKind::RawIdent(_) if !is_path_led => {
                let name = self.ident()?;
                let subpat = if self.eat(&TokenKind::At) {
                    Some(Box::new(self.parse_pat_single()?))
                } else {
                    None
                };
                PatKind::Ident {
                    mode: BindMode::ByValue,
                    is_mut: false,
                    name,
                    subpat,
                }
            }
            TokenKind::Minus
            | TokenKind::Int { .. }
            | TokenKind::Float { .. }
            | TokenKind::Char(_)
            | TokenKind::Byte(_)
            | TokenKind::Str { .. }
            | TokenKind::ByteStr { .. }
            | TokenKind::Kw(Kw::True)
            | TokenKind::Kw(Kw::False) => {
                let neg = self.eat(&TokenKind::Minus);
                let lit = self.parse_lit()?;
                let base = Pat {
                    id: self.fresh(),
                    kind: PatKind::Lit { neg, lit },
                    span: start.to(self.span()),
                };
                if self.at(&TokenKind::DotDotEq) || self.at(&TokenKind::DotDot) {
                    let inclusive = self.eat(&TokenKind::DotDotEq);
                    if !inclusive {
                        self.bump();
                    }
                    let hi = if matches!(
                        self.peek(),
                        TokenKind::Int { .. }
                            | TokenKind::Char(_)
                            | TokenKind::Byte(_)
                            | TokenKind::Minus
                            | TokenKind::Ident(_)
                    ) {
                        Some(Box::new(self.parse_pat_single()?))
                    } else {
                        None
                    };
                    PatKind::Range {
                        lo: Some(Box::new(base)),
                        hi,
                        inclusive,
                    }
                } else {
                    self.leave();
                    return Ok(base);
                }
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    PatKind::Tuple(Vec::new())
                } else {
                    let first = self.parse_pat()?;
                    if self.eat(&TokenKind::Comma) {
                        let mut pats = vec![first];
                        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                            pats.push(self.parse_pat()?);
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RParen)?;
                        PatKind::Tuple(pats)
                    } else {
                        self.expect(&TokenKind::RParen)?;
                        PatKind::Paren(Box::new(first))
                    }
                }
            }
            TokenKind::LBracket => {
                self.bump();
                let mut front = Vec::new();
                let mut middle = None;
                let mut back = Vec::new();
                while !self.at(&TokenKind::RBracket) && !self.at(&TokenKind::Eof) {
                    let p = self.parse_pat()?;
                    if matches!(p.kind, PatKind::Rest)
                        || matches!(&p.kind, PatKind::Ident { subpat: Some(s), .. } if matches!(s.kind, PatKind::Rest))
                    {
                        middle = Some(Box::new(p));
                    } else if middle.is_none() {
                        front.push(p);
                    } else {
                        back.push(p);
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBracket)?;
                PatKind::Slice {
                    front,
                    middle,
                    back,
                }
            }
            _ => {
                let path = self.parse_path_ctx(PathCtx::Pattern)?;
                let base = if self.eat(&TokenKind::Not) {
                    let (delim, tokens) = macros::capture_macro_args(self)?;
                    Pat {
                        id: self.fresh(),
                        kind: PatKind::MacroCall(MacroInvocation {
                            path,
                            delim,
                            tokens,
                            span: start.to(self.span()),
                        }),
                        span: start.to(self.span()),
                    }
                } else if self.at(&TokenKind::LParen) {
                    self.bump();
                    let mut pats = Vec::new();
                    while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                        pats.push(self.parse_pat()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen)?;
                    Pat {
                        id: self.fresh(),
                        kind: PatKind::TupleStruct { path, pats },
                        span: start.to(self.span()),
                    }
                } else if self.at(&TokenKind::LBrace) {
                    self.bump();
                    let mut fields = Vec::new();
                    let mut rest = false;
                    while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                        if self.eat(&TokenKind::DotDot) {
                            rest = true;
                            break;
                        }
                        let _ = self.parse_attrs(false);
                        // Support `box? ref? mut? name [: pat]` and tuple-index fields `0: pat`.
                        let is_box = self.eat_kw(Kw::Box);
                        let mode = if self.eat_kw(Kw::Ref) {
                            if self.eat_kw(Kw::Mut) {
                                BindMode::RefMut
                            } else {
                                BindMode::Ref
                            }
                        } else {
                            BindMode::ByValue
                        };
                        let is_mut = self.eat_kw(Kw::Mut);
                        let fname = match self.peek().clone() {
                            TokenKind::Int { value, .. } => {
                                self.bump();
                                value.to_string()
                            }
                            _ => self.ident()?,
                        };
                        let sub = if self.eat(&TokenKind::Colon) {
                            Some(self.parse_pat()?)
                        } else if is_box || is_mut || mode != BindMode::ByValue {
                            let inner = Pat {
                                id: self.fresh(),
                                kind: PatKind::Ident {
                                    mode,
                                    is_mut,
                                    name: fname.clone(),
                                    subpat: None,
                                },
                                span: self.span(),
                            };
                            Some(if is_box {
                                Pat {
                                    id: self.fresh(),
                                    kind: PatKind::BoxPat(Box::new(inner)),
                                    span: self.span(),
                                }
                            } else {
                                inner
                            })
                        } else {
                            None
                        };
                        fields.push((fname, sub));
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBrace)?;
                    Pat {
                        id: self.fresh(),
                        kind: PatKind::Struct { path, fields, rest },
                        span: start.to(self.span()),
                    }
                } else {
                    Pat {
                        id: self.fresh(),
                        kind: PatKind::ConstPath(path),
                        span: start.to(self.span()),
                    }
                };
                if self.at(&TokenKind::DotDot) || self.at(&TokenKind::DotDotEq) {
                    let inclusive = self.eat(&TokenKind::DotDotEq);
                    if !inclusive {
                        self.bump();
                    }
                    let hi = if matches!(
                        self.peek(),
                        TokenKind::Int { .. }
                            | TokenKind::Char(_)
                            | TokenKind::Minus
                            | TokenKind::Ident(_)
                    ) {
                        Some(Box::new(self.parse_pat_single()?))
                    } else {
                        None
                    };
                    PatKind::Range {
                        lo: Some(Box::new(base)),
                        hi,
                        inclusive,
                    }
                } else {
                    self.leave();
                    return Ok(base);
                }
            }
        };
        self.leave();
        Ok(Pat {
            id: self.fresh(),
            kind,
            span: start.to(self.span()),
        })
    }

    fn parse_pat_atom_lit(&mut self) -> Result<Pat, ()> {
        let start = self.span();
        let neg = self.eat(&TokenKind::Minus);
        let lit = self.parse_lit()?;
        Ok(Pat {
            id: self.fresh(),
            kind: PatKind::Lit { neg, lit },
            span: start.to(self.span()),
        })
    }

    fn parse_lit(&mut self) -> Result<Lit, ()> {
        let t = self.bump();
        let kind = match t.kind {
            TokenKind::Int {
                value,
                base,
                suffix,
                ..
            } => LitKind::Int {
                value,
                base,
                suffix,
            },
            TokenKind::Float { text, suffix } => LitKind::Float { text, suffix },
            TokenKind::Str { value, kind } => LitKind::Str { value, kind },
            TokenKind::ByteStr { value, kind } => LitKind::ByteStr { value, kind },
            TokenKind::Char(c) => LitKind::Char(c),
            TokenKind::Byte(b) => LitKind::Byte(b),
            TokenKind::Kw(Kw::True) => LitKind::Bool(true),
            TokenKind::Kw(Kw::False) => LitKind::Bool(false),
            _ => {
                self.errors.push(RustParseError::InvalidLiteral { span: t.span });
                return Err(());
            }
        };
        Ok(Lit { kind, span: t.span })
    }

    /// Block: `{ stmt* tail? }`.
    #[allow(clippy::result_unit_err)]
    pub fn parse_block(&mut self) -> Result<Block, ()> {
        self.enter()?;
        let start = self.span();
        self.expect(&TokenKind::LBrace)?;
        let id = self.fresh();
        let mut stmts = Vec::new();
        let mut tail = None;
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let before = self.pos;
            match self.parse_stmt() {
                Ok(Some(Stmt {
                    kind: StmtKind::Expr(e, false),
                    ..
                })) if self.at(&TokenKind::RBrace) => {
                    tail = Some(Box::new(e));
                }
                Ok(Some(s)) => stmts.push(s),
                Ok(None) => {}
                Err(()) => self.synchronize(),
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.expect(&TokenKind::RBrace)?;
        self.leave();
        Ok(Block {
            id,
            stmts,
            tail,
            span: start.to(self.span()),
        })
    }

    fn parse_stmt(&mut self) -> Result<Option<Stmt>, ()> {
        let start = self.span();
        if self.eat(&TokenKind::Semi) {
            return Ok(Some(Stmt {
                kind: StmtKind::Empty,
                span: start.to(self.span()),
            }));
        }
        if self.at(&TokenKind::Pound) && *self.peek_at(1) != TokenKind::Not {
            let _attrs = self.parse_attrs(false);
        }
        if self.at_kw(Kw::Let) {
            self.bump();
            let pat = self.parse_pat()?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_ty()?)
            } else {
                None
            };
            let init = if self.eat(&TokenKind::Eq) {
                Some(self.parse_expr(0)?)
            } else {
                None
            };
            let else_blk = if self.eat_kw(Kw::Else) {
                Some(self.parse_block()?)
            } else {
                None
            };
            self.expect(&TokenKind::Semi)?;
            return Ok(Some(Stmt {
                kind: StmtKind::Let {
                    pat,
                    ty,
                    init,
                    else_blk,
                },
                span: start.to(self.span()),
            }));
        }
        let is_item_start = matches!(
            self.peek(),
            TokenKind::Kw(
                Kw::Fn
                    | Kw::Struct
                    | Kw::Enum
                    | Kw::Use
                    | Kw::Mod
                    | Kw::Impl
                    | Kw::Trait
                    | Kw::Const
                    | Kw::Static
                    | Kw::Type
                    | Kw::Extern
                    | Kw::Unsafe
                    | Kw::MacroRules
                    | Kw::Pub
            )
        ) && !matches!(
            (self.peek(), self.peek_at(1)),
            (TokenKind::Kw(Kw::Unsafe), TokenKind::LBrace)
                | (TokenKind::Kw(Kw::Const), TokenKind::LBrace)
        );
        if is_item_start {
            let item = self.parse_item().ok_or(())?;
            return Ok(Some(Stmt {
                kind: StmtKind::Item(item),
                span: start.to(self.span()),
            }));
        }
        let e = self.parse_expr(0)?;
        let semi = self.eat(&TokenKind::Semi);
        Ok(Some(Stmt {
            kind: StmtKind::Expr(e, semi),
            span: start.to(self.span()),
        }))
    }

    fn parse_expr_no_struct(&mut self) -> Result<Expr, ()> {
        let save = self.no_struct_literal;
        self.no_struct_literal = true;
        let r = self.parse_expr(0);
        self.no_struct_literal = save;
        r
    }

    /// Pratt core. Binding powers (left, right) — the 14-level table:
    /// L1 assign(2,1 right) L2 range(4,3 non-assoc) L3 ||(5,6) L4 &&(7,8)
    /// L5 cmp(9,10 non-assoc) L6 |(11,12) L7 ^(13,14) L8 &(15,16)
    /// L9 shift(17,18) L10 +-(19,20) L11 */%(21,22) L12 as(23,24)
    /// L13 unary(prefix 25) L14 postfix(27).
    #[allow(clippy::result_unit_err)]
    pub fn parse_expr(&mut self, min_bp: u8) -> Result<Expr, ()> {
        self.enter()?;
        let mut lhs = self.parse_prefix()?;
        loop {
            lhs = self.parse_postfix(lhs)?;
            let op = self.peek().clone();
            if let TokenKind::Kw(Kw::As) = op {
                if 23 < min_bp {
                    break;
                }
                self.bump();
                let ty = self.parse_ty()?;
                let span = lhs.span.to(ty.span);
                lhs = Expr {
                    id: self.fresh(),
                    kind: ExprKind::Cast {
                        expr: Box::new(lhs),
                        ty,
                    },
                    span,
                };
                continue;
            }
            let Some((l_bp, r_bp, bin, assign, range)) = infix_bp(&op) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }
            self.bump();
            let span_start = lhs.span;
            if range {
                if matches!(lhs.kind, ExprKind::Range { .. }) {
                    self.errors
                        .push(RustParseError::NonAssociativeChain { span: span_start });
                }
                let hi = if starts_expr(self.peek()) {
                    Some(Box::new(self.parse_expr(r_bp)?))
                } else {
                    None
                };
                let span = span_start.to(self.span());
                lhs = Expr {
                    id: self.fresh(),
                    kind: ExprKind::Range {
                        lo: Some(Box::new(lhs)),
                        hi,
                        inclusive: op == TokenKind::DotDotEq,
                    },
                    span,
                };
            } else if assign {
                let rhs = self.parse_expr(r_bp)?;
                let span = span_start.to(rhs.span);
                let kind = match bin {
                    None => ExprKind::Assign {
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    Some(bop) => ExprKind::AssignOp {
                        op: bop,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                };
                lhs = Expr {
                    id: self.fresh(),
                    kind,
                    span,
                };
            } else {
                let rhs = self.parse_expr(r_bp)?;
                if matches!(
                    lhs.kind,
                    ExprKind::Binary {
                        op: BinOp::Eq
                            | BinOp::Ne
                            | BinOp::Lt
                            | BinOp::Le
                            | BinOp::Gt
                            | BinOp::Ge,
                        ..
                    }
                ) && matches!(
                    bin,
                    Some(
                        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                    )
                ) {
                    self.errors.push(RustParseError::NonAssociativeChain {
                        span: span_start.to(rhs.span),
                    });
                }
                let span = span_start.to(rhs.span);
                let bop = bin.unwrap_or(BinOp::Add);
                lhs = Expr {
                    id: self.fresh(),
                    kind: ExprKind::Binary {
                        op: bop,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                };
            }
        }
        self.leave();
        Ok(lhs)
    }

    /// Prefix dispatch: every expression-start token.
    fn parse_prefix(&mut self) -> Result<Expr, ()> {
        let start = self.span();
        let kind = match self.peek().clone() {
            TokenKind::Int { .. }
            | TokenKind::Float { .. }
            | TokenKind::Str { .. }
            | TokenKind::ByteStr { .. }
            | TokenKind::Char(_)
            | TokenKind::Byte(_)
            | TokenKind::Kw(Kw::True)
            | TokenKind::Kw(Kw::False) => ExprKind::Lit(self.parse_lit()?),
            TokenKind::Ident(ref s) if s == "_" => {
                self.bump();
                ExprKind::Underscore
            }
            TokenKind::Minus => {
                self.bump();
                ExprKind::Unary {
                    op: UnOp::Neg,
                    operand: Box::new(self.parse_expr(25)?),
                }
            }
            TokenKind::Not => {
                self.bump();
                ExprKind::Unary {
                    op: UnOp::Not,
                    operand: Box::new(self.parse_expr(25)?),
                }
            }
            TokenKind::Star => {
                self.bump();
                ExprKind::Unary {
                    op: UnOp::Deref,
                    operand: Box::new(self.parse_expr(25)?),
                }
            }
            TokenKind::And | TokenKind::AndAnd => {
                if self.at(&TokenKind::AndAnd) {
                    let t = &mut self.toks[self.pos];
                    t.kind = TokenKind::And;
                    t.text = "&".into();
                    t.span.lo = t.span.lo.saturating_add(1);
                } else {
                    self.bump();
                }
                let is_mut = self.eat_kw(Kw::Mut);
                ExprKind::Ref {
                    is_mut,
                    expr: Box::new(self.parse_expr(25)?),
                }
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    ExprKind::Tuple(Vec::new())
                } else {
                    let first = self.parse_expr(0)?;
                    if self.eat(&TokenKind::Comma) {
                        let mut elems = vec![first];
                        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                            elems.push(self.parse_expr(0)?);
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RParen)?;
                        ExprKind::Tuple(elems)
                    } else {
                        self.expect(&TokenKind::RParen)?;
                        ExprKind::Paren(Box::new(first))
                    }
                }
            }
            TokenKind::LBracket => {
                self.bump();
                if self.eat(&TokenKind::RBracket) {
                    ExprKind::Array(Vec::new())
                } else {
                    let first = self.parse_expr(0)?;
                    if self.eat(&TokenKind::Semi) {
                        let count = self.parse_expr(0)?;
                        self.expect(&TokenKind::RBracket)?;
                        ExprKind::ArrayRepeat {
                            elem: Box::new(first),
                            count: Box::new(count),
                        }
                    } else {
                        let mut elems = vec![first];
                        while self.eat(&TokenKind::Comma) && !self.at(&TokenKind::RBracket) {
                            elems.push(self.parse_expr(0)?);
                        }
                        self.expect(&TokenKind::RBracket)?;
                        ExprKind::Array(elems)
                    }
                }
            }
            TokenKind::LBrace => ExprKind::Block(self.parse_block()?),
            TokenKind::Kw(Kw::Async)
                if self.peek_at(1) == &TokenKind::LBrace
                    || (self.peek_at(1) == &TokenKind::Kw(Kw::Move)
                        && self.peek_at(2) == &TokenKind::LBrace) =>
            {
                self.bump();
                let is_move = self.eat_kw(Kw::Move);
                let body = self.parse_block()?;
                ExprKind::AsyncBlock { is_move, body }
            }
            TokenKind::Or
            | TokenKind::OrOr
            | TokenKind::Kw(Kw::Move)
            | TokenKind::Kw(Kw::Async) => self.parse_closure()?,
            TokenKind::Kw(Kw::If) => self.parse_if()?,
            TokenKind::Kw(Kw::While) => self.parse_while(None)?,
            TokenKind::Kw(Kw::For) => self.parse_for(None)?,
            TokenKind::Kw(Kw::Loop) => {
                self.bump();
                ExprKind::Loop {
                    label: None,
                    body: self.parse_block()?,
                }
            }
            TokenKind::Kw(Kw::Match) => self.parse_match()?,
            TokenKind::Kw(Kw::Unsafe) => {
                self.bump();
                ExprKind::UnsafeBlock(self.parse_block()?)
            }
            TokenKind::Kw(Kw::Const) if self.peek_at(1) == &TokenKind::LBrace => {
                self.bump();
                ExprKind::ConstBlock(self.parse_block()?)
            }
            TokenKind::Kw(Kw::Try) if self.peek_at(1) == &TokenKind::LBrace => {
                self.bump();
                self.errors.push(RustParseError::UnsupportedSyntax {
                    feature: "try_blocks".into(),
                    span: start,
                });
                ExprKind::TryBlock(self.parse_block()?)
            }
            TokenKind::Kw(Kw::Return) => {
                self.bump();
                ExprKind::Return(if starts_expr(self.peek()) {
                    Some(Box::new(self.parse_expr(0)?))
                } else {
                    None
                })
            }
            TokenKind::Kw(Kw::Break) => {
                self.bump();
                let label = match self.peek().clone() {
                    TokenKind::Lifetime(l) => {
                        self.bump();
                        Some(l)
                    }
                    _ => None,
                };
                let value = if starts_expr(self.peek())
                    && !(self.no_struct_literal && self.peek() == &TokenKind::LBrace)
                {
                    Some(Box::new(self.parse_expr(0)?))
                } else {
                    None
                };
                ExprKind::Break { label, value }
            }
            TokenKind::Kw(Kw::Continue) => {
                self.bump();
                let label = match self.peek().clone() {
                    TokenKind::Lifetime(l) => {
                        self.bump();
                        Some(l)
                    }
                    _ => None,
                };
                ExprKind::Continue { label }
            }
            TokenKind::Kw(Kw::Let) => {
                self.bump();
                let pat = self.parse_pat()?;
                self.expect(&TokenKind::Eq)?;
                let init = self.parse_expr_no_struct()?;
                ExprKind::Let {
                    pat,
                    init: Some(Box::new(init)),
                    else_blk: None,
                }
            }
            TokenKind::Lifetime(label) if self.peek_at(1) == &TokenKind::Colon => {
                self.bump();
                self.bump();
                match self.peek() {
                    TokenKind::Kw(Kw::Loop) => {
                        self.bump();
                        ExprKind::Loop {
                            label: Some(label),
                            body: self.parse_block()?,
                        }
                    }
                    TokenKind::Kw(Kw::While) => self.parse_while(Some(label))?,
                    TokenKind::Kw(Kw::For) => self.parse_for(Some(label))?,
                    TokenKind::LBrace => ExprKind::Block(self.parse_block()?),
                    _ => {
                        self.errors.push(RustParseError::UnexpectedToken {
                            expected: vec!["loop/while/for/{".into()],
                            found: self.peek().clone(),
                            span: self.span(),
                        });
                        return Err(());
                    }
                }
            }
            TokenKind::DotDot | TokenKind::DotDotEq => {
                let inclusive = self.peek() == &TokenKind::DotDotEq;
                self.bump();
                let hi = if starts_expr(self.peek()) {
                    Some(Box::new(self.parse_expr(4)?))
                } else {
                    None
                };
                ExprKind::Range {
                    lo: None,
                    hi,
                    inclusive,
                }
            }
            _ => {
                let path = self.parse_path_ctx(PathCtx::Expr)?;
                if self.eat(&TokenKind::Not) {
                    let (delim, tokens) = macros::capture_macro_args(self)?;
                    let is_asm = path
                        .segments
                        .last()
                        .map(|s| s.ident == "asm" || s.ident == "global_asm")
                        .unwrap_or(false);
                    if is_asm {
                        ExprKind::InlineAsm { tokens }
                    } else {
                        ExprKind::MacroCall(MacroInvocation {
                            path,
                            delim,
                            tokens,
                            span: start.to(self.span()),
                        })
                    }
                } else if self.at(&TokenKind::LBrace) && !self.no_struct_literal {
                    self.bump();
                    let mut fields = Vec::new();
                    let mut base = None;
                    while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                        if self.eat(&TokenKind::DotDot) {
                            base = Some(Box::new(self.parse_expr(0)?));
                            break;
                        }
                        let fspan = self.span();
                        let fname = self.ident()?;
                        let val = if self.eat(&TokenKind::Colon) {
                            self.parse_expr(0)?
                        } else {
                            Expr {
                                id: self.fresh(),
                                kind: ExprKind::Path(Path::simple(&fname, fspan)),
                                span: fspan,
                            }
                        };
                        fields.push((fname, val));
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBrace)?;
                    ExprKind::StructLit { path, fields, base }
                } else {
                    ExprKind::Path(path)
                }
            }
        };
        Ok(Expr {
            id: self.fresh(),
            kind,
            span: start.to(self.span()),
        })
    }

    /// Postfix loop: call, index, field, method, `?`, `.await`.
    fn parse_postfix(&mut self, mut e: Expr) -> Result<Expr, ()> {
        loop {
            let start = e.span;
            match self.peek() {
                TokenKind::LParen if !expr_is_block_like(&e.kind) => {
                    self.bump();
                    let mut args = Vec::new();
                    while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                        args.push(self.parse_expr(0)?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen)?;
                    e = Expr {
                        id: self.fresh(),
                        kind: ExprKind::Call {
                            func: Box::new(e),
                            args,
                        },
                        span: start.to(self.span()),
                    };
                }
                TokenKind::LBracket if !expr_is_block_like(&e.kind) => {
                    self.bump();
                    let index = self.parse_expr(0)?;
                    self.expect(&TokenKind::RBracket)?;
                    e = Expr {
                        id: self.fresh(),
                        kind: ExprKind::Index {
                            base: Box::new(e),
                            index: Box::new(index),
                        },
                        span: start.to(self.span()),
                    };
                }
                TokenKind::Dot => {
                    self.bump();
                    match self.peek().clone() {
                        TokenKind::Kw(Kw::Await) => {
                            self.bump();
                            e = Expr {
                                id: self.fresh(),
                                kind: ExprKind::Await(Box::new(e)),
                                span: start.to(self.span()),
                            };
                        }
                        TokenKind::Int { value, .. } => {
                            self.bump();
                            e = Expr {
                                id: self.fresh(),
                                kind: ExprKind::Field {
                                    receiver: Box::new(e),
                                    name: FieldName::Index(value as u32),
                                },
                                span: start.to(self.span()),
                            };
                        }
                        TokenKind::Float { text, suffix: None } => {
                            // Split chained tuple index like `x.0.1`.
                            let parts: Vec<&str> = text.split('.').collect();
                            if parts.len() == 2 {
                                if let (Ok(a), Ok(b)) =
                                    (parts[0].parse::<u32>(), parts[1].parse::<u32>())
                                {
                                    self.bump();
                                    let first = Expr {
                                        id: self.fresh(),
                                        kind: ExprKind::Field {
                                            receiver: Box::new(e),
                                            name: FieldName::Index(a),
                                        },
                                        span: start.to(self.span()),
                                    };
                                    e = Expr {
                                        id: self.fresh(),
                                        kind: ExprKind::Field {
                                            receiver: Box::new(first),
                                            name: FieldName::Index(b),
                                        },
                                        span: start.to(self.span()),
                                    };
                                    continue;
                                }
                            }
                            self.errors.push(RustParseError::UnexpectedToken {
                                expected: vec!["field name or tuple index".into()],
                                found: self.peek().clone(),
                                span: self.span(),
                            });
                            return Err(());
                        }
                        _ => {
                            let name = self.ident()?;
                            let turbofish = if self.at(&TokenKind::PathSep)
                                && self.peek_at(1) == &TokenKind::Lt
                            {
                                self.bump();
                                self.parse_angle_args().ok()
                            } else {
                                None
                            };
                            if self.at(&TokenKind::LParen) {
                                self.bump();
                                let mut args = Vec::new();
                                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                                    args.push(self.parse_expr(0)?);
                                    if !self.eat(&TokenKind::Comma) {
                                        break;
                                    }
                                }
                                self.expect(&TokenKind::RParen)?;
                                e = Expr {
                                    id: self.fresh(),
                                    kind: ExprKind::MethodCall {
                                        receiver: Box::new(e),
                                        method: name,
                                        turbofish,
                                        args,
                                    },
                                    span: start.to(self.span()),
                                };
                            } else {
                                e = Expr {
                                    id: self.fresh(),
                                    kind: ExprKind::Field {
                                        receiver: Box::new(e),
                                        name: FieldName::Named(name),
                                    },
                                    span: start.to(self.span()),
                                };
                            }
                        }
                    }
                }
                TokenKind::Question => {
                    self.bump();
                    e = Expr {
                        id: self.fresh(),
                        kind: ExprKind::TryOp(Box::new(e)),
                        span: start.to(self.span()),
                    };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn parse_if(&mut self) -> Result<ExprKind, ()> {
        self.expect(&TokenKind::Kw(Kw::If))?;
        if self.eat_kw(Kw::Let) {
            let pat = self.parse_pat()?;
            self.expect(&TokenKind::Eq)?;
            let scrutinee = self.parse_expr_no_struct()?;
            let then_blk = self.parse_block()?;
            let else_blk = if self.eat_kw(Kw::Else) {
                Some(Box::new(if self.at_kw(Kw::If) {
                    self.parse_prefix()?
                } else {
                    let b = self.parse_block()?;
                    let bspan = b.span;
                    Expr {
                        id: self.fresh(),
                        kind: ExprKind::Block(b),
                        span: bspan,
                    }
                }))
            } else {
                None
            };
            return Ok(ExprKind::IfLet {
                pat,
                scrutinee: Box::new(scrutinee),
                then_blk,
                else_blk,
            });
        }
        let cond = self.parse_expr_no_struct()?;
        let then_blk = self.parse_block()?;
        let else_blk = if self.eat_kw(Kw::Else) {
            Some(Box::new(if self.at_kw(Kw::If) {
                self.parse_prefix()?
            } else {
                let b = self.parse_block()?;
                let bspan = b.span;
                Expr {
                    id: self.fresh(),
                    kind: ExprKind::Block(b),
                    span: bspan,
                }
            }))
        } else {
            None
        };
        Ok(ExprKind::If {
            cond: Box::new(cond),
            then_blk,
            else_blk,
        })
    }

    fn parse_while(&mut self, label: Option<String>) -> Result<ExprKind, ()> {
        self.expect(&TokenKind::Kw(Kw::While))?;
        if self.eat_kw(Kw::Let) {
            let pat = self.parse_pat()?;
            self.expect(&TokenKind::Eq)?;
            let scrutinee = self.parse_expr_no_struct()?;
            let body = self.parse_block()?;
            return Ok(ExprKind::WhileLet {
                label,
                pat,
                scrutinee: Box::new(scrutinee),
                body,
            });
        }
        let cond = self.parse_expr_no_struct()?;
        let body = self.parse_block()?;
        Ok(ExprKind::While {
            label,
            cond: Box::new(cond),
            body,
        })
    }

    fn parse_for(&mut self, label: Option<String>) -> Result<ExprKind, ()> {
        self.expect(&TokenKind::Kw(Kw::For))?;
        let pat = self.parse_pat()?;
        self.expect(&TokenKind::Kw(Kw::In))?;
        let iter = self.parse_expr_no_struct()?;
        let body = self.parse_block()?;
        Ok(ExprKind::For {
            label,
            pat,
            iter: Box::new(iter),
            body,
        })
    }

    fn parse_match(&mut self) -> Result<ExprKind, ()> {
        self.expect(&TokenKind::Kw(Kw::Match))?;
        let scrutinee = self.parse_expr_no_struct()?;
        self.expect(&TokenKind::LBrace)?;
        let mut arms = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let astart = self.span();
            let attrs = self.parse_attrs(false);
            let pat = self.parse_pat()?;
            let guard = if self.eat_kw(Kw::If) {
                Some(self.parse_expr(0)?)
            } else {
                None
            };
            self.expect(&TokenKind::FatArrow)?;
            let starts_block = matches!(
                self.peek(),
                TokenKind::LBrace
                    | TokenKind::Kw(Kw::If | Kw::Match | Kw::Loop | Kw::While | Kw::For)
                    | TokenKind::Lifetime(_)
            ) || matches!(
                (self.peek(), self.peek_at(1)),
                (
                    TokenKind::Kw(Kw::Unsafe | Kw::Async | Kw::Const),
                    TokenKind::LBrace
                )
            );
            let body = if starts_block {
                let p = self.parse_prefix()?;
                if matches!(self.peek(), TokenKind::Dot | TokenKind::Question) {
                    self.parse_postfix(p)?
                } else {
                    p
                }
            } else {
                self.parse_expr(0)?
            };
            let block_like = expr_is_block_like(&body.kind);
            let span = astart.to(body.span);
            arms.push(MatchArm {
                attrs,
                pat,
                guard,
                body,
                span,
            });
            if !self.eat(&TokenKind::Comma) && !self.at(&TokenKind::RBrace) && !block_like {
                self.errors.push(RustParseError::UnexpectedToken {
                    expected: vec![",".into(), "}".into()],
                    found: self.peek().clone(),
                    span: self.span(),
                });
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    fn parse_closure(&mut self) -> Result<ExprKind, ()> {
        let is_async = self.eat_kw(Kw::Async);
        let is_move = self.eat_kw(Kw::Move);
        let mut params = Vec::new();
        if self.eat(&TokenKind::OrOr) {
            // zero params
        } else {
            self.expect(&TokenKind::Or)?;
            while !self.at(&TokenKind::Or) && !self.at(&TokenKind::Eof) {
                let pat = self.parse_pat_single()?;
                let ty = if self.eat(&TokenKind::Colon) {
                    self.parse_ty()?
                } else {
                    Ty {
                        id: self.fresh(),
                        kind: TyKind::Infer,
                        span: pat.span,
                    }
                };
                let span = pat.span.to(ty.span);
                params.push(FnParam { pat, ty, span });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::Or)?;
        }
        let ret = if self.eat(&TokenKind::RArrow) {
            let t = self.parse_ty()?;
            if !self.at(&TokenKind::LBrace) {
                self.errors.push(RustParseError::UnexpectedToken {
                    expected: vec!["{ after closure return type".into()],
                    found: self.peek().clone(),
                    span: self.span(),
                });
            }
            Some(t)
        } else {
            None
        };
        let body = self.parse_expr(0)?;
        Ok(ExprKind::Closure {
            is_move,
            is_async,
            params,
            ret,
            body: Box::new(body),
        })
    }
}

fn expr_is_block_like(k: &ExprKind) -> bool {
    matches!(
        k,
        ExprKind::Block(_)
            | ExprKind::UnsafeBlock(_)
            | ExprKind::AsyncBlock { .. }
            | ExprKind::ConstBlock(_)
            | ExprKind::TryBlock(_)
            | ExprKind::If { .. }
            | ExprKind::IfLet { .. }
            | ExprKind::While { .. }
            | ExprKind::WhileLet { .. }
            | ExprKind::For { .. }
            | ExprKind::Loop { .. }
            | ExprKind::Match { .. }
    )
}

impl Path {
    /// Single-segment path helper (used for recovery and doc attrs).
    pub fn simple(name: &str, span: Span) -> Path {
        Path {
            leading_colon: false,
            segments: vec![PathSegment {
                ident: name.to_string(),
                args: None,
                span,
            }],
            span,
        }
    }
}

/// Infix binding-power table. Returns `(l_bp, r_bp, op, is_assign, is_range)`.
fn infix_bp(t: &TokenKind) -> Option<(u8, u8, Option<BinOp>, bool, bool)> {
    Some(match t {
        TokenKind::Eq => (2, 1, None, true, false),
        TokenKind::PlusEq => (2, 1, Some(BinOp::Add), true, false),
        TokenKind::MinusEq => (2, 1, Some(BinOp::Sub), true, false),
        TokenKind::StarEq => (2, 1, Some(BinOp::Mul), true, false),
        TokenKind::SlashEq => (2, 1, Some(BinOp::Div), true, false),
        TokenKind::PercentEq => (2, 1, Some(BinOp::Rem), true, false),
        TokenKind::AndEq => (2, 1, Some(BinOp::BitAnd), true, false),
        TokenKind::OrEq => (2, 1, Some(BinOp::BitOr), true, false),
        TokenKind::CaretEq => (2, 1, Some(BinOp::BitXor), true, false),
        TokenKind::ShlEq => (2, 1, Some(BinOp::Shl), true, false),
        TokenKind::ShrEq => (2, 1, Some(BinOp::Shr), true, false),
        TokenKind::DotDot => (4, 3, None, false, true),
        TokenKind::DotDotEq => (4, 3, None, false, true),
        TokenKind::OrOr => (5, 6, Some(BinOp::Or), false, false),
        TokenKind::AndAnd => (7, 8, Some(BinOp::And), false, false),
        TokenKind::EqEq => (9, 10, Some(BinOp::Eq), false, false),
        TokenKind::Ne => (9, 10, Some(BinOp::Ne), false, false),
        TokenKind::Lt => (9, 10, Some(BinOp::Lt), false, false),
        TokenKind::Le => (9, 10, Some(BinOp::Le), false, false),
        TokenKind::Gt => (9, 10, Some(BinOp::Gt), false, false),
        TokenKind::Ge => (9, 10, Some(BinOp::Ge), false, false),
        TokenKind::Or => (11, 12, Some(BinOp::BitOr), false, false),
        TokenKind::Caret => (13, 14, Some(BinOp::BitXor), false, false),
        TokenKind::And => (15, 16, Some(BinOp::BitAnd), false, false),
        TokenKind::Shl => (17, 18, Some(BinOp::Shl), false, false),
        TokenKind::Shr => (17, 18, Some(BinOp::Shr), false, false),
        TokenKind::Plus => (19, 20, Some(BinOp::Add), false, false),
        TokenKind::Minus => (19, 20, Some(BinOp::Sub), false, false),
        TokenKind::Star => (21, 22, Some(BinOp::Mul), false, false),
        TokenKind::Slash => (21, 22, Some(BinOp::Div), false, false),
        TokenKind::Percent => (21, 22, Some(BinOp::Rem), false, false),
        _ => return None,
    })
}

/// Expression-start predicate (for optional range endpoints / return values).
fn starts_expr(t: &TokenKind) -> bool {
    matches!(
        t,
        TokenKind::Ident(_)
            | TokenKind::RawIdent(_)
            | TokenKind::Int { .. }
            | TokenKind::Float { .. }
            | TokenKind::Str { .. }
            | TokenKind::ByteStr { .. }
            | TokenKind::Char(_)
            | TokenKind::Byte(_)
            | TokenKind::LParen
            | TokenKind::LBracket
            | TokenKind::LBrace
            | TokenKind::Minus
            | TokenKind::Not
            | TokenKind::Star
            | TokenKind::And
            | TokenKind::AndAnd
            | TokenKind::Or
            | TokenKind::OrOr
            | TokenKind::DotDot
            | TokenKind::DotDotEq
            | TokenKind::Kw(
                Kw::If
                    | Kw::Match
                    | Kw::While
                    | Kw::For
                    | Kw::Loop
                    | Kw::Unsafe
                    | Kw::Async
                    | Kw::Move
                    | Kw::Return
                    | Kw::Break
                    | Kw::Continue
                    | Kw::Let
                    | Kw::True
                    | Kw::False
                    | Kw::Const
                    | Kw::SelfLower
                    | Kw::SelfUpper
                    | Kw::Crate
                    | Kw::Super
            )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_smoke() {
        let (t, _) = crate::lexer::tokenize("fn f() -> i32 { 1 + 2 * 3 }");
        let m = Parser::new(t).parse_module();
        assert_eq!(m.items.len(), 1);
    }
}
