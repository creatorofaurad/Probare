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
    /// Anonymous literal struct `{ T0, T1, ... }` (e.g. overflow intrinsic return `{ i32, i1 }`).
    Struct(Vec<Type>),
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

    /// Whether the lowering supports this type (T5 subset + arbitrary bitvectors up to 1026 bits).
    pub fn is_supported(&self) -> bool {
        match self {
            Type::Void | Type::Array(_, _) | Type::Ptr | Type::Float(_) | Type::Vector(_, _) => {
                true
            }
            Type::Struct(fields) => fields.iter().all(Type::is_supported),
            Type::Int(w) => *w >= 1 && *w <= 1026,
            Type::Label | Type::Metadata | Type::Other(_) => false,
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
            Type::Struct(fields) => {
                let inner: Vec<String> = fields.iter().map(Type::unsupported_name).collect();
                format!("{{ {} }}", inner.join(", "))
            }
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
            Type::Struct(fields) => {
                let inner: Vec<String> = fields.iter().map(ToString::to_string).collect();
                write!(f, "{{ {} }}", inner.join(", "))
            }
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
    /// Arbitrary wide integer constant literal string (supports up to 1026 bits, decimal or hex).
    ConstBigInt(String),
    /// `true` / `false`.
    ConstBool(bool),
    /// `null`.
    ConstNull,
    /// `inttoptr (i64 <val> to ptr)` constant / sentinel pointer (e.g. `ERR_PTR`, tagged `1`).
    ConstPtrInt(i128),
    /// `@name` global variable or function symbol reference.
    Global(String),
    /// Constant GEP off `@name`: `getelementptr(..., ptr @name, i64 offset)`.
    GlobalOffset(String, i64),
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
    /// Unsigned saturating add.
    UAddSat,
    /// Unsigned saturating sub.
    USubSat,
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

/// Atomic read-modify-write sub-operations (`atomicrmw <op>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AtomicRmwOp {
    /// `atomicrmw add`.
    Add,
    /// `atomicrmw sub`.
    Sub,
    /// `atomicrmw xchg`.
    Xchg,
    /// `atomicrmw and`.
    And,
    /// `atomicrmw or`.
    Or,
    /// `atomicrmw xor`.
    Xor,
}

impl AtomicRmwOp {
    /// Parses an `atomicrmw` sub-opcode token.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "add" => Self::Add,
            "sub" => Self::Sub,
            "xchg" => Self::Xchg,
            "and" => Self::And,
            "or" => Self::Or,
            "xor" => Self::Xor,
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
    /// Integer min/max intrinsic `%r = @llvm.[u|s][min|max].* <ty> <lhs>, <rhs>`.
    MinMax {
        /// Comparison predicate used for the min/max decision.
        pred: ICmpPred,
        /// Operand/result type.
        ty: Type,
        /// Left operand.
        lhs: Operand,
        /// Right operand.
        rhs: Operand,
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
    /// `%r = call <ret> %<callee>(<args>)` (indirect function-pointer call).
    /// Soundly over-approximated during lowering: may read/write any memory,
    /// returns an unconstrained symbolic value of `ret_ty`, and marks potentially
    /// aliased pointers so downstream pointer checks become `UNKNOWN`.
    IndirectCall {
        /// Return type.
        ret_ty: Type,
        /// Callee SSA operand (function-pointer register).
        callee: Operand,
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
    /// `%p = alloca <ty>[, align <n>]` (T8 memory model).
    Alloca {
        /// The allocated type (array or struct; scalars are `Unsupported`).
        ty: Type,
        /// SSA result name.
        result: String,
    },
    /// `%v = load [atomic] [volatile] <ty>, ptr [addrspace(N)] <ptr>[, align <n>]` (T8).
    Load {
        /// Whether `atomic` was present on the load.
        atomic: bool,
        /// Whether `volatile` was present on the load.
        volatile: bool,
        /// Pointer address space (`0` default, `1` = `__user`, `3` = `__iomem`).
        addrspace: u32,
        /// Loaded element type.
        ty: Type,
        /// Pointer operand.
        ptr: Operand,
        /// SSA result name.
        result: String,
    },
    /// `store [atomic] [volatile] <ty> <val>, ptr [addrspace(N)] <ptr>[, align <n>]` (T8).
    Store {
        /// Whether `atomic` was present on the store.
        atomic: bool,
        /// Whether `volatile` was present on the store.
        volatile: bool,
        /// Pointer address space (`0` default, `1` = `__user`, `3` = `__iomem`).
        addrspace: u32,
        /// Stored element type.
        ty: Type,
        /// Value operand.
        val: Operand,
        /// Pointer operand.
        ptr: Operand,
    },
    /// `%q = getelementptr [inbounds] <ty>, ptr <base>, <indices...>` (T8).
    GetElementPtr {
        /// Whether `inbounds` was present.
        inbounds: bool,
        /// The source-element type (array or struct).
        ty: Type,
        /// Base pointer operand.
        base: Operand,
        /// Index operands with their types.
        indices: Vec<(Operand, Type)>,
        /// SSA result name.
        result: String,
    },
    /// `%r = atomicrmw [volatile] <op> ptr <ptr>, <ty> <val> <ordering>`.
    AtomicRmw {
        /// Atomic sub-operation (`add`, `sub`, `xchg`, ...).
        op: AtomicRmwOp,
        /// Target pointer operand.
        ptr: Operand,
        /// Value and result integer type.
        ty: Type,
        /// Right-hand-side operand.
        val: Operand,
        /// Memory ordering token (`monotonic`, `acquire`, `release`, `acq_rel`, `seq_cst`).
        ordering: String,
        /// SSA result name receiving the old value.
        result: String,
    },
    /// `fence [syncscope(...)] <ordering>` memory barrier instruction.
    Fence {
        /// Memory ordering token (`acquire`, `release`, `acq_rel`, `seq_cst`, `asm_barrier`).
        ordering: String,
    },
    /// `%r = ptrtoint ptr <val> to <to>` or LLVM 22 `%r = ptrtoaddr ptr <val> to <to>`.
    PtrToInt {
        /// Pointer operand.
        val: Operand,
        /// Target integer type.
        to: Type,
        /// SSA result name.
        result: String,
    },
    /// `%r = inttoptr <from> <val> to <to>`.
    IntToPtr {
        /// Integer operand.
        val: Operand,
        /// Source integer type.
        from: Type,
        /// Target pointer type.
        to: Type,
        /// SSA result name.
        result: String,
    },
    /// `%r = freeze <ty> <val>`.
    Freeze {
        /// Operand/result type.
        ty: Type,
        /// Operand value.
        val: Operand,
        /// SSA result name.
        result: String,
    },
    /// `%r = extractvalue <agg_ty> <agg>, <index>`.
    ExtractValue {
        /// Aggregate type (e.g. `{ i32, i1 }`).
        agg_ty: Type,
        /// Aggregate SSA operand.
        agg: Operand,
        /// Zero-based field index.
        index: usize,
        /// SSA result name.
        result: String,
    },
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
            | Inst::MinMax { result, .. }
            | Inst::Trunc { result, .. }
            | Inst::ZExt { result, .. }
            | Inst::SExt { result, .. }
            | Inst::Phi { result, .. }
            | Inst::Alloca { result, .. }
            | Inst::Load { result, .. }
            | Inst::GetElementPtr { result, .. }
            | Inst::AtomicRmw { result, .. }
            | Inst::PtrToInt { result, .. }
            | Inst::IntToPtr { result, .. }
            | Inst::Freeze { result, .. }
            | Inst::ExtractValue { result, .. } => Some(result),
            Inst::Call { result, .. } | Inst::IndirectCall { result, .. } => result.as_deref(),
            Inst::Assume { .. }
            | Inst::Ret { .. }
            | Inst::BrCond { .. }
            | Inst::BrUncond { .. }
            | Inst::Unreachable
            | Inst::Unwind
            | Inst::Store { .. }
            | Inst::Fence { .. }
            | Inst::Unsupported { .. } => None,
        }
    }

    /// The result type of this instruction, if it defines a value.
    pub fn result_ty(&self) -> Option<&Type> {
        match self {
            Inst::BinOp { ty, .. }
            | Inst::Select { ty, .. }
            | Inst::MinMax { ty, .. }
            | Inst::Phi { ty, .. }
            | Inst::Load { ty, .. }
            | Inst::AtomicRmw { ty, .. } => Some(ty),
            Inst::ICmp { .. } => Some(&Type::Int(1)),
            Inst::Trunc { to, .. }
            | Inst::ZExt { to, .. }
            | Inst::SExt { to, .. }
            | Inst::PtrToInt { to, .. } => Some(to),
            Inst::Freeze { ty, .. } => Some(ty),
            Inst::ExtractValue {
                agg_ty: Type::Struct(fields),
                index,
                ..
            } => fields.get(*index),
            Inst::Alloca { .. } | Inst::GetElementPtr { .. } | Inst::IntToPtr { .. } => {
                Some(&Type::Ptr)
            }
            Inst::Call { ret_ty, .. } | Inst::IndirectCall { ret_ty, .. } => Some(ret_ty),
            _ => None,
        }
    }

    /// Canonical key within a basic block used to associate `!dbg` metadata with obligations.
    pub fn dbg_key(&self) -> String {
        if let Some(res) = self.result() {
            return res.to_string();
        }
        match self {
            Inst::Store { .. } => "store".to_string(),
            Inst::Unreachable => "unreachable".to_string(),
            Inst::Unwind => "unwind".to_string(),
            Inst::Assume { .. } => "assume".to_string(),
            Inst::Ret { .. } => "ret".to_string(),
            Inst::BrCond { .. } | Inst::BrUncond { .. } => "br".to_string(),
            Inst::Call { callee, .. } => format!("call:{callee}"),
            Inst::Fence { .. } => "fence".to_string(),
            _ => "inst".to_string(),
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
    /// Optional LLVM pointer address space per parameter (`0` default, `1` = `__user`, `3` = `__iomem`).
    pub param_addrspaces: Vec<u32>,
    /// Basic blocks in source order.
    pub blocks: Vec<Block>,
    /// Preconditions (e.g. from `__probare_requires` contracts or `.pre` files).
    pub preconditions: Vec<String>,
    /// Peer functions declared concurrent with this function (`; __probare_concurrent(...)`).
    pub concurrent_peers: Vec<String>,
    /// Mapping from `(block_name, inst_dbg_key)` to LLVM `!dbg !N` metadata ID.
    pub inst_dbg: std::collections::BTreeMap<(String, String), u64>,
    /// Optional `!range` half-open intervals `(lo, hi)` attached to result-producing instructions.
    pub inst_ranges: std::collections::BTreeMap<(String, String), (i128, i128)>,
    /// Parameter assumptions attached via `!assume` / `!probare.assume` / ABI attrs.
    pub assumptions: crate::assumptions::FunctionAssumptions,
}

/// A parsed LLVM IR module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Functions defined in the file (source order).
    pub functions: Vec<Function>,
    /// Named struct types and their layouts, keyed by name (with the leading
    /// `%`, e.g. `%struct.S`). Populated from `%name = type { ... }` (T8).
    pub structs: Vec<(String, StructLayout)>,
    /// Module-level global variables `(name_without_at, value_type)` for shared-state verification.
    pub globals: Vec<(String, Type)>,
    /// Little-endian constant initializer byte snapshots for `constant` globals (<= 256 bytes).
    pub const_globals: std::collections::BTreeMap<String, Vec<u8>>,
    /// Parsed `!dbg` / `!DILocation` metadata table for source-line reporting.
    pub debug_info: crate::debuginfo::DebugInfoTable,
}

/// Flattened byte layout of a named struct type (T8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructLayout {
    /// Total byte size, rounded up to the struct's alignment.
    pub size: u64,
    /// Fields with their byte offsets (in declaration order).
    pub fields: Vec<(Type, u64)>,
}

/// Natural (ABI) size and alignment of a scalar or array type, in bytes.
/// Returns `None` for types without a statically known layout (ptr, float,
/// vector, opaque structs, etc.).
pub fn size_and_align(ty: &Type) -> Option<(u64, u64)> {
    match ty {
        Type::Int(1) => Some((1, 1)),
        Type::Int(w) => {
            let bytes = w.div_ceil(8);
            Some((bytes as u64, bytes as u64))
        }
        Type::Array(n, elem) => {
            let (esz, ealign) = size_and_align(elem)?;
            Some((n * esz, ealign))
        }
        Type::Ptr => Some((8, 8)),
        Type::Float(w) => {
            let bytes = w.div_ceil(8);
            Some((bytes as u64, bytes as u64))
        }
        Type::Struct(fields) => {
            let mut offset = 0u64;
            let mut align = 1u64;
            for fty in fields {
                let (sz, a) = size_and_align(fty)?;
                align = align.max(a);
                offset = offset.div_ceil(a) * a + sz;
            }
            Some((offset.div_ceil(align) * align, align))
        }
        _ => None,
    }
}
