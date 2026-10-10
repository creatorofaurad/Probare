//! Abstract Syntax Tree for Probare-core (spec section 2).

use probare_core::{IntTy, Span};

/// A node wrapped with its source span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spanned<T> {
    /// Inner AST node.
    pub node: T,
    /// Exact byte range in source.
    pub span: Span,
}

impl<T> Spanned<T> {
    /// Constructs a new spanned node.
    pub const fn new(node: T, span: Span) -> Self {
        Self { node, span }
    }
}

/// A Probare-core type (spec section 2.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    /// `bool`
    Bool,
    /// Fixed-width integer (`u8`..`u64`, `i8`..`i64`).
    Int(IntTy),
    /// Fixed-size array `[T; N]`.
    Array(Box<Ty>, u64),
}

/// Unary operators (spec section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    /// Arithmetic negation `-`
    Neg,
    /// Logical negation `!`
    Not,
    /// Bitwise NOT `~`
    BitNot,
}

/// Binary operators (spec section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    /// Arithmetic addition `+`
    Add,
    /// Arithmetic subtraction `-`
    Sub,
    /// Arithmetic multiplication `*`
    Mul,
    /// Integer division `/`
    Div,
    /// Remainder `%`
    Rem,
    /// Bitwise AND `&`
    BitAnd,
    /// Bitwise OR `|`
    BitOr,
    /// Bitwise XOR `^`
    BitXor,
    /// Shift left `<<`
    Shl,
    /// Shift right `>>`
    Shr,
    /// Equality `==`
    Eq,
    /// Inequality `!=`
    Ne,
    /// Less than `<`
    Lt,
    /// Less than or equal `<=`
    Le,
    /// Greater than `>`
    Gt,
    /// Greater than or equal `>=`
    Ge,
    /// Short-circuit AND `&&`
    And,
    /// Short-circuit OR `||`
    Or,
}

/// Literal values in expressions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Literal {
    /// Boolean literal `true` or `false`.
    Bool(bool),
    /// Integer literal with value and optional explicit type suffix.
    Int(i128, Option<IntTy>),
}

/// Executable expressions (spec section 2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    /// Literal constant.
    Literal(Literal),
    /// Variable reference.
    Var(String),
    /// Array indexing `expr[index]`.
    Index(Box<Spanned<Expr>>, Box<Spanned<Expr>>),
    /// Function call `name(args...)`.
    Call(String, Vec<Spanned<Expr>>),
    /// Unary operation `op expr`.
    UnOp(UnOp, Box<Spanned<Expr>>),
    /// Binary operation `lhs op rhs`.
    BinOp(BinOp, Box<Spanned<Expr>>, Box<Spanned<Expr>>),
    /// Explicit cast `expr as Ty`.
    Cast(Box<Spanned<Expr>>, Ty),
}

/// Specification expressions (spec section 2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spec {
    /// Literal constant.
    Literal(Literal),
    /// Variable reference.
    Var(String),
    /// Array indexing `spec[index]`.
    Index(Box<Spanned<Spec>>, Box<Spanned<Spec>>),
    /// Function call `name(args...)`.
    Call(String, Vec<Spanned<Spec>>),
    /// Unary operation `op spec`.
    UnOp(UnOp, Box<Spanned<Spec>>),
    /// Binary operation `lhs op rhs`.
    BinOp(BinOp, Box<Spanned<Spec>>, Box<Spanned<Spec>>),
    /// Explicit cast `spec as Ty`.
    Cast(Box<Spanned<Spec>>, Ty),
    /// Return value reference `result`.
    Result,
    /// Old value reference `old(spec)`.
    Old(Box<Spanned<Spec>>),
    /// Spec implication `lhs ==> rhs`.
    Implies(Box<Spanned<Spec>>, Box<Spanned<Spec>>),
    /// Bounded universal quantifier `forall var in lo..hi: spec`.
    ForAll {
        /// Bound variable name.
        var: String,
        /// Inclusive lower bound expression.
        lo: Box<Spanned<Spec>>,
        /// Exclusive upper bound expression.
        hi: Box<Spanned<Spec>>,
        /// Body specification.
        body: Box<Spanned<Spec>>,
    },
    /// Bounded existential quantifier `exists var in lo..hi: spec`.
    Exists {
        /// Bound variable name.
        var: String,
        /// Inclusive lower bound expression.
        lo: Box<Spanned<Spec>>,
        /// Exclusive upper bound expression.
        hi: Box<Spanned<Spec>>,
        /// Body specification.
        body: Box<Spanned<Spec>>,
    },
}

/// Left-hand side assignment target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LValue {
    /// Variable assignment `x = expr`.
    Var(String),
    /// Array element assignment `arr[idx] = expr`.
    Index(String, Box<Spanned<Expr>>),
}

/// Statements (spec section 2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    /// Local declaration: `let [mut] x: T = expr;`.
    Let {
        /// Variable name.
        name: String,
        /// Declared type.
        ty: Ty,
        /// Mutability flag.
        is_mut: bool,
        /// Initializer expression.
        init: Spanned<Expr>,
    },
    /// Assignment: `lvalue = expr;`.
    Assign {
        /// Destination target.
        lhs: Spanned<LValue>,
        /// Expression assigned.
        rhs: Spanned<Expr>,
    },
    /// Conditional branching: `if cond { then } [else { else }]`.
    If {
        /// Condition expression.
        cond: Spanned<Expr>,
        /// Then block.
        then_block: Vec<Spanned<Stmt>>,
        /// Optional else block.
        else_block: Option<Vec<Spanned<Stmt>>>,
    },
    /// While loop: `while cond { invariant I; } decreases V; { body }`.
    While {
        /// Loop condition.
        cond: Spanned<Expr>,
        /// Invariants.
        invariants: Vec<Spanned<Spec>>,
        /// Decreases variant.
        decreases: Spanned<Expr>,
        /// Loop body.
        body: Vec<Spanned<Stmt>>,
    },
    /// Assertion statement: `assert spec;`.
    Assert(Spanned<Spec>),
    /// Return statement: `return [expr];`.
    Return(Option<Spanned<Expr>>),
    /// Call statement: `name(args);`.
    Call(String, Vec<Spanned<Expr>>),
    /// Block statement: `{ stmt* }`.
    Block(Vec<Spanned<Stmt>>),
}

/// Function parameter declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Parameter identifier.
    pub name: String,
    /// Parameter type.
    pub ty: Ty,
    /// Parameter span.
    pub span: Span,
}

/// Function declaration (spec section 2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnDecl {
    /// Function name.
    pub name: String,
    /// Formal parameters.
    pub params: Vec<Param>,
    /// Optional return type (`None` means unit/void).
    pub ret_ty: Option<Ty>,
    /// Precondition contracts.
    pub requires: Vec<Spanned<Spec>>,
    /// Postcondition contracts.
    pub ensures: Vec<Spanned<Spec>>,
    /// Function body statements.
    pub body: Vec<Spanned<Stmt>>,
    /// Full declaration span.
    pub span: Span,
}

/// Complete parsed program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Function declarations in source order.
    pub fns: Vec<FnDecl>,
}
