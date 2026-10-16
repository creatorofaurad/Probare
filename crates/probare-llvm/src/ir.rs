//! AST for the supported LLVM IR subset.

use std::fmt;

/// An LLVM IR type.
///
/// Only `Void`, `Int` (width 1/8/16/32/64), `Array` and `Ptr` are supported by
/// the lowering. Everything else is carried through the parser so it can be
/// reported as `Unsupported` with a precise name rather than ignored.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// `void`.
    Void,
    /// `iN` for N in {1, 8, 16, 32, 64, ...}.
    Int(u32),
    /// `[N x T]`.
    Array(u64, Box<Type>),
    /// Opaque `ptr`.
    Ptr,
    /// Floating-point type by bit width (`half`=16, `float`=32, `double`=64, ...).
    Float(u32),
    /// `<N x T>` vector.
    Vector(u64, Box<Type>),
    /// `label`.
    Label,
    /// `metadata`.
    Metadata,
    /// Any other type name, kept verbatim for a precise `Unsupported` message.
    Other(String),
}

impl Type {
    /// The bit width for `Int`, `Float`, or `None`.
    pub fn bit_width(&self) -> Option<u32> {
        match self {
            Type::Int(w) | Type::Float(w) => Some(*w),
            _ => None,
        }
    }

    /// Whether the lowering supports this type (T5 subset).
    pub fn is_supported(&self) -> bool {
        match self {
            Type::Void | Type::Array(_, _) | Type::Ptr => true,
            Type::Int(w) => matches!(w, 1 | 8 | 16 | 32 | 64),
            Type::Float(_) | Type::Vector(_, _) | Type::Label | Type::Metadata | Type::Other(_) => {
                false
            }
        }
    }

    /// A human-readable name for `Unsupported` reporting.
    pub fn unsupported_name(&self) -> String {
        match self {
            Type::Void => "void".to_string(),
            Type::Int(w) => format!("i{w}"),
            Type::Array(n, e) => format!("[{n} x {}]", e.unsupported_name()),
            Type::Ptr => "ptr".to_string(),
            Type::Float(16) => "half".to_string(),
            Type::Float(32) => "float".to_string(),
            Type::Float(64) => "double".to_string(),
            Type::Float(w) => format!("fp{w}"),
            Type::Vector(n, e) => format!("<{n} x {}>", e.unsupported_name()),
            Type::Label => "label".to_string(),
            Type::Metadata => "metadata".to_string(),
            Type::Other(s) => s.clone(),
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Void => write!(f, "void"),
            Type::Int(w) => write!(f, "i{w}"),
            Type::Array(n, e) => write!(f, "[{n} x {e}]"),
            Type::Ptr => write!(f, "ptr"),
            Type::Float(16) => write!(f, "half"),
            Type::Float(32) => write!(f, "float"),
            Type::Float(64) => write!(f, "double"),
            Type::Float(w) => write!(f, "fp{w}"),
            Type::Vector(n, e) => write!(f, "<{n} x {e}>"),
            Type::Label => write!(f, "label"),
            Type::Metadata => write!(f, "metadata"),
            Type::Other(s) => write!(f, "{s}"),
        }
    }
}

/// An operand to an instruction: an SSA local, a constant, or a block label.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    /// `%name` SSA value (function parameter or instruction result).
    Local(String),
    /// Integer constant, stored as the signed value it was written with
    /// (e.g. `-1`, `1000`, `-2147483648`). The bit width is determined from
    /// the surrounding instruction type during lowering.
    ConstInt(i128),
    /// `true` / `false`.
    ConstBool(bool),
    /// `null`.
    ConstNull,
    /// Floating-point literal (kept verbatim; the type is unsupported).
    ConstFloat(String),
    /// `label %block` reference (phi incoming edge / br target).
    Block(String),
}

impl Operand {
    /// The local name if this is an SSA local reference.
    pub fn as_local(&self) -> Option<&str> {
        match self {
            Operand::Local(s) => Some(s),
            _ => None,
        }
    }
}

/// Integer comparison predicates (all ten LLVM icmp forms).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ICmpPred {
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// Signed less-than.
    Slt,
    /// Signed less-or-equal.
    Sle,
    /// Signed greater-than.
    Sgt,
    /// Signed greater-or-equal.
    Sge,
    /// Unsigned less-than.
    Ult,
    /// Unsigned less-or-equal.
    Ule,
    /// Unsigned greater-than.
    Ugt,
    /// Unsigned greater-or-equal.
    Uge,
}

impl ICmpPred {
    /// Parse an icmp predicate token.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "eq" => ICmpPred::Eq,
            "ne" => ICmpPred::Ne,
            "slt" => ICmpPred::Slt,
            "sle" => ICmpPred::Sle,
            "sgt" => ICmpPred::Sgt,
            "sge" => ICmpPred::Sge,
            "ult" => ICmpPred::Ult,
            "ule" => ICmpPred::Ule,
            "ugt" => ICmpPred::Ugt,
            "uge" => ICmpPred::Uge,
            _ => return None,
        })
    }
}

/// Binary arithmetic / bitwise operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Signed division.
    SDiv,
    /// Unsigned division.
    UDiv,
    /// Signed remainder.
    SRem,
    /// Unsigned remainder.
    URem,
    /// Shift left.
    Shl,
    /// Logical shift right.
    LShr,
    /// Arithmetic shift right.
    AShr,
    /// Bitwise and.
    And,
    /// Bitwise or.
    Or,
    /// Bitwise xor.
    Xor,
}

impl BinOp {
    /// Parse a binary opcode token (the flags `nsw`/`nuw` are parsed separately).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "add" => BinOp::Add,
            "sub" => BinOp::Sub,
            "mul" => BinOp::Mul,
            "sdiv" => BinOp::SDiv,
            "udiv" => BinOp::UDiv,
            "srem" => BinOp::SRem,
            "urem" => BinOp::URem,
            "shl" => BinOp::Shl,
            "lshr" => BinOp::LShr,
            "ashr" => BinOp::AShr,
            "and" => BinOp::And,
            "or" => BinOp::Or,
            "xor" => BinOp::Xor,
            _ => return None,
        })
    }
}

/// A single instruction in a basic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inst {
    /// Binary operation `%r = op <ty> <lhs>, <rhs>`.
    BinOp {
        /// The operation.
        op: BinOp,
        /// No-signed-wrap flag.
        nsw: bool,
        /// No-unsigned-wrap flag.
        nuw: bool,
        /// Operand/result type.
        ty: Type,
        /// Left operand.
        lhs: Operand,
        /// Right operand.
        rhs: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = icmp <pred> <ty> <lhs>, <rhs>`.
    ICmp {
        /// Comparison predicate.
        pred: ICmpPred,
        /// Operand type.
        ty: Type,
        /// Left operand.
        lhs: Operand,
        /// Right operand.
        rhs: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = select i1 <cond>, <ty> <t>, <ty> <f>`.
    Select {
        /// Operand type.
        ty: Type,
        /// Condition (i1).
        cond: Operand,
        /// True value.
        t: Operand,
        /// False value.
        f: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = trunc <from> <val> to <to>`.
    Trunc {
        /// Source type.
        from: Type,
        /// Destination type.
        to: Type,
        /// Operand value.
        val: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = zext <from> <val> to <to>`.
    ZExt {
        /// Source type.
        from: Type,
        /// Destination type.
        to: Type,
        /// Operand value.
        val: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = sext <from> <val> to <to>`.
    SExt {
        /// Source type.
        from: Type,
        /// Destination type.
        to: Type,
        /// Operand value.
        val: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = phi <ty> [ <v1>, %b1 ], [ <v2>, %b2 ], ...`.
    Phi {
        /// Result type.
        ty: Type,
        /// Incoming `(value, from-block)` pairs.
        incoming: Vec<(Operand, String)>,
        /// SSA result name.
        result: String,
    },
    /// `%r = call <ret> @<callee>(<args>)` (result absent for `void` calls).
    Call {
        /// Return type.
        ret_ty: Type,
        /// Callee name (without `@`).
        callee: String,
        /// Arguments `(value, type)`.
        args: Vec<(Operand, Type)>,
        /// SSA result name, if the call has one.
        result: Option<String>,
    },
    /// `llvm.assume(<cond>)`.
    Assume {
        /// Assumed condition.
        cond: Operand,
    },
    /// `ret <ty> <value>` or `ret void`.
    Ret {
        /// Return value and type, if not `void`.
        value: Option<(Operand, Type)>,
    },
    /// `br i1 <cond>, label %t, label %f`.
    BrCond {
        /// Branch condition.
        cond: Operand,
        /// True target block.
        true_label: String,
        /// False target block.
        false_label: String,
    },
    /// `br label %dest`.
    BrUncond {
        /// Target block.
        dest: String,
    },
    /// `unreachable`.
    Unreachable,
    /// Unwinding assertion (T7): the loop would iterate more than the unwind
    /// bound. Lowers to `PC => false` with kind `Unwind`.
    Unwind,
    /// A known but unsupported opcode (float, memory, control flow, etc.).
    /// Parsed so the surrounding function structure survives; the lowering
    /// rejects the whole function as `Unsupported` with this opcode name.
    Unsupported {
        /// The opcode (or construct) name.
        opcode: String,
    },
}

impl Inst {
    /// The SSA result name this instruction defines, if any.
    pub fn result(&self) -> Option<&str> {
        match self {
            Inst::BinOp { result, .. }
            | Inst::ICmp { result, .. }
            | Inst::Select { result, .. }
            | Inst::Trunc { result, .. }
            | Inst::ZExt { result, .. }
            | Inst::SExt { result, .. }
            | Inst::Phi { result, .. } => Some(result),
            Inst::Call { result, .. } => result.as_deref(),
            Inst::Assume { .. }
            | Inst::Ret { .. }
            | Inst::BrCond { .. }
            | Inst::BrUncond { .. }
            | Inst::Unreachable
            | Inst::Unwind
            | Inst::Unsupported { .. } => None,
        }
    }
}

/// A basic block: a name and a sequence of instructions (terminator last).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Block label (e.g. `entry`, `4`, `while.cond`).
    pub name: String,
    /// Instructions, with the terminator last.
    pub insts: Vec<Inst>,
}

/// A function definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// Function name without the leading `@`.
    pub name: String,
    /// Return type.
    pub ret_ty: Type,
    /// Parameters: `(name, type)`.
    pub params: Vec<(String, Type)>,
    /// Basic blocks in source order.
    pub blocks: Vec<Block>,
}

/// A parsed LLVM IR module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Functions defined in the file (source order).
    pub functions: Vec<Function>,
}
