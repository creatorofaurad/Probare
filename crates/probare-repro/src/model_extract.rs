//! Deterministic SMT `SAT` counterexample extraction into typed concrete models.
//!
//! Parses normalized Z3 and cvc5 models via `probare-driver` into [`ConcreteModel`]
//! preserving C parameter types (`Int`, `UInt`, `Bool`, `Ptr`, `Struct`, `Array`)
//! and symbolic memory objects (`BTreeMap<AllocId, SymbolicObject>`).
//!
//! Malformed or incomplete models are rejected explicitly with [`ReproError`] rather
//! than silently defaulting missing arguments to zero.

use std::collections::BTreeMap;
use std::fmt;

use probare_driver::model::{parse_model, Model, ModelValue};
use probare_ir::{DEFAULT_ARENA_SIZE, DEFAULT_HEAP_BASE};

/// Normalized concrete value extracted from a Z3 or cvc5 SMT-LIB2 counterexample model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NormalizedValue {
    /// Fixed-width unsigned bit-vector value (masked to `width` bits).
    BitVec {
        /// Bit width.
        width: u32,
        /// Unsigned bit pattern masked to `width` bits.
        value: u128,
    },
    /// Boolean value.
    Bool(bool),
    /// Total SMT array represented as a default element plus explicit store points.
    Array {
        /// Default value for indices not explicitly listed in `stores`.
        default: Box<NormalizedValue>,
        /// Explicit index-to-value assignments in deterministic index order.
        stores: BTreeMap<u128, NormalizedValue>,
    },
}

/// Deterministic normalized counterexample model parsed from Z3 or cvc5 stdout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NormalizedModel {
    /// Variable assignments in deterministic lexicographical order.
    pub bindings: BTreeMap<String, NormalizedValue>,
}

/// Converts a [`probare_driver::ModelValue`] into a canonical [`NormalizedValue`].
pub fn from_driver_value(val: &ModelValue) -> NormalizedValue {
    match val {
        ModelValue::BitVec { width, value } => {
            let mask = if *width >= 128 {
                u128::MAX
            } else if *width == 0 {
                0
            } else {
                (1u128 << width) - 1
            };
            NormalizedValue::BitVec {
                width: *width,
                value: (*value as u128) & mask,
            }
        }
        ModelValue::Bool(b) => NormalizedValue::Bool(*b),
        ModelValue::MapArray { default, stores } => {
            let mut norm_stores = BTreeMap::new();
            for (&idx, elem) in stores {
                norm_stores.insert(idx, from_driver_value(elem));
            }
            NormalizedValue::Array {
                default: Box::new(from_driver_value(default)),
                stores: norm_stores,
            }
        }
        ModelValue::Array(elems) => {
            let mut norm_stores = BTreeMap::new();
            for (idx, elem) in elems.iter().enumerate() {
                norm_stores.insert(idx as u128, from_driver_value(elem));
            }
            NormalizedValue::Array {
                default: Box::new(NormalizedValue::BitVec { width: 8, value: 0 }),
                stores: norm_stores,
            }
        }
    }
}

/// Converts a [`probare_driver::Model`] into a deterministic [`NormalizedModel`].
pub fn from_driver_model(model: &Model) -> NormalizedModel {
    let mut out = NormalizedModel::default();
    for (k, v) in &model.bindings {
        out.bindings.insert(k.clone(), from_driver_value(v));
    }
    out
}

/// Parses a Z3 or cvc5 SMT-LIB2 stdout payload (`(get-value ...)` or `(get-model)`,
/// with or without a leading `sat` line) into a deterministic [`NormalizedModel`].
pub fn parse_normalized_model(input: &str) -> Result<NormalizedModel, String> {
    let cleaned_lines: Vec<&str> = input
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(';'))
        .collect();

    if cleaned_lines.is_empty() {
        return Err("empty solver output".to_string());
    }

    if cleaned_lines.iter().any(|l| l.starts_with("(error")) {
        return Err(cleaned_lines.join(" "));
    }

    let first_word = cleaned_lines[0].split_whitespace().next().unwrap_or("");
    let body_text = match first_word {
        "unsat" | "unknown" | "timeout" => {
            return Err(format!("non-SAT solver output: {first_word}"));
        }
        "sat" => {
            let joined = cleaned_lines.join("\n");
            let rest = joined.strip_prefix("sat").unwrap_or(&joined).trim();
            if rest.is_empty() {
                return Ok(NormalizedModel::default());
            }
            rest.to_string()
        }
        _ => cleaned_lines.join("\n"),
    };

    let driver_model = parse_model(&body_text).map_err(|e| e.to_string())?;
    Ok(from_driver_model(&driver_model))
}

/// Unique deterministic identifier for a symbolic memory allocation object.
pub type AllocId = u64;

/// Errors surfaced during model extraction, minimization, synthesis, or validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReproError {
    /// Solver output was empty, non-SAT, or had malformed S-expression syntax.
    MalformedModel(String),
    /// One or more required function parameters were missing from the SAT model.
    IncompleteModel {
        /// Deterministically ordered list of missing parameter names.
        missing: Vec<String>,
    },
    /// A variable binding in the model had an incompatible sort or invalid value.
    InvalidValue {
        /// SMT variable name.
        var: String,
        /// Explanation of the type/value mismatch.
        detail: String,
    },
    /// Target function or source specification was invalid.
    InvalidTarget(String),
    /// Filesystem or subprocess I/O failure.
    Io(String),
    /// Reproducer compilation failed.
    CompileFailed {
        /// Full compiler invocation string.
        command: String,
        /// Captured compiler `stderr`.
        stderr: String,
    },
    /// Live SMT solver invocation failed during minimization.
    SolverFailed(String),
}

impl fmt::Display for ReproError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedModel(msg) => write!(f, "malformed SAT model: {msg}"),
            Self::IncompleteModel { missing } => {
                write!(
                    f,
                    "incomplete SAT model; missing parameters: {}",
                    missing.join(", ")
                )
            }
            Self::InvalidValue { var, detail } => {
                write!(f, "invalid model value for '{var}': {detail}")
            }
            Self::InvalidTarget(msg) => write!(f, "invalid reproducer target: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::CompileFailed { command, stderr } => {
                write!(f, "compilation failed ({command}): {stderr}")
            }
            Self::SolverFailed(msg) => write!(f, "SMT solver failure: {msg}"),
        }
    }
}

impl std::error::Error for ReproError {}

/// Violated safety obligation classification governing heap synthesis and sanitizer flags.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObligationKind {
    /// Out-of-bounds memory load or store.
    Oob,
    /// Out-of-bounds `getelementptr` pointer arithmetic.
    OobGep,
    /// Null or dangling pointer dereference.
    NullDeref,
    /// Signed integer arithmetic overflow (`nsw` / negation).
    SignedOverflow,
    /// Unsigned integer arithmetic wrap (`nuw`).
    UnsignedOverflow,
    /// Signed or unsigned division or remainder by zero.
    DivZero,
    /// Shift amount out of bit-width range.
    ShiftOverflow,
    /// Use of memory after deallocation.
    UseAfterFree,
    /// Second deallocation of an already-freed object.
    DoubleFree,
    /// Heap/slab freelist metadata corruption.
    HeapCorruption,
    /// Read of uninitialized memory.
    Uninit,
    /// Reachable `unreachable` or explicit trap / assertion failure.
    Unreachable,
    /// Any other obligation kind string preserved verbatim.
    Other(String),
}

impl ObligationKind {
    /// Parses an LLVM verification obligation kind and label into a canonical [`ObligationKind`].
    pub fn from_llvm(kind: &str, label: &str) -> Self {
        match kind {
            "Oob" => Self::Oob,
            "OobGep" => Self::OobGep,
            "NullDeref" => Self::NullDeref,
            "AddNsw" | "SubNsw" | "MulNsw" | "ShlNsw" | "NegOverflow" | "SignedOverflow" => {
                Self::SignedOverflow
            }
            "AddNuw" | "SubNuw" | "MulNuw" | "ShlNuw" | "UnsignedOverflow" => {
                Self::UnsignedOverflow
            }
            "SDivZero" | "UDivZero" | "SRemZero" | "URemZero" | "DivZero" => Self::DivZero,
            "ShiftRange" | "ShiftOverflow" => Self::ShiftOverflow,
            "DoubleFree" => Self::DoubleFree,
            "UseAfterFree" => {
                if label.contains("call:free")
                    || label.contains(":free:")
                    || label.contains("kfree")
                {
                    Self::DoubleFree
                } else {
                    Self::UseAfterFree
                }
            }
            "HeapCorruption" => Self::HeapCorruption,
            "Uninit" => Self::Uninit,
            "Unreachable" | "Trap" => Self::Unreachable,
            other => Self::Other(other.to_string()),
        }
    }

    /// Returns `true` when this obligation represents unsigned integer arithmetic wrap.
    pub const fn is_unsigned_overflow(&self) -> bool {
        matches!(self, Self::UnsignedOverflow)
    }

    /// Returns `true` when this obligation is a temporal deallocation bug (`UseAfterFree` / `DoubleFree`).
    pub const fn is_temporal_memory(&self) -> bool {
        matches!(self, Self::UseAfterFree | Self::DoubleFree)
    }

    /// Canonical short label for comments and reports.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Oob => "Oob",
            Self::OobGep => "OobGep",
            Self::NullDeref => "NullDeref",
            Self::SignedOverflow => "SignedOverflow",
            Self::UnsignedOverflow => "UnsignedOverflow",
            Self::DivZero => "DivZero",
            Self::ShiftOverflow => "ShiftOverflow",
            Self::UseAfterFree => "UseAfterFree",
            Self::DoubleFree => "DoubleFree",
            Self::HeapCorruption => "HeapCorruption",
            Self::Uninit => "Uninit",
            Self::Unreachable => "Unreachable",
            Self::Other(s) => s.as_str(),
        }
    }
}

impl From<probare_ir::ObligationKind> for ObligationKind {
    fn from(k: probare_ir::ObligationKind) -> Self {
        match k {
            probare_ir::ObligationKind::BoundsCheck => Self::Oob,
            probare_ir::ObligationKind::NullDeref | probare_ir::ObligationKind::RawPointerDeref => {
                Self::NullDeref
            }
            probare_ir::ObligationKind::IntegerOverflow => Self::SignedOverflow,
            probare_ir::ObligationKind::UseAfterMove => Self::UseAfterFree,
            other => Self::Other(format!("{other:?}")),
        }
    }
}

/// C/Rust parameter type preserved through model extraction and reproducer emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamType {
    /// Signed integer of `bits` width (`8`, `16`, `32`, `64`, `128`).
    Int {
        /// Bit width.
        bits: u32,
    },
    /// Unsigned integer of `bits` width (`8`, `16`, `32`, `64`, `128`).
    UInt {
        /// Bit width.
        bits: u32,
    },
    /// Boolean parameter (`bool` / `_Bool`).
    Bool,
    /// Pointer parameter with pointee type and explicit C type spelling (e.g. `"int *"`).
    Ptr {
        /// Pointee element type.
        pointee: Box<ParamType>,
        /// C pointer type spelling (e.g. `"uint8_t *"`, `"struct foo *"`).
        c_type: String,
    },
    /// Aggregate C/Rust struct passed by value.
    Struct {
        /// Struct type name.
        name: String,
        /// Total byte size of the struct.
        size_bytes: u64,
        /// Ordered `(field_name, byte_offset, field_type)` descriptors.
        fields: Vec<(String, u64, ParamType)>,
    },
    /// Fixed-length array parameter.
    Array {
        /// Element type.
        elem: Box<ParamType>,
        /// Element count.
        len: u64,
    },
}

impl ParamType {
    /// Minimum byte size of this type for allocation sizing.
    pub fn byte_size(&self) -> u64 {
        match self {
            Self::Int { bits } | Self::UInt { bits } => u64::from((*bits).div_ceil(8)).max(1),
            Self::Bool => 1,
            Self::Ptr { .. } => 8,
            Self::Struct { size_bytes, .. } => (*size_bytes).max(1),
            Self::Array { elem, len } => elem.byte_size().saturating_mul((*len).max(1)),
        }
    }

    /// Canonical C type spelling for declarations and casts.
    pub fn default_c_type(&self) -> String {
        match self {
            Self::Int { bits } => match bits {
                1..=8 => "int8_t".to_string(),
                9..=16 => "int16_t".to_string(),
                17..=32 => "int32_t".to_string(),
                _ => "int64_t".to_string(),
            },
            Self::UInt { bits } => match bits {
                1..=8 => "uint8_t".to_string(),
                9..=16 => "uint16_t".to_string(),
                17..=32 => "uint32_t".to_string(),
                _ => "uint64_t".to_string(),
            },
            Self::Bool => "bool".to_string(),
            Self::Ptr { c_type, .. } => c_type.clone(),
            Self::Struct { name, .. } => name.clone(),
            Self::Array { elem, .. } => format!("{} *", elem.default_c_type()),
        }
    }

    /// Canonical Rust-equivalent scalar/pointer type spelling.
    pub fn default_rust_type(&self) -> String {
        match self {
            Self::Int { bits } => match bits {
                1..=8 => "i8".to_string(),
                9..=16 => "i16".to_string(),
                17..=32 => "i32".to_string(),
                64 => "i64".to_string(),
                _ => "i128".to_string(),
            },
            Self::UInt { bits } => match bits {
                1..=8 => "u8".to_string(),
                9..=16 => "u16".to_string(),
                17..=32 => "u32".to_string(),
                64 => "u64".to_string(),
                _ => "u128".to_string(),
            },
            Self::Bool => "bool".to_string(),
            Self::Ptr { pointee, .. } => format!("*mut {}", pointee.default_rust_type()),
            Self::Struct { name, .. } => name.clone(),
            Self::Array { elem, len } => format!("[{}; {}]", elem.default_rust_type(), len),
        }
    }
}

/// Formal parameter descriptor linking a target function parameter to its SMT symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSpec {
    /// Zero-based positional parameter index.
    pub index: usize,
    /// Human-readable parameter name (e.g. `"buf"`, `"len"`, `"arg0"`).
    pub name: String,
    /// Exact SMT variable name in the solver model (e.g. `"my_fn.0"` or `"my_fn.buf"`).
    pub smt_var: String,
    /// Semantic type of the parameter.
    pub ty: ParamType,
    /// Explicit C type spelling (e.g. `"int"`, `"uint64_t"`, `"char *"`).
    pub c_type: String,
    /// Explicit Rust type spelling (e.g. `"i32"`, `"u64"`, `"*mut u8"`).
    pub rust_type: String,
}

impl ParamSpec {
    /// Convenience constructor deriving default C and Rust type spellings from `ty`.
    pub fn new(
        index: usize,
        name: impl Into<String>,
        smt_var: impl Into<String>,
        ty: ParamType,
    ) -> Self {
        let c_type = ty.default_c_type();
        let rust_type = ty.default_rust_type();
        Self {
            index,
            name: name.into(),
            smt_var: smt_var.into(),
            ty,
            c_type,
            rust_type,
        }
    }
}

/// Concrete typed value extracted from an SMT counterexample model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConcreteVal {
    /// Signed integer value.
    Int {
        /// Bit width.
        bits: u32,
        /// Two's-complement signed value.
        value: i128,
    },
    /// Unsigned integer value.
    UInt {
        /// Bit width.
        bits: u32,
        /// Unsigned value.
        value: u128,
    },
    /// Boolean value.
    Bool(bool),
    /// Pointer value with raw symbolic address and optional resolved `(AllocId, offset)`.
    Ptr {
        /// Raw 64-bit symbolic address (`0` strictly denotes `NULL`).
        raw_addr: u64,
        /// Resolved symbolic object and byte offset, or `None` for `NULL` / raw addresses.
        target: Option<(AllocId, u64)>,
    },
    /// Concrete struct value with deterministic field and byte maps.
    Struct {
        /// Struct type name.
        name: String,
        /// Field values keyed by field name.
        fields: BTreeMap<String, ConcreteVal>,
        /// Byte-level initialization image.
        bytes: BTreeMap<u64, u8>,
    },
    /// Concrete fixed-size array value.
    Array {
        /// Ordered concrete element values.
        elems: Vec<ConcreteVal>,
    },
}

/// Materialized symbolic memory allocation extracted from SMT memory/allocator state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolicObject {
    /// Deterministic allocation ID.
    pub id: AllocId,
    /// Symbolic base address (`0` is reserved for `NULL`, never a valid base).
    pub base_addr: u64,
    /// Allocation byte size (`>= 1`).
    pub size: u64,
    /// Explicitly constrained non-default byte offsets (`offset -> byte`).
    pub bytes: BTreeMap<u64, u8>,
    /// Whether this object is freed prior to the target call / violated site.
    pub is_freed: bool,
    /// Temporal deallocation sequence index if freed (lower frees first).
    pub free_order: Option<usize>,
}

/// Complete deterministic concrete counterexample ready for minimization and code emission.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConcreteModel {
    /// Typed positional function arguments (`param_index -> ConcreteVal`).
    pub args: BTreeMap<usize, ConcreteVal>,
    /// Symbolic memory objects (`AllocId -> SymbolicObject`).
    pub objects: BTreeMap<AllocId, SymbolicObject>,
    /// All scalar bit-vector bindings preserved for term evaluation (`var -> (width, value)`).
    pub raw_scalars: BTreeMap<String, (u32, u128)>,
    /// All boolean bindings preserved for formula evaluation (`var -> value`).
    pub raw_bools: BTreeMap<String, bool>,
}

/// Converts an unsigned `width`-bit pattern to its signed two's-complement `i128` value.
pub fn bv_to_signed(raw: u128, width: u32) -> i128 {
    if width == 0 {
        return 0;
    }
    if width >= 128 {
        return raw as i128;
    }
    let mask = (1u128 << width) - 1;
    let masked = raw & mask;
    let sign_bit = 1u128 << (width - 1);
    if masked & sign_bit != 0 {
        let extended = masked | (!mask);
        extended as i128
    } else {
        masked as i128
    }
}

/// Masks `raw` to an unsigned `width`-bit value.
pub fn bv_to_unsigned(raw: u128, width: u32) -> u128 {
    if width == 0 {
        0
    } else if width >= 128 {
        raw
    } else {
        raw & ((1u128 << width) - 1)
    }
}

/// Parses raw Z3 or cvc5 stdout into a [`NormalizedModel`], explicitly rejecting
/// empty, non-SAT, error, or malformed S-expression outputs.
pub fn parse_raw_solver_model(raw_stdout: &str) -> Result<NormalizedModel, ReproError> {
    if raw_stdout.trim().is_empty() {
        return Err(ReproError::MalformedModel(
            "empty solver output".to_string(),
        ));
    }
    parse_normalized_model(raw_stdout).map_err(ReproError::MalformedModel)
}

/// Parses raw Z3/cvc5 stdout and extracts a typed [`ConcreteModel`] for `func_name`.
pub fn extract_from_raw_solver_output(
    raw_stdout: &str,
    func_name: &str,
    params: &[ParamSpec],
) -> Result<ConcreteModel, ReproError> {
    let norm = parse_raw_solver_model(raw_stdout)?;
    extract_concrete_model(&norm, func_name, params)
}

/// Looks up a parameter binding in `model` using canonical candidate variable names.
fn lookup_param_binding<'a>(
    model: &'a NormalizedModel,
    func_name: &str,
    param: &ParamSpec,
) -> Option<(&'a str, &'a NormalizedValue)> {
    let candidates = [
        param.smt_var.clone(),
        format!("{func_name}.{}", param.name),
        format!("{func_name}.{}", param.index),
        param.name.clone(),
    ];
    for cand in candidates {
        if let Some((k, v)) = model.bindings.get_key_value(&cand) {
            return Some((k.as_str(), v));
        }
    }
    None
}

/// Looks up an optional symbolic size binding associated with a pointer parameter.
fn lookup_param_size(model: &NormalizedModel, func_name: &str, param: &ParamSpec) -> Option<u64> {
    let candidates = [
        format!("{}.size", param.smt_var),
        format!("{func_name}.{}.size", param.name),
        format!("{func_name}.{}.size", param.index),
        format!("{}.size", param.name),
    ];
    for cand in candidates {
        if let Some(NormalizedValue::BitVec { value, .. }) = model.bindings.get(&cand) {
            return Some((*value).min(u128::from(u64::MAX)) as u64);
        }
    }
    None
}

/// Extracts symbolic memory objects from array bindings (`global.mem.*`, `__tterm.mem_*`, `mem_*`)
/// and temporal free flags (`*.freed.*`, `is_free.*`).
fn extract_symbolic_objects(
    model: &NormalizedModel,
) -> Result<BTreeMap<AllocId, SymbolicObject>, ReproError> {
    let mut objects: BTreeMap<AllocId, SymbolicObject> = BTreeMap::new();
    let arena_start = u128::from(DEFAULT_HEAP_BASE);
    let arena_end = arena_start.saturating_add(u128::from(DEFAULT_ARENA_SIZE));

    // Process memory arrays in deterministic BTreeMap key order.
    // Prefer entry/initial memory (`global.mem.0` / `mem_0`) first, then later versions
    // only for addresses not yet recorded so entry-state input bytes are preserved.
    let mut mem_arrays: Vec<(&String, &NormalizedValue, &BTreeMap<u128, NormalizedValue>)> =
        Vec::new();
    for (name, val) in &model.bindings {
        if let NormalizedValue::Array { default, stores } = val {
            let lower = name.to_ascii_lowercase();
            let is_mem = (lower.contains("mem") && !lower.contains("written"))
                || lower == "memory"
                || lower.starts_with("heap");
            if is_mem {
                mem_arrays.push((name, default.as_ref(), stores));
            }
        }
    }
    // Sort so `global.mem.0` / `mem_0` come first, then lexicographically.
    mem_arrays.sort_by(|(a, _, _), (b, _, _)| {
        let rank = |s: &str| -> u8 {
            if s == "global.mem.0" || s == "mem_0" || s == "memory" {
                0
            } else {
                1
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.cmp(b))
    });

    for (arr_name, default_val, stores) in mem_arrays {
        let default_byte: u8 = match default_val {
            NormalizedValue::BitVec { width: 8, value } => (*value & 0xff) as u8,
            NormalizedValue::BitVec { value, .. } => (*value & 0xff) as u8,
            _ => continue,
        };

        for (&addr, elem) in stores {
            let byte_val: u8 = match elem {
                NormalizedValue::BitVec { width, value } if *width <= 8 => (*value & 0xff) as u8,
                NormalizedValue::BitVec { value, .. } => (*value & 0xff) as u8,
                other => {
                    return Err(ReproError::InvalidValue {
                        var: arr_name.clone(),
                        detail: format!("non-byte element {other:?} in memory array"),
                    });
                }
            };

            let (obj_id, base_addr, off) = if addr >= arena_start && addr < arena_end {
                let rel = (addr - arena_start) as u64;
                (0u64, DEFAULT_HEAP_BASE, rel)
            } else {
                let hi = ((addr >> 32) & 0xffff_ffff) as u64;
                let lo = (addr & 0xffff_ffff) as u64;
                let base = hi << 32;
                (hi, base, lo)
            };

            let entry = objects.entry(obj_id).or_insert_with(|| SymbolicObject {
                id: obj_id,
                base_addr,
                size: off.saturating_add(1).max(1),
                bytes: BTreeMap::new(),
                is_freed: false,
                free_order: None,
            });
            if off.saturating_add(1) > entry.size {
                entry.size = off.saturating_add(1);
            }
            if byte_val != default_byte || byte_val != 0 {
                entry.bytes.entry(off).or_insert(byte_val);
            }
        }
    }

    // Check explicit object size and freed-flag bindings (`obj_<id>.size`, `freed.<id>`, `is_free.<id>`).
    let mut free_seq = 0usize;
    for (name, val) in &model.bindings {
        if let Some(id) = parse_trailing_obj_id(name, "size") {
            if let NormalizedValue::BitVec { value, .. } = val {
                let sz = (*value).min(u128::from(u64::MAX)) as u64;
                let entry = objects.entry(id).or_insert_with(|| SymbolicObject {
                    id,
                    base_addr: if id == 0 { DEFAULT_HEAP_BASE } else { id << 32 },
                    size: sz.max(1),
                    bytes: BTreeMap::new(),
                    is_freed: false,
                    free_order: None,
                });
                entry.size = entry.size.max(sz.max(1));
            }
        }
        if let Some(id) = parse_freed_obj_id(name) {
            let is_freed = match val {
                NormalizedValue::Bool(b) => *b,
                NormalizedValue::BitVec { value, .. } => *value != 0,
                _ => false,
            };
            if is_freed {
                let entry = objects.entry(id).or_insert_with(|| SymbolicObject {
                    id,
                    base_addr: if id == 0 { DEFAULT_HEAP_BASE } else { id << 32 },
                    size: 16,
                    bytes: BTreeMap::new(),
                    is_freed: true,
                    free_order: Some(free_seq),
                });
                entry.is_freed = true;
                if entry.free_order.is_none() {
                    entry.free_order = Some(free_seq);
                }
                free_seq += 1;
            }
        }
    }

    Ok(objects)
}

fn parse_trailing_obj_id(name: &str, suffix: &str) -> Option<AllocId> {
    let trimmed = name.strip_suffix(&format!(".{suffix}"))?;
    let last_seg = trimmed.rsplit(['.', '_']).next()?;
    if trimmed.contains("obj") || trimmed.contains("alloc") || trimmed.contains("chunk") {
        last_seg.parse::<u64>().ok()
    } else {
        None
    }
}

fn parse_freed_obj_id(name: &str) -> Option<AllocId> {
    let lower = name.to_ascii_lowercase();
    if !(lower.contains("freed") || lower.contains("is_free")) {
        return None;
    }
    let last_seg = lower.rsplit(['.', '_']).next()?;
    last_seg.parse::<u64>().ok()
}

/// Converts a single [`NormalizedValue`] into a typed [`ConcreteVal`].
fn convert_param_value(
    var_name: &str,
    val: &NormalizedValue,
    ty: &ParamType,
    model: &NormalizedModel,
    func_name: &str,
    param: &ParamSpec,
    objects: &mut BTreeMap<AllocId, SymbolicObject>,
) -> Result<ConcreteVal, ReproError> {
    match ty {
        ParamType::Int { bits } => match val {
            NormalizedValue::BitVec { width, value } => {
                if *width == 0 || *width > 128 {
                    return Err(ReproError::InvalidValue {
                        var: var_name.to_string(),
                        detail: format!("unsupported bit-vector width {width}"),
                    });
                }
                let eff_bits = (*bits).clamp(1, 128);
                Ok(ConcreteVal::Int {
                    bits: eff_bits,
                    value: bv_to_signed(*value, eff_bits),
                })
            }
            other => Err(ReproError::InvalidValue {
                var: var_name.to_string(),
                detail: format!("expected BitVec for signed Int({bits}), got {other:?}"),
            }),
        },
        ParamType::UInt { bits } => match val {
            NormalizedValue::BitVec { width, value } => {
                if *width == 0 || *width > 128 {
                    return Err(ReproError::InvalidValue {
                        var: var_name.to_string(),
                        detail: format!("unsupported bit-vector width {width}"),
                    });
                }
                let eff_bits = (*bits).clamp(1, 128);
                Ok(ConcreteVal::UInt {
                    bits: eff_bits,
                    value: bv_to_unsigned(*value, eff_bits),
                })
            }
            other => Err(ReproError::InvalidValue {
                var: var_name.to_string(),
                detail: format!("expected BitVec for unsigned UInt({bits}), got {other:?}"),
            }),
        },
        ParamType::Bool => match val {
            NormalizedValue::Bool(b) => Ok(ConcreteVal::Bool(*b)),
            NormalizedValue::BitVec { width: 1, value } => Ok(ConcreteVal::Bool(*value != 0)),
            other => Err(ReproError::InvalidValue {
                var: var_name.to_string(),
                detail: format!("expected Bool or 1-bit BitVec, got {other:?}"),
            }),
        },
        ParamType::Ptr { pointee, .. } => match val {
            NormalizedValue::BitVec { value, .. } => {
                let raw_addr = (*value & u128::from(u64::MAX)) as u64;
                if raw_addr == 0 {
                    // Symbolic address 0 maps strictly to NULL.
                    return Ok(ConcreteVal::Ptr {
                        raw_addr: 0,
                        target: None,
                    });
                }

                // 1. Check if raw_addr falls within an existing object's [base, base + size).
                for (&id, obj) in objects.iter() {
                    let end = obj.base_addr.saturating_add(obj.size);
                    if obj.base_addr != 0 && raw_addr >= obj.base_addr && raw_addr < end {
                        return Ok(ConcreteVal::Ptr {
                            raw_addr,
                            target: Some((id, raw_addr - obj.base_addr)),
                        });
                    }
                }

                // 2. Check Probare segmented pointer layout `Concat(obj_id[32], offset[32])`.
                let seg_id = raw_addr >> 32;
                let seg_off = raw_addr & 0xffff_ffff;
                if seg_id != 0 {
                    if let Some(obj) = objects.get_mut(&seg_id) {
                        if obj.base_addr == 0 {
                            obj.base_addr = seg_id << 32;
                        }
                        return Ok(ConcreteVal::Ptr {
                            raw_addr,
                            target: Some((seg_id, seg_off)),
                        });
                    }
                }

                // 3. Materialize a dedicated symbolic object for this non-NULL pointer parameter.
                let new_id = if seg_id != 0 && !objects.contains_key(&seg_id) {
                    seg_id
                } else {
                    objects
                        .keys()
                        .next_back()
                        .copied()
                        .map_or(1, |k| k.saturating_add(1))
                };
                let declared_sz = lookup_param_size(model, func_name, param)
                    .unwrap_or_else(|| pointee.byte_size().max(16));
                let base_addr = if seg_id != 0 && seg_id == new_id {
                    seg_id << 32
                } else {
                    raw_addr
                };
                let offset = raw_addr.saturating_sub(base_addr);
                let size = declared_sz.max(offset.saturating_add(pointee.byte_size()));
                objects.insert(
                    new_id,
                    SymbolicObject {
                        id: new_id,
                        base_addr,
                        size: size.max(1),
                        bytes: BTreeMap::new(),
                        is_freed: false,
                        free_order: None,
                    },
                );
                Ok(ConcreteVal::Ptr {
                    raw_addr,
                    target: Some((new_id, offset)),
                })
            }
            other => Err(ReproError::InvalidValue {
                var: var_name.to_string(),
                detail: format!("expected BitVec address for Ptr, got {other:?}"),
            }),
        },
        ParamType::Struct {
            name,
            size_bytes,
            fields,
        } => {
            let mut byte_map = BTreeMap::new();
            match val {
                NormalizedValue::BitVec { width, value } => {
                    let nbytes = u64::from((*width).div_ceil(8)).min(*size_bytes);
                    for i in 0..nbytes {
                        let b = ((*value >> (i * 8)) & 0xff) as u8;
                        if b != 0 {
                            byte_map.insert(i, b);
                        }
                    }
                }
                NormalizedValue::Array { default, stores } => {
                    let def_b = match default.as_ref() {
                        NormalizedValue::BitVec { value, .. } => (*value & 0xff) as u8,
                        _ => 0,
                    };
                    for i in 0..*size_bytes {
                        let b = match stores.get(&u128::from(i)) {
                            Some(NormalizedValue::BitVec { value, .. }) => (*value & 0xff) as u8,
                            _ => def_b,
                        };
                        if b != 0 {
                            byte_map.insert(i, b);
                        }
                    }
                }
                other => {
                    return Err(ReproError::InvalidValue {
                        var: var_name.to_string(),
                        detail: format!(
                            "expected BitVec or Array for Struct {name}, got {other:?}"
                        ),
                    });
                }
            }

            let mut field_vals = BTreeMap::new();
            for (fname, foff, fty) in fields {
                let fbytes = fty.byte_size().min(16);
                let mut raw = 0u128;
                for i in 0..fbytes {
                    let b = u128::from(byte_map.get(&(foff + i)).copied().unwrap_or(0));
                    raw |= b << (i * 8);
                }
                let fval = match fty {
                    ParamType::Int { bits } => ConcreteVal::Int {
                        bits: *bits,
                        value: bv_to_signed(raw, *bits),
                    },
                    ParamType::UInt { bits } => ConcreteVal::UInt {
                        bits: *bits,
                        value: bv_to_unsigned(raw, *bits),
                    },
                    ParamType::Bool => ConcreteVal::Bool(raw != 0),
                    ParamType::Ptr { .. } => ConcreteVal::Ptr {
                        raw_addr: (raw & u128::from(u64::MAX)) as u64,
                        target: None,
                    },
                    _ => ConcreteVal::UInt {
                        bits: (fbytes as u32) * 8,
                        value: raw,
                    },
                };
                field_vals.insert(fname.clone(), fval);
            }

            Ok(ConcreteVal::Struct {
                name: name.clone(),
                fields: field_vals,
                bytes: byte_map,
            })
        }
        ParamType::Array { elem, len } => match val {
            NormalizedValue::Array { default, stores } => {
                let mut elems = Vec::with_capacity((*len).min(4096) as usize);
                for idx in 0..*len {
                    let ev = stores.get(&u128::from(idx)).unwrap_or(default.as_ref());
                    let cv =
                        convert_param_value(var_name, ev, elem, model, func_name, param, objects)?;
                    elems.push(cv);
                }
                Ok(ConcreteVal::Array { elems })
            }
            NormalizedValue::BitVec { value, .. } => {
                let elem_bytes = elem.byte_size().max(1);
                let mut elems = Vec::with_capacity((*len).min(4096) as usize);
                for idx in 0..*len {
                    let shift = (idx * elem_bytes * 8).min(120);
                    let chunk = if idx * elem_bytes * 8 < 128 {
                        *value >> shift
                    } else {
                        0
                    };
                    let synth = NormalizedValue::BitVec {
                        width: (elem_bytes as u32) * 8,
                        value: chunk,
                    };
                    let cv = convert_param_value(
                        var_name, &synth, elem, model, func_name, param, objects,
                    )?;
                    elems.push(cv);
                }
                Ok(ConcreteVal::Array { elems })
            }
            other => Err(ReproError::InvalidValue {
                var: var_name.to_string(),
                detail: format!("expected Array or BitVec for Array param, got {other:?}"),
            }),
        },
    }
}

/// Extracts a deterministic, typed [`ConcreteModel`] from a normalized solver model.
///
/// Rejects incomplete models where any declared parameter in `params` has no binding in
/// `model` rather than silently defaulting missing arguments to zero.
pub fn extract_concrete_model(
    model: &NormalizedModel,
    func_name: &str,
    params: &[ParamSpec],
) -> Result<ConcreteModel, ReproError> {
    if func_name.trim().is_empty() {
        return Err(ReproError::InvalidTarget(
            "target function name must not be empty".to_string(),
        ));
    }

    let mut objects = extract_symbolic_objects(model)?;
    let mut raw_scalars = BTreeMap::new();
    let mut raw_bools = BTreeMap::new();

    for (name, val) in &model.bindings {
        match val {
            NormalizedValue::BitVec { width, value } => {
                raw_scalars.insert(name.clone(), (*width, *value));
            }
            NormalizedValue::Bool(b) => {
                raw_bools.insert(name.clone(), *b);
            }
            NormalizedValue::Array { .. } => {}
        }
    }

    let mut args = BTreeMap::new();
    let mut missing = Vec::new();

    // Sort parameters deterministically: materialize pointer parameters in ascending
    // symbolic address order (with explicitly-sized pointers first at equal bases)
    // so interior pointers like `p = base + 4` automatically bind into `q = base`
    // without inflating explicitly-sized objects, then coalesce any remaining overlapping
    // allocations into a single unified heap object.
    let mut ordered_params: Vec<&ParamSpec> = params.iter().collect();
    ordered_params.sort_by(|a, b| {
        let ptr_key = |p: &ParamSpec| -> (u8, u64, u8, usize) {
            if matches!(p.ty, ParamType::Ptr { .. }) {
                let addr = lookup_param_binding(model, func_name, p)
                    .and_then(|(_, v)| match v {
                        NormalizedValue::BitVec { value, .. } => {
                            Some((*value & u128::from(u64::MAX)) as u64)
                        }
                        _ => None,
                    })
                    .unwrap_or(u64::MAX);
                let has_sz = u8::from(lookup_param_size(model, func_name, p).is_none());
                (0, addr, has_sz, p.index)
            } else {
                (1, 0, 0, p.index)
            }
        };
        ptr_key(a).cmp(&ptr_key(b))
    });

    for param in &ordered_params {
        let Some((matched_var, norm_val)) = lookup_param_binding(model, func_name, param) else {
            missing.push(param.smt_var.clone());
            continue;
        };
        let cv = convert_param_value(
            matched_var,
            norm_val,
            &param.ty,
            model,
            func_name,
            param,
            &mut objects,
        )?;
        args.insert(param.index, cv);
    }

    coalesce_overlapping_objects(&mut objects, &mut args);

    if !missing.is_empty() {
        return Err(ReproError::IncompleteModel { missing });
    }

    Ok(ConcreteModel {
        args,
        objects,
        raw_scalars,
        raw_bools,
    })
}

/// Coalesces strictly overlapping symbolic heap objects (`base_b < base_a + size_a`) into a
/// single deterministic allocation and retargets every `ConcreteVal::Ptr` into the merged block.
fn coalesce_overlapping_objects(
    objects: &mut BTreeMap<AllocId, SymbolicObject>,
    args: &mut BTreeMap<usize, ConcreteVal>,
) {
    if objects.len() <= 1 {
        return;
    }

    let mut sorted: Vec<SymbolicObject> = objects.values().cloned().collect();
    sorted.sort_by_key(|o| (o.base_addr, o.id));

    let mut merged: Vec<SymbolicObject> = Vec::with_capacity(sorted.len());
    let mut did_merge = false;

    for obj in sorted {
        if obj.base_addr == 0 {
            merged.push(obj);
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            let prev_end = prev.base_addr.saturating_add(prev.size);
            if prev.base_addr != 0 && obj.base_addr < prev_end {
                did_merge = true;
                let rel_shift = obj.base_addr - prev.base_addr;
                let obj_end = obj.base_addr.saturating_add(obj.size);
                if obj_end > prev_end {
                    prev.size = obj_end - prev.base_addr;
                }
                for (off, byte) in obj.bytes {
                    prev.bytes
                        .entry(rel_shift.saturating_add(off))
                        .or_insert(byte);
                }
                if obj.is_freed {
                    prev.is_freed = true;
                    prev.free_order = match (prev.free_order, obj.free_order) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                }
                continue;
            }
        }
        merged.push(obj);
    }

    if !did_merge {
        return;
    }

    objects.clear();
    for obj in merged {
        objects.insert(obj.id, obj);
    }

    for val in args.values_mut() {
        retarget_ptr_val(val, objects);
    }
}

fn retarget_ptr_val(val: &mut ConcreteVal, objects: &BTreeMap<AllocId, SymbolicObject>) {
    match val {
        ConcreteVal::Ptr { raw_addr, target } if *raw_addr != 0 => {
            for (&id, obj) in objects {
                let end = obj.base_addr.saturating_add(obj.size);
                if obj.base_addr != 0 && *raw_addr >= obj.base_addr && *raw_addr < end {
                    *target = Some((id, *raw_addr - obj.base_addr));
                    return;
                }
            }
        }
        ConcreteVal::Struct { fields, .. } => {
            for fv in fields.values_mut() {
                retarget_ptr_val(fv, objects);
            }
        }
        ConcreteVal::Array { elems } => {
            for ev in elems {
                retarget_ptr_val(ev, objects);
            }
        }
        _ => {}
    }
}
