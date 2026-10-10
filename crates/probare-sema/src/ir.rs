//! Typed intermediate representation and semantic analysis structures.
//!
//! Shared by `probare-interp`, `probare-sema`, and `probare-vcgen`.

use probare_core::{IntTy, Span};

/// Types in Probare-core (spec section 2.1).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// `bool`
    Bool,
    /// Fixed-width integer (`u8`..`u64`, `i8`..`i64`).
    Int(IntTy),
    /// Fixed array `[T; N]` where `T` is scalar.
    Array(Box<Type>, usize),
}

/// Unary operators (spec section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    /// Arithmetic negation `-`
    Neg,
    /// Logical negation `!`
    Not,
    /// Bitwise NOT `~`
    BitNot,
}

/// Binary operators (spec section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Typed expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    /// Typed expression kind.
    pub kind: ExprKind,
    /// Deduced type of expression.
    pub ty: Type,
    /// Source span.
    pub span: Span,
}

/// Kinds of executable and spec expressions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
    /// Boolean literal.
    BoolLit(bool),
    /// Integer literal.
    IntLit(i128),
    /// Variable reference.
    Var(String),
    /// Array indexing `expr[index]`.
    Index(Box<Expr>, Box<Expr>),
    /// Function call `name(args...)`.
    Call(String, Vec<Expr>),
    /// Unary operation `op e`.
    Unary(UnOp, Box<Expr>),
    /// Binary operation `lhs op rhs`.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// Cast `e as T`.
    Cast(Box<Expr>, Type),

    // Spec-only expressions (spec section 2.2):
    /// Spec return value reference `result`.
    Result,
    /// Spec entry value reference `old(e)`.
    Old(Box<Expr>),
    /// Spec implication `P ==> Q`.
    Implies(Box<Expr>, Box<Expr>),
    /// Spec bounded universal quantifier `forall x in lo..hi: spec`.
    Forall {
        /// Bound variable name.
        var: String,
        /// Half-open lower bound (inclusive).
        lo: Box<Expr>,
        /// Half-open upper bound (exclusive).
        hi: Box<Expr>,
        /// Body predicate.
        body: Box<Expr>,
    },
    /// Spec bounded existential quantifier `exists x in lo..hi: spec`.
    Exists {
        /// Bound variable name.
        var: String,
        /// Half-open lower bound (inclusive).
        lo: Box<Expr>,
        /// Half-open upper bound (exclusive).
        hi: Box<Expr>,
        /// Body predicate.
        body: Box<Expr>,
    },
}

/// Target for assignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LValue {
    /// Simple variable `x = e`.
    Var(String, Span),
    /// Array index assignment `a[i] = e`.
    Index(String, Box<Expr>, Span),
}

/// Statements (spec section 2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    /// Local declaration: `let [mut] x: T = e;`.
    Let {
        /// Variable name.
        name: String,
        /// Variable type.
        ty: Type,
        /// Mutable flag.
        is_mut: bool,
        /// Initializer.
        init: Expr,
        /// Span.
        span: Span,
    },
    /// Assignment to lvalue: `x = e;` or `a[i] = e;`.
    Assign {
        /// Destination lvalue.
        lhs: LValue,
        /// Source value.
        rhs: Expr,
        /// Span.
        span: Span,
    },
    /// Conditional branch `if c { then_branch } else { else_branch }`.
    If {
        /// Condition expression (must be `bool`).
        cond: Expr,
        /// Consequent block.
        then_block: Vec<Stmt>,
        /// Optional alternative block.
        else_block: Vec<Stmt>,
        /// Span.
        span: Span,
    },
    /// While loop `while cond { invariant I; } decreases V; { body }`.
    While {
        /// Loop condition.
        cond: Expr,
        /// Loop invariants.
        invariants: Vec<Expr>,
        /// Termination variant.
        decreases: Expr,
        /// Loop body statements.
        body: Vec<Stmt>,
        /// Span.
        span: Span,
    },
    /// Assertion statement `assert spec;`.
    Assert {
        /// Assertion predicate.
        cond: Expr,
        /// Span.
        span: Span,
    },
    /// Return statement `return [e];`.
    Return {
        /// Optional returned value.
        val: Option<Expr>,
        /// Span.
        span: Span,
    },
}

/// Function parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Parameter identifier.
    pub name: String,
    /// Parameter type.
    pub ty: Type,
    /// Parameter span.
    pub span: Span,
}

/// Typed function declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnDecl {
    /// Function identifier.
    pub name: String,
    /// Ordered parameters.
    pub params: Vec<Param>,
    /// Return type (None for unit / void).
    pub ret_ty: Option<Type>,
    /// Preconditions `requires spec;`.
    pub requires: Vec<Expr>,
    /// Postconditions `ensures spec;`.
    pub ensures: Vec<Expr>,
    /// Function body statements.
    pub body: Vec<Stmt>,
    /// Full declaration span.
    pub span: Span,
}

/// Complete typed program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Functions in source declaration order.
    pub functions: Vec<FnDecl>,
}
