//! Lowering: CFG -> path conditions -> obligations in the logic IR (playbook T5).
//!
//! Each instruction with a definedness condition `Def(I)` in block `B` yields
//! the obligation `PC(B) => Def(I)` with label `<fn>:<block>:<instr>:<kind>`.
//! `unreachable` yields `PC(B) => false`. `llvm.assume(c)` conjoins `c` into
//! the path condition for everything after it. Calls to same-file non-recursive
//! functions are inlined by substitution.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use probare_core::mutant;
use probare_ir::predicates::{safe_index, to_twos_complement};
use probare_ir::{AllocatorState, Formula, Sort, Term};

use crate::assumptions::{
    cap_symbolic_size_formula, int_assumption_formulas, is_size_like_name,
    ptr_size_assumption_formulas, FunctionAssumptions,
};
use crate::error::{LlvmError, LlvmResult};
use crate::heap_model::{
    new_function_allocator, push_heap_write_obligations, record_heap_alloc, record_heap_free,
    HeapEmitCtx,
};
use crate::ir::{
    size_and_align, AtomicRmwOp, BinOp, Block, Function, ICmpPred, Inst, Module, Operand,
    StructLayout, Type,
};
use crate::labels::obligation_label;
use crate::refcount::{
    classify_alloc_call, classify_free_call, classify_refcount_call, infer_slab_object_size,
    is_refcount_field_name, is_root_ptr_lifecycle_tracked, push_free_liveness_obligation,
    push_refcount_underflow_obligation, push_uaf_obligation, AllocSpec, RefcountCallKind,
    RefcountEmitCtx,
};
use crate::shared_region::{
    classify_function_regions, copy_from_user_src_arg, is_shared_read_helper_call,
    is_shared_write_helper_call, SharedRegionMap,
};
use crate::size_overflow::{analyze_size_flow, size_overflow_formula, SizeSinkKind};

/// A single verification obligation (path condition => goal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obligation {
    /// Canonical `<fn>:<block>:<instr>:<kind>` label.
    pub label: String,
    /// Obligation kind (e.g. `AddNsw`, `DivZero`, `ShiftRange`, `Unreachable`).
    pub kind: String,
    /// Path-condition hypotheses (the antecedent `PC`).
    pub hypotheses: Vec<Formula>,
    /// The definedness goal (the consequent `Def`), or `False` for unreachable.
    pub goal: Formula,
    /// Optional LLVM `!dbg !N` metadata node ID attached to the originating instruction.
    pub dbg_id: Option<u64>,
    /// Optional source line number resolved from `Module::debug_info`.
    pub source_line: Option<u32>,
}

/// A function parameter, with its (qualified) SMT variable name and sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamInfo {
    /// Qualified SMT variable name (e.g. `f1.0`).
    pub name: String,
    /// Sort (bit width).
    pub sort: Sort,
}

/// A lowered function: its obligations, parameter metadata, and unmodeled constructs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredFunction {
    /// Function name (no `@`).
    pub name: String,
    /// Parameters (for replay).
    pub params: Vec<ParamInfo>,
    /// Obligations (in source order).
    pub obligations: Vec<Obligation>,
    /// Unmodeled constructs encountered during lowering (non-empty forbids `Proved`).
    pub unmodeled_reasons: Vec<String>,
}

/// A pointer representation supporting single concrete objects, conditional unions (PtrUnion),
/// and pointers whose aliasing/target is unknown (e.g. returned or corrupted by an indirect call).
#[derive(Clone, Debug, PartialEq, Eq)]
enum PtrVal {
    Base {
        obj: u64,
        off: Term,
    },
    Union {
        cond: Box<Formula>,
        true_ptr: Box<PtrVal>,
        false_ptr: Box<PtrVal>,
    },
    /// Pointer possibly aliased with anything (e.g. returned/loaded after an indirect call).
    AliasedUnknown {
        tag: String,
    },
}

impl PtrVal {
    /// Distributes a byte offset delta across the pointer tree.
    fn add_offset(&self, delta: &Term) -> PtrVal {
        match self {
            PtrVal::Base { obj, off } => PtrVal::Base {
                obj: *obj,
                off: bv_add64(off, delta),
            },
            PtrVal::Union {
                cond,
                true_ptr,
                false_ptr,
            } => PtrVal::Union {
                cond: cond.clone(),
                true_ptr: Box::new(true_ptr.add_offset(delta)),
                false_ptr: Box::new(false_ptr.add_offset(delta)),
            },
            PtrVal::AliasedUnknown { tag } => PtrVal::AliasedUnknown { tag: tag.clone() },
        }
    }
    /// Distributes a byte offset subtraction (`off - delta`) across the pointer tree (`container_of`).
    fn sub_offset(&self, delta: &Term) -> PtrVal {
        match self {
            PtrVal::Base { obj, off } => {
                let next_off =
                    if let (Term::BitVecLit(va, 64), Term::BitVecLit(vb, 64)) = (off, delta) {
                        Term::bv_lit(va.wrapping_sub(*vb) & 0xffff_ffff_ffff_ffff, 64)
                    } else {
                        Term::BVSub(Box::new(off.clone()), Box::new(delta.clone()))
                    };
                PtrVal::Base {
                    obj: *obj,
                    off: next_off,
                }
            }
            PtrVal::Union {
                cond,
                true_ptr,
                false_ptr,
            } => PtrVal::Union {
                cond: cond.clone(),
                true_ptr: Box::new(true_ptr.sub_offset(delta)),
                false_ptr: Box::new(false_ptr.sub_offset(delta)),
            },
            PtrVal::AliasedUnknown { tag } => PtrVal::AliasedUnknown { tag: tag.clone() },
        }
    }
    /// Collects all concrete object IDs referenced by this pointer tree.
    fn collect_objs(&self, out: &mut BTreeSet<u64>) {
        match self {
            PtrVal::Base { obj, .. } => {
                out.insert(*obj);
            }
            PtrVal::Union {
                true_ptr,
                false_ptr,
                ..
            } => {
                true_ptr.collect_objs(out);
                false_ptr.collect_objs(out);
            }
            PtrVal::AliasedUnknown { .. } => {}
        }
    }
    /// Returns `true` if this pointer is unknown-aliased or references any object tainted by an indirect call.
    fn is_aliased(&self, aliased_objs: &BTreeSet<u64>) -> bool {
        match self {
            PtrVal::Base { obj, .. } => aliased_objs.contains(obj),
            PtrVal::Union {
                true_ptr,
                false_ptr,
                ..
            } => true_ptr.is_aliased(aliased_objs) || false_ptr.is_aliased(aliased_objs),
            PtrVal::AliasedUnknown { .. } => true,
        }
    }
}

/// An SSA value: a bit-vector term, a boolean (i1) formula, a pointer, or a struct tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Bv(Term),
    Bool(Formula),
    /// A pointer into statically-allocated objects (T8 / PtrUnion).
    Ptr(PtrVal),
    /// Aggregate struct/tuple value (e.g. `{ i32, i1 }` from `*.with.overflow.*`).
    Tuple(Vec<Val>),
}

const SENTINEL_NULL_OBJ: u64 = 1u64 << 30;
const SENTINEL_INT_OBJ: u64 = (1u64 << 30) + 1;

/// Converts a symbolic [`PtrVal`] into a non-null 64-bit address term `((obj + 1) << 32) + off`
/// so valid allocations never alias `NULL (0)` under `ptrtoaddr`/`ptrtoint` while preserving
/// exact intra-object pointer difference arithmetic (`ptrtoaddr(gep(p, off)) - ptrtoaddr(p) == off`).
fn ptrval_to_addr(pv: &PtrVal) -> Term {
    match pv {
        PtrVal::Base { obj, off: _ } if *obj == SENTINEL_NULL_OBJ => Term::bv_lit(0, 64),
        PtrVal::Base { obj, off } if *obj == SENTINEL_INT_OBJ => off.clone(),
        PtrVal::Base { obj, off } => {
            let base = Term::bv_lit((u128::from(*obj).saturating_add(1)) << 32, 64);
            Term::BVAdd(Box::new(base), Box::new(off.clone()))
        }
        PtrVal::Union {
            cond,
            true_ptr,
            false_ptr,
        } => Term::Ite(
            cond.clone(),
            Box::new(ptrval_to_addr(true_ptr)),
            Box::new(ptrval_to_addr(false_ptr)),
        ),
        PtrVal::AliasedUnknown { tag } => Term::var(tag.clone(), Sort::BitVec(64)),
    }
}

/// The single, monolithic memory state (Array(BitVec 64, BitVec 8)),
/// written flags (Array(BitVec 64, BitVec 1)), and per-object temporal liveness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalMemState {
    /// Global monolithic byte-addressed memory array.
    pub mem: Term,
    /// Global monolithic written-flags array.
    pub written: Term,
    /// Per-object 32-bit reference count (`BV32`) for lifecycle-tracked objects.
    pub refcounts: BTreeMap<u64, Term>,
    /// Per-object 1-bit freed flag (`BV1`: `0` = alive, `1` = freed) for lifecycle-tracked objects.
    pub freed: BTreeMap<u64, Term>,
    /// Bounded heap/slab allocator freelist and arena metadata state.
    pub alloc_state: AllocatorState,
    /// Pointer values stored in stack/struct pointer slots (`(obj_id, byte_offset) -> PtrVal`).
    ptr_slots: BTreeMap<(u64, u64), PtrVal>,
    /// Per-object struct / `kotype` tag array (`Array(BV32, BV32)`, Primitive 3).
    pub type_id_array: Term,
    /// Per-object indirect-call / vtable function signature array (`Array(BV32, BV32)`, Primitive 3).
    pub fn_sig_array: Term,
    /// Byte-addressed symbolic taint array (`Array(BV64, BV1)`, Primitive 5).
    pub taint_mem: Term,
    /// Objects potentially corrupted/aliased by an indirect function-pointer call.
    pub aliased_objs: BTreeSet<u64>,
    /// Objects wholesale-initialized by `llvm.memset`/`llvm.memcpy`/out-param calls along a path.
    pub bulk_init: BTreeMap<u64, Formula>,
}

/// Size representation for a modeled memory object.
#[derive(Clone, Debug)]
enum ObjSize {
    /// Statically known allocation byte size (e.g. stack `alloca`).
    Fixed(u64),
    /// Symbolic 64-bit byte size for an unsized pointer parameter.
    Symbolic(Term),
}

/// Metadata for an allocated object: size and whether it originates from a pointer parameter or global.
#[derive(Clone, Debug)]
struct ObjMeta {
    size: ObjSize,
    is_param: bool,
    is_global: bool,
}

/// The global memory context.
/// Memory addresses are 64-bit bitvectors: Concat(obj_id[32], offset[32]).
#[derive(Clone, Debug)]
struct MemCtx {
    objects: HashMap<u64, ObjMeta>,
    global_objs: HashMap<String, u64>,
    next_id: u64,
    initial_mem: GlobalMemState,
}

impl Default for MemCtx {
    fn default() -> Self {
        let bv64 = Sort::BitVec(64);
        let bv32 = Sort::BitVec(32);
        let mut objects = HashMap::new();
        for sid in [SENTINEL_NULL_OBJ, SENTINEL_INT_OBJ] {
            objects.insert(
                sid,
                ObjMeta {
                    size: ObjSize::Fixed(0),
                    is_param: false,
                    is_global: false,
                },
            );
        }
        Self {
            objects,
            global_objs: HashMap::new(),
            next_id: 0,
            initial_mem: GlobalMemState {
                mem: Term::var("global.mem.0", Sort::array(bv64.clone(), Sort::BitVec(8))),
                written: Term::var(
                    "global.written.0",
                    Sort::array(bv64.clone(), Sort::BitVec(1)),
                ),
                refcounts: BTreeMap::new(),
                freed: BTreeMap::new(),
                alloc_state: new_function_allocator(),
                ptr_slots: BTreeMap::new(),
                type_id_array: Term::var(
                    "global.type_id.0",
                    Sort::array(bv32.clone(), bv32.clone()),
                ),
                fn_sig_array: Term::var("global.fn_sig.0", Sort::array(bv32.clone(), bv32)),
                taint_mem: Term::var("global.taint.0", Sort::array(bv64, Sort::BitVec(1))),
                aliased_objs: BTreeSet::new(),
                bulk_init: BTreeMap::new(),
            },
        }
    }
}

impl MemCtx {
    fn fresh_object(&mut self, size: u64, _prefix: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjMeta {
                size: ObjSize::Fixed(size),
                is_param: false,
                is_global: false,
            },
        );
        id
    }

    fn fresh_global_object(&mut self, size: u64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjMeta {
                size: ObjSize::Fixed(size),
                is_param: false,
                is_global: true,
            },
        );
        id
    }

    fn fresh_param_object(&mut self, size_term: Term) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjMeta {
                size: ObjSize::Symbolic(size_term),
                is_param: true,
                is_global: false,
            },
        );
        id
    }

    fn fresh_symbolic_alloc_object(&mut self, size_term: Term) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjMeta {
                size: ObjSize::Symbolic(size_term),
                is_param: false,
                is_global: false,
            },
        );
        id
    }
}

/// Encodes an address into a 64-bit bit-vector as `Concat(obj_id[32], offset[32])`.
/// Guarantees structural non-aliasing across distinct objects in SMT theory of arrays.
fn make_addr(obj: u64, off: &Term) -> Term {
    if let Term::BitVecLit(v, _) = off {
        let addr = ((obj as u128) << 32) | (*v & 0xffff_ffff);
        return Term::bv_lit(addr, 64);
    }
    let obj_bv = Term::bv_lit(obj as u128, 32);
    let off_32 = Term::Extract(31, 0, Box::new(off.clone()));
    Term::BVConcat(Box::new(obj_bv), Box::new(off_32))
}

/// The control-flow view of a function during lowering.
struct Cfg {
    /// Successors of each block, in terminator order.
    succs: HashMap<String, Vec<String>>,
    /// Predecessors of each block.
    preds: HashMap<String, Vec<String>>,
}

/// Builds the CFG successor/predecessor maps and validates terminators.
fn build_cfg(func: &Function) -> LlvmResult<Cfg> {
    let mut succs: HashMap<String, Vec<String>> = HashMap::new();
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();

    for block in &func.blocks {
        let last = block.insts.last().ok_or_else(|| LlvmError::Lowering {
            msg: format!("block '{}' has no terminator", block.name),
        })?;
        let mut targets = Vec::new();
        match last {
            Inst::BrCond {
                true_label,
                false_label,
                ..
            } => {
                targets.push(true_label.clone());
                targets.push(false_label.clone());
            }
            Inst::BrUncond { dest } => {
                targets.push(dest.clone());
            }
            Inst::Ret { .. } | Inst::Unreachable | Inst::Unwind => {}
            other => {
                return Err(LlvmError::Lowering {
                    msg: format!(
                        "block '{}' does not end in a terminator (last inst: {other:?})",
                        block.name
                    ),
                });
            }
        }
        for t in &targets {
            preds.entry(t.clone()).or_default().push(block.name.clone());
        }
        succs.insert(block.name.clone(), targets);
    }

    // Ensure every referenced block exists.
    for (b, targs) in &succs {
        for t in targs {
            if !succs.contains_key(t) {
                return Err(LlvmError::Lowering {
                    msg: format!("block '{b}' branches to undefined block '{t}'"),
                });
            }
        }
    }

    Ok(Cfg { succs, preds })
}

/// Kahn's algorithm topological order. Returns `Err` if the CFG has a cycle
/// (a back-edge), which T5 reports as `loop_requires_T7`.
fn topo_order(cfg: &Cfg, entry: &str) -> LlvmResult<Vec<String>> {
    let mut indeg: HashMap<String, usize> = cfg.succs.keys().map(|b| (b.clone(), 0)).collect();
    for targets in cfg.succs.values() {
        for t in targets {
            *indeg.entry(t.clone()).or_insert(0) += 1;
        }
    }
    // Entry block has no incoming edges (its indeg should already be 0).
    let mut queue: Vec<String> = indeg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(b, _)| b.clone())
        .collect();
    queue.sort();
    let mut order = Vec::new();
    while let Some(b) = queue.pop() {
        order.push(b.clone());
        if let Some(targets) = cfg.succs.get(&b) {
            for t in targets {
                if let Some(d) = indeg.get_mut(t) {
                    *d -= 1;
                    if *d == 0 {
                        queue.push(t.clone());
                        queue.sort();
                    }
                }
            }
        }
    }
    if order.len() != cfg.succs.len() {
        return Err(LlvmError::Unsupported {
            construct: "loop_requires_T7".to_string(),
            line: 0,
        });
    }
    // Reorder so the entry block comes first.
    if let Some(pos) = order.iter().position(|b| b == entry) {
        let e = order.remove(pos);
        order.insert(0, e);
    }
    Ok(order)
}

/// The bit width of a supported integer type, or an error.
fn int_width(ty: &Type) -> LlvmResult<u32> {
    match ty {
        Type::Int(w) if *w >= 1 && *w <= 1026 => Ok(*w),
        Type::Float(w) => Ok(*w),
        other => Err(LlvmError::Unsupported {
            construct: other.unsupported_name(),
            line: 0,
        }),
    }
}

/// Converts an operand to a `Term` of the given width.
fn operand_to_term(op: &Operand, width: u32, ssa: &HashMap<String, Val>) -> LlvmResult<Term> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Bv(t) => Ok(t.clone()),
                Val::Bool(f) => {
                    // LLVM i1 is represented as Val::Bool in ICmp, but may be cast (zext/sext) or used as a bit-vector.
                    let b1 = Term::Ite(
                        Box::new(f.clone()),
                        Box::new(Term::bv_lit(1, 1)),
                        Box::new(Term::bv_lit(0, 1)),
                    );
                    if width == 1 {
                        Ok(b1)
                    } else {
                        Ok(Term::ZeroExtend(width - 1, Box::new(b1)))
                    }
                }
                Val::Ptr { .. } | Val::Tuple(_) => Err(LlvmError::Lowering {
                    msg: format!("expected bit-vector '%{name}', found pointer or aggregate"),
                }),
            }
        }
        Operand::ConstInt(v) => Ok(Term::bv_lit(to_twos_complement(*v, width), width)),
        Operand::ConstBigInt(s) => {
            let bv = probare_ir::BigBv::parse_str(s, width).map_err(|e| LlvmError::Lowering {
                msg: format!("failed to parse big integer '{s}': {e}"),
            })?;
            Ok(Term::big_bv_lit(bv, width))
        }
        Operand::ConstBool(b) => Ok(Term::bv_lit(if *b { 1 } else { 0 }, width)),
        Operand::ConstNull => Ok(Term::bv_lit(0, width)),
        Operand::ConstPtrInt(v) => Ok(Term::bv_lit(to_twos_complement(*v, width), width)),
        Operand::Global(name) => Err(LlvmError::Unsupported {
            construct: format!("global reference @{name}"),
            line: 0,
        }),
        other => Err(LlvmError::Unsupported {
            construct: format!("operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a boolean-typed operand (i1) to a `Formula`.
fn operand_to_bool(op: &Operand, ssa: &HashMap<String, Val>) -> LlvmResult<Formula> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Bool(f) => Ok(f.clone()),
                Val::Bv(t) => Ok(Formula::eq(t.clone(), Term::bv_lit(1, 1))),
                Val::Ptr { .. } | Val::Tuple(_) => Err(LlvmError::Lowering {
                    msg: format!("expected boolean '%{name}', found pointer or aggregate"),
                }),
            }
        }
        Operand::ConstBool(b) => Ok(if *b { Formula::True } else { Formula::False }),
        Operand::Global(name) => Err(LlvmError::Unsupported {
            construct: format!("global reference @{name}"),
            line: 0,
        }),
        other => Err(LlvmError::Unsupported {
            construct: format!("boolean operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a pointer-typed operand to its `PtrVal`.
fn operand_to_ptrval(
    op: &Operand,
    ssa: &HashMap<String, Val>,
    global_objs: &HashMap<String, u64>,
) -> LlvmResult<PtrVal> {
    operand_to_ptrval_inner(op, ssa, global_objs, false)
}

/// Converts a pointer-typed operand to `PtrVal`, allowing `null` and `inttoptr` sentinel values.
fn operand_to_ptrval_or_sentinel(
    op: &Operand,
    ssa: &HashMap<String, Val>,
    global_objs: &HashMap<String, u64>,
) -> LlvmResult<PtrVal> {
    operand_to_ptrval_inner(op, ssa, global_objs, true)
}

fn operand_to_ptrval_inner(
    op: &Operand,
    ssa: &HashMap<String, Val>,
    global_objs: &HashMap<String, u64>,
    allow_sentinel: bool,
) -> LlvmResult<PtrVal> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Ptr(pval) => Ok(pval.clone()),
                Val::Bv(_) if allow_sentinel => Ok(PtrVal::AliasedUnknown {
                    tag: format!("int_ptr_{name}"),
                }),
                Val::Bv(_) => Err(LlvmError::Unsupported {
                    construct: format!("integer used as pointer '%{name}'"),
                    line: 0,
                }),
                Val::Bool(_) | Val::Tuple(_) => Err(LlvmError::Lowering {
                    msg: format!("expected pointer '%{name}', found non-pointer"),
                }),
            }
        }
        Operand::ConstNull if allow_sentinel => Ok(PtrVal::Base {
            obj: SENTINEL_NULL_OBJ,
            off: Term::bv_lit(0, 64),
        }),
        Operand::ConstNull => Err(LlvmError::Unsupported {
            construct: "null pointer dereference (no object)".to_string(),
            line: 0,
        }),
        Operand::ConstPtrInt(v) => Ok(PtrVal::Base {
            obj: SENTINEL_INT_OBJ,
            off: Term::bv_lit((*v as u64) as u128, 64),
        }),
        Operand::Global(name) => {
            if let Some(&gid) = global_objs.get(name) {
                Ok(PtrVal::Base {
                    obj: gid,
                    off: Term::bv_lit(0, 64),
                })
            } else {
                Err(LlvmError::Unsupported {
                    construct: format!("global reference @{name}"),
                    line: 0,
                })
            }
        }
        Operand::GlobalOffset(name, off) => {
            if let Some(&gid) = global_objs.get(name) {
                Ok(PtrVal::Base {
                    obj: gid,
                    off: Term::bv_lit((*off as u64) as u128, 64),
                })
            } else {
                Err(LlvmError::Unsupported {
                    construct: format!("global reference @{name}"),
                    line: 0,
                })
            }
        }
        other => Err(LlvmError::Unsupported {
            construct: format!("pointer operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a call argument to a bit-vector term, converting `Val::Ptr` via `ptrval_to_addr`.
fn call_arg_to_term(
    op: &Operand,
    pty: &Type,
    w: u32,
    ssa: &HashMap<String, Val>,
    global_objs: &HashMap<String, u64>,
) -> LlvmResult<Term> {
    if *pty == Type::Ptr {
        if let Ok(pv) = operand_to_ptrval_or_sentinel(op, ssa, global_objs) {
            return Ok(ptrval_to_addr(&pv));
        }
    }
    operand_to_term(op, w, ssa)
}

/// Converts a pointer-typed operand to its `(object id, byte offset)` pair.
/// Returns error if the pointer is an unresolved conditional union.
#[allow(dead_code)]
fn operand_to_ptr(op: &Operand, ssa: &HashMap<String, Val>) -> LlvmResult<(u64, Term)> {
    let empty_globals = HashMap::new();
    let pval = operand_to_ptrval(op, ssa, &empty_globals)?;
    match pval {
        PtrVal::Base { obj, off } => Ok((obj, off)),
        PtrVal::Union { .. } | PtrVal::AliasedUnknown { .. } => Err(LlvmError::Lowering {
            msg: "unresolved conditional or aliased pointer in simple pointer context".to_string(),
        }),
    }
}

/// A `Term` expression paired with the set of definedness obligations it
/// produced (empty for defined-everywhere operations).
struct LoweredVal {
    val: Val,
    obligations: Vec<(String, String, Formula)>, // (label, kind, goal)
}

// ---- T8 memory-model helpers -------------------------------------------------

/// Extracts a constant `u64` from a bit-vector literal or zero/sign-extended literal, if constant.
fn const_bv_u64(t: &Term) -> Option<u64> {
    match t {
        Term::BitVecLit(v, _) => Some(*v as u64),
        Term::ZeroExtend(_, inner) => const_bv_u64(inner),
        Term::Extract(hi, lo, inner) => {
            let iv = const_bv_u64(inner)?;
            let width = hi.saturating_sub(*lo) + 1;
            let mask = if width >= 64 {
                u64::MAX
            } else {
                (1u64 << width) - 1
            };
            Some((iv >> *lo) & mask)
        }
        _ => None,
    }
}

/// 64-bit bit-vector addition (both operands BV64).
fn bv_add64(a: &Term, b: &Term) -> Term {
    if let (Term::BitVecLit(va, wa), Term::BitVecLit(vb, wb)) = (a, b) {
        if *wa == 64 && *wb == 64 {
            let sum = va.wrapping_add(*vb) & 0xffff_ffff_ffff_ffff;
            return Term::bv_lit(sum, 64);
        }
    }
    Term::BVAdd(Box::new(a.clone()), Box::new(b.clone()))
}

/// 64-bit bit-vector multiplication (both operands BV64).
fn bv_mul64(a: &Term, b: &Term) -> Term {
    if let (Term::BitVecLit(va, wa), Term::BitVecLit(vb, wb)) = (a, b) {
        if *wa == 64 && *wb == 64 {
            let prod = va.wrapping_mul(*vb) & 0xffff_ffff_ffff_ffff;
            return Term::bv_lit(prod, 64);
        }
    }
    Term::BVMul(Box::new(a.clone()), Box::new(b.clone()))
}

/// Extracts `(obj_id, optional_const_off32)` from a [`make_addr`] bit-vector term.
fn decompose_addr(addr: &Term) -> Option<(u32, Option<u32>)> {
    match addr {
        Term::BitVecLit(v, 64) => Some(((*v >> 32) as u32, Some((*v & 0xffff_ffff) as u32))),
        Term::BVConcat(hi, lo) => {
            if let Term::BitVecLit(obj, 32) = &**hi {
                let off = match &**lo {
                    Term::BitVecLit(o, 32) => Some(*o as u32),
                    _ => None,
                };
                Some((*obj as u32, off))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Returns `true` when two modeled addresses provably refer to distinct bytes.
fn addrs_disjoint(a: &Term, b: &Term) -> bool {
    match (decompose_addr(a), decompose_addr(b)) {
        (Some((oa, off_a)), Some((ob, off_b))) => {
            oa != ob || matches!((off_a, off_b), (Some(x), Some(y)) if x != y)
        }
        _ => {
            matches!((a, b), (Term::BitVecLit(sa, w1), Term::BitVecLit(ta, w2)) if w1 == w2 && sa != ta)
        }
    }
}

/// Constant-folds or reduces Read-Over-Write (ROW) on SMT array terms.
fn simplify_select(mem: &Term, target_addr: &Term) -> Option<Term> {
    fn reduce(mem: &Term, target_addr: &Term) -> Option<Term> {
        match mem {
            Term::Store(inner_m, store_addr, store_val) => {
                if **store_addr == *target_addr {
                    Some((**store_val).clone())
                } else if addrs_disjoint(store_addr, target_addr) {
                    Some(reduce(inner_m, target_addr).unwrap_or_else(|| {
                        Term::Select(Box::new((**inner_m).clone()), Box::new(target_addr.clone()))
                    }))
                } else if matches!(
                    (&**store_addr, target_addr),
                    (Term::BitVecLit(sa, w1), Term::BitVecLit(ta, w2)) if w1 == w2 && sa == ta
                ) {
                    Some((**store_val).clone())
                } else {
                    None
                }
            }
            _ => Some(Term::Select(
                Box::new(mem.clone()),
                Box::new(target_addr.clone()),
            )),
        }
    }
    match mem {
        Term::Store(_, _, _) => reduce(mem, target_addr),
        _ => None,
    }
}

/// Sign-extends a bit-vector term of width `w` to 64 bits.
fn sext_to_64(t: &Term, w: u32) -> Term {
    if let Term::BitVecLit(val, cur_w) = t {
        let sign_bit = (val >> (cur_w - 1)) & 1;
        let extended = if sign_bit == 1 && *cur_w < 64 {
            let mask = (1u128 << (64 - cur_w)) - 1;
            (mask << cur_w) | val
        } else {
            *val
        };
        return Term::bv_lit(extended & 0xffff_ffff_ffff_ffff, 64);
    }
    if w >= 64 {
        t.clone()
    } else {
        Term::SignExtend(64 - w, Box::new(t.clone()))
    }
}

/// Byte size of a type (for the GEP pointer index), including named structs.
fn type_size(ty: &Type, module: &Module) -> LlvmResult<u64> {
    match ty {
        Type::Array(n, elem) => {
            let (esz, _) = size_and_align(elem).ok_or_else(|| LlvmError::Unsupported {
                construct: format!("array element type '{elem}'"),
                line: 0,
            })?;
            Ok(n * esz)
        }
        Type::Other(name) => module
            .structs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, l)| l.size)
            .ok_or_else(|| LlvmError::Unsupported {
                construct: format!("unknown struct '{name}'"),
                line: 0,
            }),
        _ => size_and_align(ty)
            .map(|(s, _)| s)
            .ok_or_else(|| LlvmError::Unsupported {
                construct: format!("type '{ty}'"),
                line: 0,
            }),
    }
}

/// The out-of-bounds obligation for a `bytes`-byte access at `off` into an
/// object of `size` bytes: `off <= size - bytes` (unsigned, overflow-free since
/// `off` only passes when it is at most a small constant).
fn oob_goal(off: &Term, size: u64, bytes: u64) -> Formula {
    if bytes > size {
        Formula::False
    } else {
        Formula::BvULe(
            Box::new(off.clone()),
            Box::new(Term::bv_lit((size - bytes) as u128, 64)),
        )
    }
}

/// Generalized bounds obligation supporting both statically sized stack objects
/// and unsized pointer parameters with symbolic byte lengths.
fn oob_goal_for_size(off: &Term, size: &ObjSize, bytes: u64) -> Formula {
    match size {
        ObjSize::Fixed(sz) => oob_goal(off, *sz, bytes),
        ObjSize::Symbolic(sz_term) => {
            let need = Term::bv_lit(bytes as u128, 64);
            Formula::and(vec![
                Formula::BvULe(Box::new(need.clone()), Box::new(sz_term.clone())),
                Formula::BvULe(
                    Box::new(off.clone()),
                    Box::new(Term::BVSub(Box::new(sz_term.clone()), Box::new(need))),
                ),
            ])
        }
    }
}

/// Strips `.k<N>` loop-unrolling suffixes so unrolled instructions still resolve `!dbg` metadata.
fn strip_unroll_suffix(raw: &str) -> String {
    let mut cur = raw;
    while let Some(pos) = cur.rfind(".k") {
        let tail = &cur[pos + 2..];
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            cur = &cur[..pos];
        } else {
            break;
        }
    }
    cur.to_string()
}

/// Looks up the `!dbg` metadata node ID and source line number for an instruction.
fn lookup_inst_dbg(
    func: &Function,
    module: &Module,
    block_name: &str,
    inst_key: &str,
) -> (Option<u64>, Option<u32>) {
    let base_b = strip_unroll_suffix(block_name);
    let base_i = strip_unroll_suffix(inst_key);
    let dbg_id = func
        .inst_dbg
        .get(&(block_name.to_string(), inst_key.to_string()))
        .copied()
        .or_else(|| func.inst_dbg.get(&(base_b, base_i)).copied());
    let source_line = dbg_id
        .and_then(|id| module.debug_info.get_location(id))
        .map(|loc| loc.line)
        .filter(|&line| line > 0);
    (dbg_id, source_line)
}

/// Determines whether pointer parameter `pname` (or any GEP/Phi/Select/pointer-slot alias of it)
/// is ever dereferenced or passed to a memory/shared-region primitive in `func`.
fn is_ptr_param_dereferenced(func: &Function, pname: &str) -> bool {
    let mut aliases: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut ptr_slots_holding_alias: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    aliases.insert(pname.to_string());

    let mut changed = true;
    while changed {
        changed = false;
        for block in &func.blocks {
            for inst in &block.insts {
                match inst {
                    Inst::GetElementPtr { base, result, .. } => {
                        if matches!(base, Operand::Local(b) if aliases.contains(b))
                            && aliases.insert(result.clone())
                        {
                            changed = true;
                        }
                    }
                    Inst::Phi {
                        ty: Type::Ptr,
                        incoming,
                        result,
                    } => {
                        let any_alias = incoming
                            .iter()
                            .any(|(op, _)| matches!(op, Operand::Local(n) if aliases.contains(n)));
                        if any_alias && aliases.insert(result.clone()) {
                            changed = true;
                        }
                    }
                    Inst::Select {
                        ty: Type::Ptr,
                        t,
                        f,
                        result,
                        ..
                    } => {
                        let any_alias = matches!(t, Operand::Local(n) if aliases.contains(n))
                            || matches!(f, Operand::Local(n) if aliases.contains(n));
                        if any_alias && aliases.insert(result.clone()) {
                            changed = true;
                        }
                    }
                    Inst::Store {
                        ty: Type::Ptr,
                        val: Operand::Local(v),
                        ptr: Operand::Local(slot),
                        ..
                    } => {
                        if aliases.contains(v) && ptr_slots_holding_alias.insert(slot.clone()) {
                            changed = true;
                        }
                    }
                    Inst::Load {
                        ty: Type::Ptr,
                        ptr: Operand::Local(slot),
                        result,
                        ..
                    } => {
                        if ptr_slots_holding_alias.contains(slot) && aliases.insert(result.clone())
                        {
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::Load {
                    ptr: Operand::Local(p),
                    ..
                }
                | Inst::Store {
                    ptr: Operand::Local(p),
                    ..
                } => {
                    if aliases.contains(p) {
                        return true;
                    }
                }
                Inst::Call { callee, args, .. } => {
                    if callee.ends_with("ptr_size")
                        || callee.ends_with("__probare_set_type_id")
                        || callee.ends_with("__probare_set_fn_sig")
                        || callee.ends_with("__probare_container_of")
                        || callee.ends_with("__probare_indirect_call_check")
                        || is_shared_read_helper_call(callee)
                        || is_shared_write_helper_call(callee)
                        || copy_from_user_src_arg(callee).is_some()
                        || crate::taint_diff::classify_taint_source_call(callee).is_some()
                        || crate::concurrency::classify_sync_call(callee, args).is_some()
                    {
                        for (aop, _) in args {
                            if matches!(aop, Operand::Local(p) if aliases.contains(p)) {
                                return true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    is_root_ptr_lifecycle_tracked(func, pname)
}

/// Parses a `__probare_requires(...)` precondition string into a Logic IR [`Formula`].
fn parse_precondition_contract(
    expr_str: &str,
    func_name: &str,
    params: &[(String, Type)],
    ssa: &HashMap<String, Val>,
) -> Option<Formula> {
    let s = expr_str.trim();
    if s.is_empty() || s == "true" || s == "1" {
        return Some(Formula::True);
    }
    if s == "false" || s == "0" {
        return Some(Formula::False);
    }
    if let Some(parts) = split_top_level_binop(s, "&&") {
        let mut conj = Vec::new();
        for p in parts {
            conj.push(parse_precondition_contract(p, func_name, params, ssa)?);
        }
        return Some(Formula::and(conj));
    }
    if let Some(parts) = split_top_level_binop(s, "||") {
        let mut disj = Vec::new();
        for p in parts {
            disj.push(parse_precondition_contract(p, func_name, params, ssa)?);
        }
        return Some(Formula::or(disj));
    }
    if s.starts_with('(') && s.ends_with(')') {
        return parse_precondition_contract(&s[1..s.len() - 1], func_name, params, ssa);
    }
    if let Some(rest) = s.strip_prefix('!') {
        let inner = parse_precondition_contract(rest, func_name, params, ssa)?;
        return Some(Formula::negate(inner));
    }

    for op in ["<=", ">=", "==", "!=", "<", ">"] {
        if let Some((lhs_raw, rhs_raw)) = s.split_once(op) {
            let lhs_s = lhs_raw.trim();
            let rhs_s = rhs_raw.trim();
            let (lt, lw, lsigned) = resolve_contract_atom(lhs_s, func_name, params, ssa, None)?;
            let (rt, _rw, _) =
                resolve_contract_atom(rhs_s, func_name, params, ssa, Some((lw, lsigned)))?;
            let f = match (op, lsigned) {
                ("==", _) => Formula::eq(lt, rt),
                ("!=", _) => Formula::negate(Formula::eq(lt, rt)),
                ("<=", true) => Formula::BvSLe(Box::new(lt), Box::new(rt)),
                ("<=", false) => Formula::BvULe(Box::new(lt), Box::new(rt)),
                (">=", true) => Formula::BvSGe(Box::new(lt), Box::new(rt)),
                (">=", false) => Formula::BvUGe(Box::new(lt), Box::new(rt)),
                ("<", true) => Formula::BvSLt(Box::new(lt), Box::new(rt)),
                ("<", false) => Formula::BvULt(Box::new(lt), Box::new(rt)),
                (">", true) => Formula::BvSGt(Box::new(lt), Box::new(rt)),
                (">", false) => Formula::BvUGt(Box::new(lt), Box::new(rt)),
                _ => return None,
            };
            return Some(f);
        }
    }

    let (t, w, _) = resolve_contract_atom(s, func_name, params, ssa, None)?;
    Some(Formula::negate(Formula::eq(t, Term::bv_lit(0, w))))
}

fn split_top_level_binop<'a>(s: &'a str, sep: &str) -> Option<Vec<&'a str>> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut last = 0usize;
    let bytes = s.as_bytes();
    let sep_b = sep.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            depth += 1;
            i += 1;
        } else if bytes[i] == b')' {
            depth = depth.saturating_sub(1);
            i += 1;
        } else if depth == 0
            && i + sep_b.len() <= bytes.len()
            && &bytes[i..i + sep_b.len()] == sep_b
        {
            parts.push(s[last..i].trim());
            i += sep_b.len();
            last = i;
        } else {
            i += 1;
        }
    }
    if parts.is_empty() {
        None
    } else {
        parts.push(s[last..].trim());
        Some(parts)
    }
}

fn resolve_contract_atom(
    atom: &str,
    func_name: &str,
    params: &[(String, Type)],
    ssa: &HashMap<String, Val>,
    hint: Option<(u32, bool)>,
) -> Option<(Term, u32, bool)> {
    let clean = atom.trim().trim_start_matches('%');
    if let Some(hex_s) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        let v = u128::from_str_radix(hex_s, 16).ok()?;
        let (w, signed) = hint.unwrap_or((64, false));
        return Some((Term::bv_lit(v, w), w, signed));
    }
    if let Ok(iv) = clean.parse::<i128>() {
        let (w, signed) = hint.unwrap_or((32, iv < 0));
        return Some((Term::bv_lit(to_twos_complement(iv, w), w), w, signed));
    }
    if let Some(base_p) = clean
        .strip_suffix(".size")
        .or_else(|| clean.strip_suffix("_size"))
    {
        if params.iter().any(|(pn, _)| pn == base_p) {
            return Some((
                Term::var(format!("{func_name}.{base_p}.size"), Sort::BitVec(64)),
                64,
                false,
            ));
        }
    }
    if let Some(Val::Bv(t)) = ssa.get(clean) {
        let w = t.sort().and_then(|s| s.bit_width()).unwrap_or(64);
        let signed = !matches!(
            params.iter().find(|(pn, _)| pn == clean),
            Some((_, Type::Ptr))
        );
        return Some((t.clone(), w, signed));
    }
    if let Some((pn, pty)) = params.iter().find(|(pn, _)| pn == clean) {
        match pty {
            Type::Int(w) => {
                return Some((
                    Term::var(format!("{func_name}.{pn}"), Sort::BitVec(*w)),
                    *w,
                    true,
                ));
            }
            Type::Ptr => {
                return Some((
                    Term::var(format!("{func_name}.{pn}.size"), Sort::BitVec(64)),
                    64,
                    false,
                ));
            }
            _ => {}
        }
    }
    None
}

/// The uninitialized-read obligation: every one of `bytes` bytes at `(obj, off)` has
/// its `written` flag set (== 1).
fn uninit_goal(written: &Term, obj: u64, off: &Term, bytes: u64) -> Formula {
    let mut goals = Vec::new();
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        let flag = simplify_select(written, &addr)
            .unwrap_or_else(|| Term::Select(Box::new(written.clone()), Box::new(addr)));
        goals.push(Formula::eq(flag, Term::bv_lit(1, 1)));
    }
    Formula::and(goals)
}

/// Little-endian load of `bytes` bytes into a `width`-bit value from `(obj, off)`.
/// Byte 0 is least significant.
fn load_bytes(mem: &Term, obj: u64, off: &Term, bytes: u64, width: u32) -> Term {
    let mut acc: Option<Term> = None;
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        let byte = simplify_select(mem, &addr)
            .unwrap_or_else(|| Term::Select(Box::new(mem.clone()), Box::new(addr)));
        let ext = if width > 8 {
            Term::ZeroExtend(width - 8, Box::new(byte))
        } else {
            byte
        };
        let shifted = if i == 0 {
            ext
        } else {
            Term::BVShl(
                Box::new(ext),
                Box::new(Term::bv_lit((8 * i) as u128, width)),
            )
        };
        acc = Some(match acc {
            None => shifted,
            Some(a) => Term::BVOr(Box::new(a), Box::new(shifted)),
        });
    }
    acc.unwrap_or_else(|| Term::bv_lit(0, width))
}

/// Little-endian store of a `width`-bit value as `bytes` bytes at `(obj, off)`,
/// returning the updated memory array.
fn store_bytes(mem: &Term, obj: u64, off: &Term, value: &Term, bytes: u64, width: u32) -> Term {
    let mut m = mem.clone();
    for i in 0..bytes {
        let byte = if width <= 8 {
            value.clone()
        } else {
            Term::Extract((8 * i + 7) as u32, (8 * i) as u32, Box::new(value.clone()))
        };
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        m = Term::Store(Box::new(m), Box::new(addr), Box::new(byte));
    }
    m
}

/// Marks `bytes` bytes at `(obj, off)` with 1-bit taint `tbit`, returning the updated
/// taint array (`Primitive 5`).
fn store_taint_bytes(taint_mem: &Term, obj: u64, off: &Term, tbit: &Term, bytes: u64) -> Term {
    let mut t = taint_mem.clone();
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        t = Term::Store(Box::new(t), Box::new(addr), Box::new(tbit.clone()));
    }
    t
}

/// Reads the 1-bit taint OR across `bytes` bytes at `(obj, off)` (`Primitive 5`),
/// defaulting to untainted `0_1` on unwritten initial memory (`global.taint.0`).
fn load_taint_bytes(taint_mem: &Term, obj: u64, off: &Term, bytes: u64) -> Term {
    let mut acc = Term::bv_lit(0, 1);
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        if let Some(bit) = simplify_select(taint_mem, &addr) {
            acc = probare_ir::TaintState::join_bits(&acc, &bit);
        } else if !matches!(taint_mem, Term::Var(n, _) if n == "global.taint.0") {
            let sel = Term::Select(Box::new(taint_mem.clone()), Box::new(addr));
            acc = probare_ir::TaintState::join_bits(&acc, &sel);
        }
    }
    acc
}

/// Marks `bytes` bytes at `(obj, off)` as written (flag 1), returning the updated
/// written-flags array.
fn store_written(written: &Term, obj: u64, off: &Term, bytes: u64) -> Term {
    let mut w = written.clone();
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        w = Term::Store(Box::new(w), Box::new(addr), Box::new(Term::bv_lit(1, 1)));
    }
    w
}

/// Computes the byte offset of a `getelementptr` and its in-bounds obligations.
///
/// The first index is the pointer index (advance `sizeof(ty)`); each later
/// index advances by the size of the current element type and descends into it.
/// Arrays contribute an `OobGep` obligation (`0 <= idx < N`, signed); struct
/// field indices must be constants and advance by the field's byte offset.
fn gep_offset(
    ty: &Type,
    indices: &[(Operand, Type)],
    module: &Module,
    ssa: &HashMap<String, Val>,
) -> LlvmResult<(Term, Vec<Formula>)> {
    let mut offset = Term::bv_lit(0, 64);
    let mut oob: Vec<Formula> = Vec::new();

    let mut iter = indices.iter();
    let (i0, i0ty) = iter.next().ok_or_else(|| LlvmError::Unsupported {
        construct: "getelementptr with no indices".to_string(),
        line: 0,
    })?;
    let i0w = int_width(i0ty)?;
    let i0term = operand_to_term(i0, i0w, ssa)?;
    let i064 = sext_to_64(&i0term, i0w);
    let total = type_size(ty, module)?;
    offset = bv_add64(&offset, &bv_mul64(&i064, &Term::bv_lit(total as u128, 64)));

    let mut cur = ty.clone();
    for (idx_op, idx_ty) in iter {
        let idxw = int_width(idx_ty)?;
        let idx = operand_to_term(idx_op, idxw, ssa)?;
        let idx64 = sext_to_64(&idx, idxw);
        match &cur {
            Type::Array(n, elem) => {
                let (esz, _) = size_and_align(elem).ok_or_else(|| LlvmError::Unsupported {
                    construct: format!("array element type '{elem}'"),
                    line: 0,
                })?;
                oob.push(safe_index(idx.clone(), *n, true, idxw));
                offset = bv_add64(&offset, &bv_mul64(&idx64, &Term::bv_lit(esz as u128, 64)));
                cur = (**elem).clone();
            }
            Type::Other(name) => {
                let layout: &StructLayout = module
                    .structs
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, l)| l)
                    .ok_or_else(|| LlvmError::Unsupported {
                        construct: format!("unknown struct '{name}'"),
                        line: 0,
                    })?;
                let field = match idx_op {
                    Operand::ConstInt(k) if *k >= 0 => *k as usize,
                    _ => {
                        return Err(LlvmError::Unsupported {
                            construct: "non-constant struct field index".to_string(),
                            line: 0,
                        });
                    }
                };
                let (fty, foff) =
                    layout
                        .fields
                        .get(field)
                        .ok_or_else(|| LlvmError::Unsupported {
                            construct: format!("struct '{name}' field index {field} out of range"),
                            line: 0,
                        })?;
                offset = bv_add64(&offset, &Term::bv_lit(*foff as u128, 64));
                cur = fty.clone();
            }
            Type::Int(_) => {
                let (sz, _) = size_and_align(&cur).ok_or_else(|| LlvmError::Unsupported {
                    construct: format!("type '{cur}'"),
                    line: 0,
                })?;
                offset = bv_add64(
                    &offset,
                    &Term::BVMul(Box::new(idx64), Box::new(Term::bv_lit(sz as u128, 64))),
                );
            }
            other => {
                return Err(LlvmError::Unsupported {
                    construct: format!("getelementptr on type '{other}'"),
                    line: 0,
                });
            }
        }
    }

    Ok((offset, oob))
}

/// Lowers one non-terminator, non-phi instruction into its value and obligations.
fn lower_inst(
    inst: &Inst,
    ssa: &HashMap<String, Val>,
    global_objs: &HashMap<String, u64>,
    size_ops: &BTreeMap<String, SizeSinkKind>,
    func_name: &str,
    block_name: &str,
    instr_label: &str,
) -> LlvmResult<LoweredVal> {
    let mut obs = Vec::new();
    let push_ob = |obs: &mut Vec<(String, String, Formula)>, kind: &str, goal: Formula| {
        obs.push((
            obligation_label(func_name, block_name, instr_label, kind),
            kind.to_string(),
            goal,
        ));
    };

    let val = match inst {
        Inst::BinOp {
            op,
            nsw,
            nuw,
            ty,
            lhs,
            rhs,
            ..
        } => {
            let w = int_width(ty)?;
            let lt = operand_to_term(lhs, w, ssa)?;
            let rt = operand_to_term(rhs, w, ssa)?;
            let result: Term = match op {
                BinOp::Add => Term::BVAdd(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Sub => Term::BVSub(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Mul => Term::BVMul(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::SDiv => Term::BVSDiv(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::UDiv => Term::BVUDiv(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::SRem => Term::BVSRem(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::URem => Term::BVURem(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Shl => Term::BVShl(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::LShr => Term::BVLshr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::AShr => Term::BVAshr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::And => Term::BVAnd(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Or => Term::BVOr(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::Xor => Term::BVXor(Box::new(lt.clone()), Box::new(rt.clone())),
                BinOp::UAddSat => {
                    let max = if w <= 128 {
                        Term::bv_lit(
                            if w >= 128 {
                                u128::MAX
                            } else {
                                (1u128 << w) - 1
                            },
                            w,
                        )
                    } else {
                        let mut bv = probare_ir::BigBv::zero();
                        bv.limbs = vec![u64::MAX; (w as usize).div_ceil(64)];
                        bv.mask_to_width(w);
                        Term::big_bv_lit(bv, w)
                    };
                    let sum = Term::BVAdd(Box::new(lt.clone()), Box::new(rt.clone()));
                    let no_overflow = Formula::BvULt(
                        Box::new(lt.clone()),
                        Box::new(Term::BVSub(Box::new(max.clone()), Box::new(rt.clone()))),
                    );
                    Term::Ite(Box::new(no_overflow), Box::new(sum), Box::new(max))
                }
                BinOp::USubSat => {
                    let zero = Term::bv_lit(0, w);
                    let diff = Term::BVSub(Box::new(lt.clone()), Box::new(rt.clone()));
                    let no_underflow = Formula::BvUGe(Box::new(lt.clone()), Box::new(rt.clone()));
                    Term::Ite(Box::new(no_underflow), Box::new(diff), Box::new(zero))
                }
            };

            // Definedness obligations.
            let is_neg_zero =
                matches!(op, BinOp::Sub) && *nsw && matches!(lhs, Operand::ConstInt(0));
            match op {
                BinOp::Add => {
                    if mutant!("M110", false, *nsw) {
                        push_ob(
                            &mut obs,
                            "AddNsw",
                            probare_ir::c_add_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "AddNuw",
                            probare_ir::c_add_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::Sub => {
                    if mutant!("M113", false, is_neg_zero) {
                        push_ob(&mut obs, "NegMin", probare_ir::c_neg(rt.clone(), w));
                    } else if *nsw {
                        push_ob(
                            &mut obs,
                            "SubNsw",
                            probare_ir::c_sub_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "SubNuw",
                            probare_ir::c_sub_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::Mul => {
                    if *nsw {
                        push_ob(
                            &mut obs,
                            "MulNsw",
                            probare_ir::c_mul_nsw(lt.clone(), rt.clone(), w),
                        );
                    }
                    if *nuw {
                        push_ob(
                            &mut obs,
                            "MulNuw",
                            probare_ir::c_mul_nuw(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::SDiv => {
                    if mutant!("M111", false, true) {
                        push_ob(
                            &mut obs,
                            "DivZero",
                            probare_ir::c_sdiv(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::SRem => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_srem(lt.clone(), rt.clone(), w),
                ),
                BinOp::UDiv => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_udiv(lt.clone(), rt.clone(), w),
                ),
                BinOp::URem => push_ob(
                    &mut obs,
                    "DivZero",
                    probare_ir::c_urem(lt.clone(), rt.clone(), w),
                ),
                BinOp::Shl => {
                    if mutant!("M112", false, true) {
                        push_ob(
                            &mut obs,
                            "ShiftRange",
                            probare_ir::c_shl(lt.clone(), rt.clone(), w),
                        );
                    }
                }
                BinOp::LShr => push_ob(
                    &mut obs,
                    "ShiftRange",
                    probare_ir::c_lshr(lt.clone(), rt.clone(), w),
                ),
                BinOp::AShr => push_ob(
                    &mut obs,
                    "ShiftRange",
                    probare_ir::c_ashr(lt.clone(), rt.clone(), w),
                ),
                BinOp::And | BinOp::Or | BinOp::Xor | BinOp::UAddSat | BinOp::USubSat => {}
            }

            if size_ops.contains_key(instr_label) {
                if let Some(ovf_goal) = size_overflow_formula(*op, lt.clone(), rt.clone(), w) {
                    push_ob(&mut obs, "SizeOverflow", ovf_goal);
                }
            }

            Val::Bv(result)
        }
        Inst::ICmp {
            pred, ty, lhs, rhs, ..
        } => {
            let (lt, rt) = if *ty == Type::Ptr {
                let ptr_term = |op: &Operand| -> LlvmResult<Term> {
                    match op {
                        Operand::ConstNull | Operand::ConstInt(0) => Ok(Term::bv_lit(0, 64)),
                        Operand::ConstPtrInt(v) => Ok(Term::bv_lit((*v as u64) as u128, 64)),
                        Operand::Global(g) => {
                            if let Some(&gid) = global_objs.get(g) {
                                Ok(make_addr(gid.saturating_add(1), &Term::bv_lit(0, 64)))
                            } else {
                                Ok(Term::var(format!("global_{g}"), Sort::BitVec(64)))
                            }
                        }
                        Operand::GlobalOffset(g, off) => {
                            if let Some(&gid) = global_objs.get(g) {
                                Ok(make_addr(
                                    gid.saturating_add(1),
                                    &Term::bv_lit((*off as u64) as u128, 64),
                                ))
                            } else {
                                Ok(Term::var(format!("global_{g}_{off}"), Sort::BitVec(64)))
                            }
                        }
                        Operand::Local(n) => match ssa.get(n) {
                            Some(Val::Bv(t)) => Ok(t.clone()),
                            Some(Val::Ptr(pv)) => Ok(ptrval_to_addr(pv)),
                            _ => Err(LlvmError::Lowering {
                                msg: format!("unknown pointer operand '%{n}' in icmp"),
                            }),
                        },
                        _ => operand_to_term(op, 64, ssa),
                    }
                };
                (ptr_term(lhs)?, ptr_term(rhs)?)
            } else {
                let w = int_width(ty)?;
                (operand_to_term(lhs, w, ssa)?, operand_to_term(rhs, w, ssa)?)
            };
            let f = match pred {
                ICmpPred::Eq => Formula::eq(lt, rt),
                ICmpPred::Ne => Formula::negate(Formula::eq(lt, rt)),
                ICmpPred::Slt => Formula::BvSLt(Box::new(lt), Box::new(rt)),
                ICmpPred::Sle => Formula::BvSLe(Box::new(lt), Box::new(rt)),
                ICmpPred::Sgt => Formula::BvSGt(Box::new(lt), Box::new(rt)),
                ICmpPred::Sge => Formula::BvSGe(Box::new(lt), Box::new(rt)),
                ICmpPred::Ult => Formula::BvULt(Box::new(lt), Box::new(rt)),
                ICmpPred::Ule => Formula::BvULe(Box::new(lt), Box::new(rt)),
                ICmpPred::Ugt => Formula::BvUGt(Box::new(lt), Box::new(rt)),
                ICmpPred::Uge => Formula::BvUGe(Box::new(lt), Box::new(rt)),
            };
            Val::Bool(f)
        }
        Inst::Select { ty, cond, t, f, .. } => {
            let cf = operand_to_bool(cond, ssa)?;
            if *ty == Type::Ptr {
                let tp = operand_to_ptrval_or_sentinel(t, ssa, global_objs)?;
                let fp = operand_to_ptrval_or_sentinel(f, ssa, global_objs)?;
                Val::Ptr(PtrVal::Union {
                    cond: Box::new(cf),
                    true_ptr: Box::new(tp),
                    false_ptr: Box::new(fp),
                })
            } else {
                let w = int_width(ty)?;
                let tt = operand_to_term(t, w, ssa)?;
                let ft = operand_to_term(f, w, ssa)?;
                Val::Bv(Term::Ite(Box::new(cf), Box::new(tt), Box::new(ft)))
            }
        }
        Inst::MinMax {
            pred, ty, lhs, rhs, ..
        } => {
            let w = int_width(ty)?;
            let lt = operand_to_term(lhs, w, ssa)?;
            let rt = operand_to_term(rhs, w, ssa)?;
            let cond = match pred {
                ICmpPred::Eq => Formula::eq(lt.clone(), rt.clone()),
                ICmpPred::Ne => Formula::negate(Formula::eq(lt.clone(), rt.clone())),
                ICmpPred::Slt => Formula::BvSLt(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Sle => Formula::BvSLe(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Sgt => Formula::BvSGt(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Sge => Formula::BvSGe(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Ult => Formula::BvULt(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Ule => Formula::BvULe(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Ugt => Formula::BvUGt(Box::new(lt.clone()), Box::new(rt.clone())),
                ICmpPred::Uge => Formula::BvUGe(Box::new(lt.clone()), Box::new(rt.clone())),
            };
            Val::Bv(Term::Ite(Box::new(cond), Box::new(lt), Box::new(rt)))
        }
        Inst::Trunc { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw > fw {
                return Err(LlvmError::Lowering {
                    msg: "trunc to wider type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            if tw == 1 {
                Val::Bv(Term::Extract(0, 0, Box::new(vt)))
            } else {
                Val::Bv(Term::Extract(tw - 1, 0, Box::new(vt)))
            }
        }
        Inst::ZExt { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw < fw {
                return Err(LlvmError::Lowering {
                    msg: "zext to narrower type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            Val::Bv(Term::ZeroExtend(tw - fw, Box::new(vt)))
        }
        Inst::SExt { from, to, val, .. } => {
            let fw = int_width(from)?;
            let tw = int_width(to)?;
            if tw < fw {
                return Err(LlvmError::Lowering {
                    msg: "sext to narrower type".to_string(),
                });
            }
            let vt = operand_to_term(val, fw, ssa)?;
            Val::Bv(Term::SignExtend(tw - fw, Box::new(vt)))
        }
        Inst::Phi { .. }
        | Inst::Call { .. }
        | Inst::IndirectCall { .. }
        | Inst::Assume { .. }
        | Inst::Alloca { .. }
        | Inst::Load { .. }
        | Inst::Store { .. }
        | Inst::GetElementPtr { .. }
        | Inst::AtomicRmw { .. }
        | Inst::Fence { .. }
        | Inst::PtrToInt { .. }
        | Inst::IntToPtr { .. }
        | Inst::Freeze { .. }
        | Inst::ExtractValue { .. }
        | Inst::Unsupported { .. } => {
            // Phi, Call, memory ops and Assume are handled by the block-level
            // lowering; Unsupported is rejected before lowering.
            return Err(LlvmError::Lowering {
                msg: "unexpected instruction in lower_inst".to_string(),
            });
        }
        Inst::Ret { .. }
        | Inst::BrCond { .. }
        | Inst::BrUncond { .. }
        | Inst::Unreachable
        | Inst::Unwind => {
            return Err(LlvmError::Lowering {
                msg: "terminator in lower_inst".to_string(),
            });
        }
    };

    let _ = (); // path condition is attached by the caller.
    Ok(LoweredVal {
        val,
        obligations: obs,
    })
}

/// Coerces a bit-vector term `t` of width `from_w` to width `to_w`.
fn coerce_bv_width(t: &Term, from_w: u32, to_w: u32) -> Term {
    match from_w.cmp(&to_w) {
        std::cmp::Ordering::Equal => t.clone(),
        std::cmp::Ordering::Less => Term::ZeroExtend(to_w - from_w, Box::new(t.clone())),
        std::cmp::Ordering::Greater => Term::Extract(to_w - 1, 0, Box::new(t.clone())),
    }
}

/// Applies an explicit `free`/`kfree` transition across a pointer tree (`PtrVal`).
fn apply_ptr_free(
    pval: &PtrVal,
    emit_ctx: &RefcountEmitCtx<'_>,
    path_cond: &Formula,
    cur_mem: &mut GlobalMemState,
    obligations: &mut Vec<Obligation>,
) {
    match pval {
        PtrVal::Base { obj, .. } => {
            let cur_fr = cur_mem
                .freed
                .get(obj)
                .cloned()
                .unwrap_or_else(|| Term::bv_lit(0, 1));
            let cur_rc = cur_mem
                .refcounts
                .get(obj)
                .cloned()
                .unwrap_or_else(|| Term::bv_lit(1, 32));
            push_free_liveness_obligation(emit_ctx, &cur_fr, obligations);
            let new_fr = if *path_cond == Formula::True {
                Term::bv_lit(1, 1)
            } else {
                Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(Term::bv_lit(1, 1)),
                    Box::new(cur_fr),
                )
            };
            let new_rc = if *path_cond == Formula::True {
                Term::bv_lit(0, 32)
            } else {
                Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(Term::bv_lit(0, 32)),
                    Box::new(cur_rc),
                )
            };
            cur_mem.freed.insert(*obj, new_fr);
            cur_mem.refcounts.insert(*obj, new_rc);
            record_heap_free(&mut cur_mem.alloc_state, *obj, path_cond);
        }
        PtrVal::Union {
            cond,
            true_ptr,
            false_ptr,
        } => {
            let mut true_hyps = emit_ctx.hypotheses.to_vec();
            true_hyps.push((**cond).clone());
            let true_ctx = RefcountEmitCtx {
                hypotheses: &true_hyps,
                ..*emit_ctx
            };
            let true_cond = Formula::and(vec![path_cond.clone(), (**cond).clone()]);
            apply_ptr_free(true_ptr, &true_ctx, &true_cond, cur_mem, obligations);

            let not_c = Formula::negate((**cond).clone());
            let mut false_hyps = emit_ctx.hypotheses.to_vec();
            false_hyps.push(not_c.clone());
            let false_ctx = RefcountEmitCtx {
                hypotheses: &false_hyps,
                ..*emit_ctx
            };
            let false_cond = Formula::and(vec![path_cond.clone(), not_c.clone()]);
            apply_ptr_free(false_ptr, &false_ctx, &false_cond, cur_mem, obligations);
        }
        PtrVal::AliasedUnknown { .. } => {
            obligations.push(Obligation {
                label: obligation_label(
                    emit_ctx.func_name,
                    emit_ctx.block_name,
                    emit_ctx.instr_label,
                    "IndirectCallAliasUnknown",
                ),
                kind: "IndirectCallAliasUnknown".to_string(),
                hypotheses: emit_ctx.hypotheses.to_vec(),
                goal: Formula::False,
                dbg_id: emit_ctx.dbg_id,
                source_line: emit_ctx.source_line,
            });
        }
    }
}

/// Applies a reference-count operation across a pointer tree (`PtrVal`), returning `(new_rc, dropped_to_zero)`.
fn apply_ptr_refcount_op(
    pval: &PtrVal,
    action: RefcountCallKind,
    explicit_val: Option<&Term>,
    emit_ctx: &RefcountEmitCtx<'_>,
    path_cond: &Formula,
    cur_mem: &mut GlobalMemState,
    obligations: &mut Vec<Obligation>,
) -> (Term, Formula) {
    match pval {
        PtrVal::Base { obj, .. } => {
            let cur_rc = cur_mem
                .refcounts
                .get(obj)
                .cloned()
                .unwrap_or_else(|| Term::bv_lit(1, 32));
            let cur_fr = cur_mem
                .freed
                .get(obj)
                .cloned()
                .unwrap_or_else(|| Term::bv_lit(0, 1));

            let (target_rc, target_fr, hit_zero) = match action {
                RefcountCallKind::InitOne => {
                    (Term::bv_lit(1, 32), Term::bv_lit(0, 1), Formula::False)
                }
                RefcountCallKind::SetVal { .. } => {
                    let v = explicit_val.cloned().unwrap_or_else(|| Term::bv_lit(1, 32));
                    let is_zero = Formula::eq(v.clone(), Term::bv_lit(0, 32));
                    let f = Term::Ite(
                        Box::new(is_zero.clone()),
                        Box::new(Term::bv_lit(1, 1)),
                        Box::new(Term::bv_lit(0, 1)),
                    );
                    (v, f, is_zero)
                }
                RefcountCallKind::Inc => {
                    push_uaf_obligation(emit_ctx, &cur_rc, &cur_fr, obligations);
                    let inc = Term::BVAdd(Box::new(cur_rc.clone()), Box::new(Term::bv_lit(1, 32)));
                    (inc, cur_fr.clone(), Formula::False)
                }
                RefcountCallKind::DecAutoFree
                | RefcountCallKind::DecAndTest
                | RefcountCallKind::DecReturnRemaining
                | RefcountCallKind::DecVoid => {
                    push_refcount_underflow_obligation(emit_ctx, &cur_rc, &cur_fr, obligations);
                    let dec = Term::BVSub(Box::new(cur_rc.clone()), Box::new(Term::bv_lit(1, 32)));
                    let is_zero = Formula::eq(dec.clone(), Term::bv_lit(0, 32));
                    let next_fr = if action == RefcountCallKind::DecAutoFree {
                        let drop_cond = Formula::and(vec![path_cond.clone(), is_zero.clone()]);
                        record_heap_free(&mut cur_mem.alloc_state, *obj, &drop_cond);
                        Term::Ite(
                            Box::new(is_zero.clone()),
                            Box::new(Term::bv_lit(1, 1)),
                            Box::new(cur_fr.clone()),
                        )
                    } else {
                        cur_fr.clone()
                    };
                    (dec, next_fr, is_zero)
                }
            };

            let final_rc = if *path_cond == Formula::True {
                target_rc.clone()
            } else {
                Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(target_rc.clone()),
                    Box::new(cur_rc),
                )
            };
            let final_fr = if *path_cond == Formula::True {
                target_fr
            } else {
                Term::Ite(
                    Box::new(path_cond.clone()),
                    Box::new(target_fr),
                    Box::new(cur_fr),
                )
            };
            cur_mem.refcounts.insert(*obj, final_rc);
            cur_mem.freed.insert(*obj, final_fr);
            (target_rc, hit_zero)
        }
        PtrVal::Union {
            cond,
            true_ptr,
            false_ptr,
        } => {
            let mut true_hyps = emit_ctx.hypotheses.to_vec();
            true_hyps.push((**cond).clone());
            let true_ctx = RefcountEmitCtx {
                hypotheses: &true_hyps,
                ..*emit_ctx
            };
            let true_cond = Formula::and(vec![path_cond.clone(), (**cond).clone()]);
            let (t_rc, t_zero) = apply_ptr_refcount_op(
                true_ptr,
                action,
                explicit_val,
                &true_ctx,
                &true_cond,
                cur_mem,
                obligations,
            );

            let not_c = Formula::negate((**cond).clone());
            let mut false_hyps = emit_ctx.hypotheses.to_vec();
            false_hyps.push(not_c.clone());
            let false_ctx = RefcountEmitCtx {
                hypotheses: &false_hyps,
                ..*emit_ctx
            };
            let false_cond = Formula::and(vec![path_cond.clone(), not_c.clone()]);
            let (f_rc, f_zero) = apply_ptr_refcount_op(
                false_ptr,
                action,
                explicit_val,
                &false_ctx,
                &false_cond,
                cur_mem,
                obligations,
            );

            let rc_join = Term::Ite(cond.clone(), Box::new(t_rc), Box::new(f_rc));
            let zero_join = Formula::or(vec![
                Formula::and(vec![(**cond).clone(), t_zero]),
                Formula::and(vec![not_c, f_zero]),
            ]);
            (rc_join, zero_join)
        }
        PtrVal::AliasedUnknown { tag } => {
            obligations.push(Obligation {
                label: obligation_label(
                    emit_ctx.func_name,
                    emit_ctx.block_name,
                    emit_ctx.instr_label,
                    "IndirectCallAliasUnknown",
                ),
                kind: "IndirectCallAliasUnknown".to_string(),
                hypotheses: emit_ctx.hypotheses.to_vec(),
                goal: Formula::False,
                dbg_id: emit_ctx.dbg_id,
                source_line: emit_ctx.source_line,
            });
            let rc_sym = Term::var(format!("{tag}.rc"), Sort::BitVec(32));
            let is_z = Formula::eq(rc_sym.clone(), Term::bv_lit(0, 32));
            (rc_sym, is_z)
        }
    }
}

/// Collects `BinOp` instructions (`Add`/`Sub`/`Mul` with `nsw`/`nuw`, or shifts) whose ONLY uses
/// are as data lanes (`t` or `f`) of `Inst::Select`, enabling speculative `-O2` poison tracking.
pub(crate) fn collect_select_guarded_binops(func: &Function) -> HashSet<String> {
    let mut total_uses: HashMap<String, usize> = HashMap::new();
    let mut select_data_uses: HashMap<String, usize> = HashMap::new();
    let mut bump = |op: &Operand, is_select_lane: bool| {
        if let Operand::Local(n) = op {
            *total_uses.entry(n.clone()).or_insert(0) += 1;
            if is_select_lane {
                *select_data_uses.entry(n.clone()).or_insert(0) += 1;
            }
        }
    };
    for blk in &func.blocks {
        for inst in &blk.insts {
            match inst {
                Inst::BinOp { lhs, rhs, .. }
                | Inst::ICmp { lhs, rhs, .. }
                | Inst::MinMax { lhs, rhs, .. } => {
                    bump(lhs, false);
                    bump(rhs, false);
                }
                Inst::Select { cond, t, f, .. } => {
                    bump(cond, false);
                    bump(t, true);
                    bump(f, true);
                }
                Inst::Trunc { val, .. }
                | Inst::ZExt { val, .. }
                | Inst::SExt { val, .. }
                | Inst::PtrToInt { val, .. }
                | Inst::IntToPtr { val, .. }
                | Inst::Freeze { val, .. } => bump(val, false),
                Inst::Load { ptr, .. } => bump(ptr, false),
                Inst::Store { val, ptr, .. } => {
                    bump(val, false);
                    bump(ptr, false);
                }
                Inst::GetElementPtr { base, indices, .. } => {
                    bump(base, false);
                    for (idx, _) in indices {
                        bump(idx, false);
                    }
                }
                Inst::Phi { incoming, .. } => {
                    for (val, _) in incoming {
                        bump(val, false);
                    }
                }
                Inst::AtomicRmw { ptr, val, .. } => {
                    bump(ptr, false);
                    bump(val, false);
                }
                Inst::ExtractValue { agg, .. } => bump(agg, false),
                Inst::Call { args, .. } => {
                    for (a, _) in args {
                        bump(a, false);
                    }
                }
                Inst::IndirectCall { callee, args, .. } => {
                    bump(callee, false);
                    for (a, _) in args {
                        bump(a, false);
                    }
                }
                Inst::BrCond { cond, .. } | Inst::Assume { cond } => bump(cond, false),
                Inst::Ret {
                    value: Some((v, _)),
                } => bump(v, false),
                _ => {}
            }
        }
    }
    let mut guarded = HashSet::new();
    for blk in &func.blocks {
        for inst in &blk.insts {
            if let Inst::BinOp {
                op,
                nsw,
                nuw,
                result,
                ..
            } = inst
            {
                let has_poison_check = (*nsw || *nuw)
                    && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul)
                    || matches!(op, BinOp::Shl | BinOp::LShr | BinOp::AShr);
                if has_poison_check {
                    let tot = total_uses.get(result).copied().unwrap_or(0);
                    let sel = select_data_uses.get(result).copied().unwrap_or(0);
                    if tot > 0 && tot == sel {
                        guarded.insert(result.clone());
                    }
                }
            }
        }
    }
    guarded
}

/// Pure bitvector lowering for side-effect-free LLVM integer intrinsics (`abs`, `bswap`,
/// `ctpop`, `ctlz`, `cttz`, `bitreverse`, `expect`).
pub(crate) fn eval_pure_bv_intrinsic(
    callee: &str,
    arg0: Term,
    w: u32,
    flag_is_true: Option<bool>,
) -> Option<(Term, Option<(&'static str, Formula)>)> {
    if callee.starts_with("llvm.expect.i") {
        return Some((arg0, None));
    }
    if callee.starts_with("llvm.abs.i") {
        let neg = Term::BVNeg(Box::new(arg0.clone()));
        let cond = Formula::BvSLt(Box::new(arg0.clone()), Box::new(Term::bv_lit(0, w)));
        let res = Term::Ite(Box::new(cond), Box::new(neg), Box::new(arg0.clone()));
        let ob = if flag_is_true == Some(true) {
            Some(("NegMin", probare_ir::c_neg(arg0, w)))
        } else {
            None
        };
        return Some((res, ob));
    }
    if callee.starts_with("llvm.bswap.i") && w % 8 == 0 && (16..=64).contains(&w) {
        let nbytes = w / 8;
        let mut bytes: Vec<Term> = (0..nbytes)
            .map(|i| Term::Extract((i + 1) * 8 - 1, i * 8, Box::new(arg0.clone())))
            .collect();
        let mut acc = bytes.remove(0);
        for b in bytes {
            acc = Term::BVConcat(Box::new(acc), Box::new(b));
        }
        return Some((acc, None));
    }
    if callee.starts_with("llvm.bitreverse.i") && (1..=64).contains(&w) {
        let mut acc = Term::Extract(0, 0, Box::new(arg0.clone()));
        for i in 1..w {
            let bit = Term::Extract(i, i, Box::new(arg0.clone()));
            acc = Term::BVConcat(Box::new(acc), Box::new(bit));
        }
        return Some((acc, None));
    }
    if callee.starts_with("llvm.ctpop.i") && (1..=64).contains(&w) {
        if w == 1 {
            return Some((arg0, None));
        }
        let mut sum =
            Term::ZeroExtend(w - 1, Box::new(Term::Extract(0, 0, Box::new(arg0.clone()))));
        for i in 1..w {
            let ext =
                Term::ZeroExtend(w - 1, Box::new(Term::Extract(i, i, Box::new(arg0.clone()))));
            sum = Term::BVAdd(Box::new(sum), Box::new(ext));
        }
        return Some((sum, None));
    }
    if (callee.starts_with("llvm.ctlz.i") || callee.starts_with("llvm.cttz.i"))
        && (1..=64).contains(&w)
    {
        let is_cttz = callee.starts_with("llvm.cttz.i");
        let mut res = Term::bv_lit(u128::from(w), w);
        for count in (0..w).rev() {
            let bit_idx = if is_cttz { count } else { w - 1 - count };
            let bit = Term::Extract(bit_idx, bit_idx, Box::new(arg0.clone()));
            let is_one = Formula::eq(bit, Term::bv_lit(1, 1));
            res = Term::Ite(
                Box::new(is_one),
                Box::new(Term::bv_lit(u128::from(count), w)),
                Box::new(res),
            );
        }
        let ob = if flag_is_true == Some(true) {
            Some((
                "ZeroPoison",
                Formula::negate(Formula::eq(arg0, Term::bv_lit(0, w))),
            ))
        } else {
            None
        };
        return Some((res, ob));
    }
    None
}

pub(crate) fn eval_const_i1_flag(op: &Operand) -> Option<bool> {
    match op {
        Operand::ConstBool(b) => Some(*b),
        Operand::ConstInt(v) => Some(*v != 0),
        _ => None,
    }
}

/// Lowers a single function's body into obligations (excluding calls, which are
/// inlined by the caller of this function).
fn lower_body(
    func: &Function,
    module: &Module,
    stack: &mut Vec<String>,
    mem: &mut MemCtx,
    summaries_opt: Option<&HashMap<String, crate::summary::FunctionSummary>>,
    assumptions: &FunctionAssumptions,
) -> LlvmResult<(Vec<Obligation>, Option<Term>)> {
    if stack.contains(&func.name) {
        return Err(LlvmError::Unsupported {
            construct: "recursion".to_string(),
            line: 0,
        });
    }
    stack.push(func.name.clone());

    // Unsupported return type check.
    if !func.ret_ty.is_supported() {
        stack.pop();
        return Err(LlvmError::Unsupported {
            construct: func.ret_ty.unsupported_name(),
            line: 0,
        });
    }

    // Reject any unsupported instruction up front, before CFG construction
    // (which requires well-formed terminators).
    for block in &func.blocks {
        for inst in &block.insts {
            if let Inst::Unsupported { opcode } = inst {
                stack.pop();
                return Err(LlvmError::Unsupported {
                    construct: opcode.clone(),
                    line: 0,
                });
            }
        }
    }

    let cfg = build_cfg(func)?;
    let entry = func
        .blocks
        .first()
        .map(|b| b.name.clone())
        .ok_or_else(|| LlvmError::Lowering {
            msg: format!("function '{}' has no blocks", func.name),
        })?;
    let order = topo_order(&cfg, &entry)?;

    // Register module-level globals up front; only materialize constant initializers referenced by `func`.
    let mut ref_globals: HashSet<&str> = HashSet::new();
    fn note_op<'a>(set: &mut HashSet<&'a str>, op: &'a Operand) {
        match op {
            Operand::Global(g) => {
                set.insert(g.as_str());
            }
            Operand::GlobalOffset(base, _) => {
                set.insert(base.as_str());
            }
            _ => {}
        }
    }
    for blk in &func.blocks {
        for inst in &blk.insts {
            match inst {
                Inst::Load { ptr, .. } => note_op(&mut ref_globals, ptr),
                Inst::Store { val, ptr, .. } | Inst::AtomicRmw { val, ptr, .. } => {
                    note_op(&mut ref_globals, val);
                    note_op(&mut ref_globals, ptr);
                }
                Inst::GetElementPtr { base, indices, .. } => {
                    note_op(&mut ref_globals, base);
                    for (i, _) in indices {
                        note_op(&mut ref_globals, i);
                    }
                }
                Inst::Call { args, .. } => {
                    for (a, _) in args {
                        note_op(&mut ref_globals, a);
                    }
                }
                Inst::IndirectCall { callee, args, .. } => {
                    note_op(&mut ref_globals, callee);
                    for (a, _) in args {
                        note_op(&mut ref_globals, a);
                    }
                }
                Inst::BinOp { lhs, rhs, .. }
                | Inst::ICmp { lhs, rhs, .. }
                | Inst::MinMax { lhs, rhs, .. } => {
                    note_op(&mut ref_globals, lhs);
                    note_op(&mut ref_globals, rhs);
                }
                Inst::Select { cond, t, f, .. } => {
                    note_op(&mut ref_globals, cond);
                    note_op(&mut ref_globals, t);
                    note_op(&mut ref_globals, f);
                }
                Inst::Phi { incoming, .. } => {
                    for (v, _) in incoming {
                        note_op(&mut ref_globals, v);
                    }
                }
                Inst::Ret {
                    value: Some((v, _)),
                } => note_op(&mut ref_globals, v),
                _ => {}
            }
        }
    }
    for (gname, gty) in &module.globals {
        if !ref_globals.contains(gname.as_str()) {
            continue;
        }
        if !mem.global_objs.contains_key(gname) {
            if let Ok(gsz) = type_size(gty, module) {
                let gid = mem.fresh_global_object(gsz);
                mem.global_objs.insert(gname.clone(), gid);
                if let Some(bytes) = module.const_globals.get(gname) {
                    for (bi, &bval) in bytes.iter().enumerate() {
                        let off = Term::bv_lit(bi as u128, 64);
                        let byte_t = Term::bv_lit(u128::from(bval), 8);
                        mem.initial_mem.mem =
                            store_bytes(&mem.initial_mem.mem, gid, &off, &byte_t, 1, 8);
                        mem.initial_mem.written =
                            store_written(&mem.initial_mem.written, gid, &off, 1);
                    }
                }
            }
        }
    }

    let select_guarded = collect_select_guarded_binops(func);
    type DeferredPoisonMap = HashMap<String, Vec<(String, Formula, Option<u64>, Option<u32>)>>;
    let mut deferred_poison: DeferredPoisonMap = HashMap::new();

    let spawned_min_sizes = crate::concurrency::infer_spawned_param_min_sizes(module);
    let (size_ops, size_vars) = analyze_size_flow(func);

    // Qualify parameter names to avoid capture across inlined functions.
    let mut ssa: HashMap<String, Val> = HashMap::new();
    let mut params: Vec<ParamInfo> = Vec::new();
    let mut tracked_objs: HashSet<u64> = HashSet::new();
    let mut entry_rc_bounds: Vec<Formula> = Vec::new();

    for (pidx, (pname, pty)) in func.params.iter().enumerate() {
        if !pty.is_supported() {
            stack.pop();
            return Err(LlvmError::Unsupported {
                construct: pty.unsupported_name(),
                line: 0,
            });
        }
        if matches!(pty, Type::Ptr) {
            if is_ptr_param_dereferenced(func, pname) {
                let sz_name = format!("{}.{}.size", func.name, pname);
                let sz_term = Term::var(sz_name.clone(), Sort::BitVec(64));
                let obj_id = mem.fresh_param_object(sz_term.clone());
                ssa.insert(
                    pname.clone(),
                    Val::Ptr(PtrVal::Base {
                        obj: obj_id,
                        off: Term::bv_lit(0, 64),
                    }),
                );
                params.push(ParamInfo {
                    name: sz_name,
                    sort: Sort::BitVec(64),
                });
                if let Some(&min_sz) = spawned_min_sizes.get(&(func.name.clone(), pidx)) {
                    entry_rc_bounds.push(Formula::BvUGe(
                        Box::new(sz_term.clone()),
                        Box::new(Term::bv_lit(min_sz as u128, 64)),
                    ));
                }
                entry_rc_bounds.extend(ptr_size_assumption_formulas(
                    &sz_term,
                    pname,
                    pidx,
                    assumptions,
                ));
                if is_root_ptr_lifecycle_tracked(func, pname) {
                    tracked_objs.insert(obj_id);
                    let rc_name = format!("{}.{}.refcount", func.name, pname);
                    let rc_term = Term::var(rc_name.clone(), Sort::BitVec(32));
                    params.push(ParamInfo {
                        name: rc_name,
                        sort: Sort::BitVec(32),
                    });
                    entry_rc_bounds.push(Formula::BvUGe(
                        Box::new(rc_term.clone()),
                        Box::new(Term::bv_lit(1, 32)),
                    ));
                    entry_rc_bounds.push(Formula::BvULe(
                        Box::new(rc_term.clone()),
                        Box::new(Term::bv_lit(0x7fff_ffff, 32)),
                    ));
                    mem.initial_mem.refcounts.insert(obj_id, rc_term);
                    mem.initial_mem.freed.insert(obj_id, Term::bv_lit(0, 1));
                }
            } else {
                let qname = format!("{}.{}", func.name, pname);
                let sym_t = Term::var(qname.clone(), Sort::BitVec(64));
                entry_rc_bounds.extend(int_assumption_formulas(
                    &sym_t,
                    64,
                    pname,
                    pidx,
                    assumptions,
                ));
                ssa.insert(pname.clone(), Val::Bv(sym_t));
                params.push(ParamInfo {
                    name: qname,
                    sort: Sort::BitVec(64),
                });
            }
            continue;
        }
        let w = int_width(pty)?;
        let qname = format!("{}.{}", func.name, pname);
        let p_term = Term::var(qname.clone(), Sort::BitVec(w));
        entry_rc_bounds.extend(int_assumption_formulas(
            &p_term,
            w,
            pname,
            pidx,
            assumptions,
        ));
        if size_vars.contains(pname) && !is_size_like_name(pname) {
            if let Some(cf) = cap_symbolic_size_formula(&p_term, w, assumptions.max_size) {
                entry_rc_bounds.push(cf);
            }
        }
        ssa.insert(pname.clone(), Val::Bv(p_term));
        params.push(ParamInfo {
            name: qname,
            sort: Sort::BitVec(w),
        });
    }

    // Map block name -> index into func.blocks for direct access.
    let block_map: HashMap<String, &Block> =
        func.blocks.iter().map(|b| (b.name.clone(), b)).collect();

    // Path conditions and edge conditions.
    let mut edge_cond: HashMap<(String, String), Formula> = HashMap::new();

    let mut obligations: Vec<Obligation> = Vec::new();
    let mut return_value: Option<Term> = None;
    let mut return_set = false;

    // Pre-scan allocas (T8) and heap allocations (Stage 1): assign each a fresh object up front
    // so every block sees a uniform object set for memory and liveness merging at CFG joins.
    let mut alloca_obj: HashMap<String, u64> = HashMap::new();
    let mut alloc_calls: HashMap<String, (u64, AllocSpec)> = HashMap::new();
    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                Inst::Alloca { ty, result } => {
                    let size = type_size(ty, module)?;
                    let id = mem.fresh_object(size, &func.name);
                    alloca_obj.insert(result.clone(), id);
                    if is_root_ptr_lifecycle_tracked(func, result) {
                        tracked_objs.insert(id);
                        mem.initial_mem.refcounts.insert(id, Term::bv_lit(1, 32));
                        mem.initial_mem.freed.insert(id, Term::bv_lit(0, 1));
                    }
                }
                Inst::Call {
                    ret_ty: Type::Ptr,
                    callee,
                    args,
                    result: Some(res),
                } => {
                    if let Some(spec) = classify_alloc_call(callee) {
                        let id = match (spec.size_arg, spec.count_arg) {
                            (Some(sidx), Some(cidx)) => match (args.get(cidx), args.get(sidx)) {
                                (
                                    Some((Operand::ConstInt(cnt), _)),
                                    Some((Operand::ConstInt(sz), _)),
                                ) if *cnt >= 0 && *sz >= 0 => {
                                    let total = (*cnt as u64).saturating_mul(*sz as u64);
                                    mem.fresh_object(total, &func.name)
                                }
                                _ => {
                                    let sym = Term::var(
                                        format!("{}.{}.alloc_size", func.name, res),
                                        Sort::BitVec(64),
                                    );
                                    mem.fresh_symbolic_alloc_object(sym)
                                }
                            },
                            (Some(sidx), None) => match args.get(sidx) {
                                Some((Operand::ConstInt(sz), _)) if *sz >= 0 => {
                                    mem.fresh_object(*sz as u64, &func.name)
                                }
                                _ => {
                                    let sym = Term::var(
                                        format!("{}.{}.alloc_size", func.name, res),
                                        Sort::BitVec(64),
                                    );
                                    mem.fresh_symbolic_alloc_object(sym)
                                }
                            },
                            (None, _) => {
                                let inferred = infer_slab_object_size(func, module, res);
                                mem.fresh_object(inferred, &func.name)
                            }
                        };
                        tracked_objs.insert(id);
                        mem.initial_mem.refcounts.insert(id, Term::bv_lit(1, 32));
                        mem.initial_mem.freed.insert(id, Term::bv_lit(0, 1));
                        alloc_calls.insert(res.clone(), (id, spec));
                    }
                }
                _ => {}
            }
        }
    }

    let mut refcount_field_ptrs: HashSet<String> = HashSet::new();
    let mut gep_ptrs: HashSet<String> = HashSet::new();
    let mut ptr_prov: HashMap<String, PtrVal> = HashMap::new();
    let mut zero_init_objs: HashSet<u64> = HashSet::new();
    let mut ssa_taint: HashMap<String, (Term, probare_ir::TaintSource)> = HashMap::new();
    let mut cap_auth_formulas: Vec<Formula> = Vec::new();
    let has_taint_sink = func.blocks.iter().any(|b| {
        b.insts.iter().any(|inst| {
            matches!(inst, Inst::Call { callee, .. } if crate::taint_diff::classify_taint_sink_arg(callee).is_some())
        })
    });
    let mut binop_step_dir: HashMap<String, i32> = HashMap::new();

    // Primitive 1: Classify memory objects into PRIVATE vs SHARED (DMA / User / MMIO / Volatile).
    let mut root_objs_u32: HashMap<String, u32> = HashMap::new();
    for (pname, _) in &func.params {
        if let Some(Val::Ptr(PtrVal::Base { obj, .. })) = ssa.get(pname) {
            root_objs_u32.insert(pname.clone(), *obj as u32);
        }
    }
    for (aname, &oid) in &alloca_obj {
        root_objs_u32.insert(aname.clone(), oid as u32);
    }
    for (cname, &(oid, _)) in &alloc_calls {
        root_objs_u32.insert(cname.clone(), oid as u32);
    }
    let global_objs_u32: HashMap<String, u32> = mem
        .global_objs
        .iter()
        .map(|(k, &v)| (k.clone(), v as u32))
        .collect();
    let mut all_obj_ids_u32: Vec<u32> = mem
        .objects
        .keys()
        .copied()
        .filter(|&id| id < (1u64 << 30))
        .map(|id| id as u32)
        .collect();
    all_obj_ids_u32.sort_unstable();
    let shared_map: SharedRegionMap =
        classify_function_regions(func, &root_objs_u32, &global_objs_u32, &all_obj_ids_u32);
    type LockedReadCache = HashMap<(u64, u64, u32), Term>;
    let mut shared_load_counter: u64 = 0;
    let mut shared_load_params: Vec<ParamInfo> = Vec::new();
    let mut block_lock_out: HashMap<String, (bool, LockedReadCache)> = HashMap::new();

    let type_graph = crate::type_graph::build_type_graph(module);
    let mut untracked_slab_objs: HashSet<u64> = HashSet::new();
    for block in &func.blocks {
        for inst in &block.insts {
            if let Inst::Alloca {
                ty: Type::Other(sname),
                result,
            } = inst
            {
                if let (Some(&oid), Some(tid)) =
                    (alloca_obj.get(result), type_graph.resolve_struct_id(sname))
                {
                    mem.initial_mem.type_id_array = Term::Store(
                        Box::new(mem.initial_mem.type_id_array.clone()),
                        Box::new(Term::bv_lit(oid as u128, 32)),
                        Box::new(Term::bv_lit(u128::from(tid), 32)),
                    );
                }
            }
        }
    }

    // Current memory state threaded through the CFG; per-block output for joins.
    let mut cur_mem: GlobalMemState = mem.initial_mem.clone();
    let mut block_mem: HashMap<String, GlobalMemState> = HashMap::new();
    // Objects reachable outside the local stack frame (params, globals, heap, escaped allocas).
    let mut escaped_objs: BTreeSet<u64> = mem
        .objects
        .iter()
        .filter(|(_, m)| m.is_param || m.is_global)
        .map(|(&id, _)| id)
        .collect();
    for &(oid, _) in alloc_calls.values() {
        escaped_objs.insert(oid);
    }

    for bname in &order {
        let block: &Block = block_map
            .get(bname)
            .copied()
            .ok_or_else(|| LlvmError::Lowering {
                msg: format!("missing block '{bname}'"),
            })?;

        // Entry PC: true for entry, else disjunction of incoming edges.
        let entry_pc = if bname == &entry {
            Formula::True
        } else {
            let preds = cfg.preds.get(bname).cloned().unwrap_or_default();
            let mut disjuncts = Vec::new();
            for p in &preds {
                if let Some(ec) = edge_cond.get(&(p.clone(), bname.clone())) {
                    disjuncts.push(ec.clone());
                }
            }
            if disjuncts.is_empty() {
                return Err(LlvmError::Lowering {
                    msg: format!("block '{bname}' has no incoming edges (unreachable?)"),
                });
            }
            Formula::or(disjuncts)
        };
        // Running path condition within the block (entry PC + assumes so far).
        let mut running_pc: Vec<Formula> = vec![entry_pc.clone()];
        if bname == &entry {
            running_pc.extend(entry_rc_bounds.iter().cloned());
            for pre_str in &func.preconditions {
                if let Some(pre_formula) =
                    parse_precondition_contract(pre_str, &func.name, &func.params, &ssa)
                {
                    running_pc.push(pre_formula);
                }
            }
        }

        // Entry memory: the initial state for the entry block, otherwise the
        // merge of predecessors' output memory via ite over edge conditions
        // (O(K) monolithic SMT array join + per-tracked-object refcount/freed join).
        if bname != &entry {
            let preds = cfg.preds.get(bname).cloned().unwrap_or_default();
            let mut mem_term: Option<Term> = None;
            let mut wr_term: Option<Term> = None;
            let mut tid_term: Option<Term> = None;
            let mut fsig_term: Option<Term> = None;
            let mut taint_term: Option<Term> = None;
            let mut rc_joined: BTreeMap<u64, Term> = BTreeMap::new();
            let mut fr_joined: BTreeMap<u64, Term> = BTreeMap::new();
            let mut alloc_joined: Option<AllocatorState> = None;
            let mut ptr_slots_joined: BTreeMap<(u64, u64), PtrVal> = BTreeMap::new();
            let mut aliased_joined: BTreeSet<u64> = BTreeSet::new();
            let mut bulk_keys: BTreeSet<u64> = BTreeSet::new();
            for p in &preds {
                let ec = edge_cond
                    .get(&(p.clone(), bname.clone()))
                    .cloned()
                    .unwrap_or(Formula::False);
                let pred_mem = block_mem
                    .get(p)
                    .cloned()
                    .unwrap_or_else(|| mem.initial_mem.clone());
                aliased_joined.extend(pred_mem.aliased_objs.iter().copied());
                bulk_keys.extend(pred_mem.bulk_init.keys().copied());
                alloc_joined = Some(match alloc_joined {
                    None => pred_mem.alloc_state.clone(),
                    Some(rest) => AllocatorState::join(&ec, &pred_mem.alloc_state, &rest),
                });
                for (&slot_k, slot_pv) in &pred_mem.ptr_slots {
                    let merged_pv = match ptr_slots_joined.remove(&slot_k) {
                        None => slot_pv.clone(),
                        Some(rest) if rest == *slot_pv => rest,
                        Some(rest) => PtrVal::Union {
                            cond: Box::new(ec.clone()),
                            true_ptr: Box::new(slot_pv.clone()),
                            false_ptr: Box::new(rest),
                        },
                    };
                    ptr_slots_joined.insert(slot_k, merged_pv);
                }
                mem_term = Some(match mem_term {
                    None => pred_mem.mem,
                    Some(rest) => {
                        if pred_mem.mem == rest {
                            rest
                        } else {
                            Term::Ite(Box::new(ec.clone()), Box::new(pred_mem.mem), Box::new(rest))
                        }
                    }
                });
                wr_term = Some(match wr_term {
                    None => pred_mem.written,
                    Some(rest) => {
                        if pred_mem.written == rest {
                            rest
                        } else {
                            Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_mem.written),
                                Box::new(rest),
                            )
                        }
                    }
                });
                tid_term = Some(match tid_term {
                    None => pred_mem.type_id_array,
                    Some(rest) => {
                        if pred_mem.type_id_array == rest {
                            rest
                        } else {
                            Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_mem.type_id_array),
                                Box::new(rest),
                            )
                        }
                    }
                });
                fsig_term = Some(match fsig_term {
                    None => pred_mem.fn_sig_array,
                    Some(rest) => {
                        if pred_mem.fn_sig_array == rest {
                            rest
                        } else {
                            Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_mem.fn_sig_array),
                                Box::new(rest),
                            )
                        }
                    }
                });
                taint_term = Some(match taint_term {
                    None => pred_mem.taint_mem,
                    Some(rest) => {
                        if pred_mem.taint_mem == rest {
                            rest
                        } else {
                            Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_mem.taint_mem),
                                Box::new(rest),
                            )
                        }
                    }
                });
                for &oid in &tracked_objs {
                    let prc = pred_mem
                        .refcounts
                        .get(&oid)
                        .cloned()
                        .unwrap_or_else(|| Term::bv_lit(1, 32));
                    let next_rc = match rc_joined.remove(&oid) {
                        None => prc,
                        Some(rest) => {
                            if prc == rest {
                                rest
                            } else {
                                Term::Ite(Box::new(ec.clone()), Box::new(prc), Box::new(rest))
                            }
                        }
                    };
                    rc_joined.insert(oid, next_rc);

                    let pfr = pred_mem
                        .freed
                        .get(&oid)
                        .cloned()
                        .unwrap_or_else(|| Term::bv_lit(0, 1));
                    let next_fr = match fr_joined.remove(&oid) {
                        None => pfr,
                        Some(rest) => {
                            if pfr == rest {
                                rest
                            } else {
                                Term::Ite(Box::new(ec.clone()), Box::new(pfr), Box::new(rest))
                            }
                        }
                    };
                    fr_joined.insert(oid, next_fr);
                }
            }
            let mut bulk_joined: BTreeMap<u64, Formula> = BTreeMap::new();
            for oid in bulk_keys {
                let all_true = !preds.is_empty()
                    && preds.iter().all(|p| {
                        block_mem
                            .get(p)
                            .and_then(|pm| pm.bulk_init.get(&oid))
                            .is_some_and(|f| *f == Formula::True)
                    });
                if all_true {
                    bulk_joined.insert(oid, Formula::True);
                } else {
                    let mut disj = Vec::new();
                    for p in &preds {
                        let ec = edge_cond
                            .get(&(p.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        if let Some(pf) = block_mem.get(p).and_then(|pm| pm.bulk_init.get(&oid)) {
                            if *pf != Formula::False {
                                disj.push(Formula::and(vec![ec, pf.clone()]));
                            }
                        }
                    }
                    if !disj.is_empty() {
                        bulk_joined.insert(oid, Formula::or(disj));
                    }
                }
            }
            cur_mem = GlobalMemState {
                mem: mem_term.unwrap_or_else(|| mem.initial_mem.mem.clone()),
                written: wr_term.unwrap_or_else(|| mem.initial_mem.written.clone()),
                refcounts: rc_joined,
                freed: fr_joined,
                alloc_state: alloc_joined.unwrap_or_else(|| mem.initial_mem.alloc_state.clone()),
                ptr_slots: ptr_slots_joined,
                type_id_array: tid_term.unwrap_or_else(|| mem.initial_mem.type_id_array.clone()),
                fn_sig_array: fsig_term.unwrap_or_else(|| mem.initial_mem.fn_sig_array.clone()),
                taint_mem: taint_term.unwrap_or_else(|| mem.initial_mem.taint_mem.clone()),
                aliased_objs: aliased_joined,
                bulk_init: bulk_joined,
            };
        }

        let (mut spinlock_held, mut locked_shared_reads): (bool, HashMap<(u64, u64, u32), Term>) =
            if bname == &entry {
                (false, HashMap::new())
            } else {
                let preds = cfg.preds.get(bname).cloned().unwrap_or_default();
                let all_locked = !preds.is_empty()
                    && preds
                        .iter()
                        .all(|p| block_lock_out.get(p).map(|(lh, _)| *lh).unwrap_or(false));
                if all_locked {
                    let mut common: Option<HashMap<(u64, u64, u32), Term>> = None;
                    for p in &preds {
                        if let Some((_, m)) = block_lock_out.get(p) {
                            common = Some(match common {
                                None => m.clone(),
                                Some(mut c) => {
                                    c.retain(|k, v| m.get(k) == Some(v));
                                    c
                                }
                            });
                        }
                    }
                    (true, common.unwrap_or_default())
                } else {
                    (false, HashMap::new())
                }
            };

        // Phi nodes first: build nested ite over incoming-edge conditions.
        for inst in &block.insts {
            if let Inst::Phi {
                ty,
                incoming,
                result,
            } = inst
            {
                if *ty == Type::Ptr {
                    let mut pval: Option<PtrVal> = None;
                    for (val, from_block) in incoming.iter().rev() {
                        let ec = edge_cond
                            .get(&(from_block.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        let pv = operand_to_ptrval_or_sentinel(val, &ssa, &mem.global_objs)?;
                        pval = Some(match pval {
                            None => pv,
                            Some(rest) => PtrVal::Union {
                                cond: Box::new(ec),
                                true_ptr: Box::new(pv),
                                false_ptr: Box::new(rest),
                            },
                        });
                    }
                    let p = pval.ok_or_else(|| LlvmError::Lowering {
                        msg: "phi with no incoming".to_string(),
                    })?;
                    ssa.insert(result.clone(), Val::Ptr(p));
                } else {
                    let w = int_width(ty)?;
                    // Build ite right-to-left: ite(edge1, v1, ite(edge2, v2, ...)).
                    let mut term: Option<Term> = None;
                    for (val, from_block) in incoming.iter().rev() {
                        let ec = edge_cond
                            .get(&(from_block.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        let vt = operand_to_term(val, w, &ssa)?;
                        term = Some(match term {
                            None => vt,
                            Some(rest) => Term::Ite(Box::new(ec), Box::new(vt), Box::new(rest)),
                        });
                    }
                    let t = term.ok_or_else(|| LlvmError::Lowering {
                        msg: "phi with no incoming".to_string(),
                    })?;
                    ssa.insert(result.clone(), Val::Bv(t));
                }
            }
        }

        // Process instructions in order.
        for inst in &block.insts {
            match inst {
                Inst::Phi { .. } => continue,
                Inst::Assume { cond } => {
                    let cf = operand_to_bool(cond, &ssa)?;
                    running_pc.push(cf);
                }
                Inst::IndirectCall {
                    ret_ty,
                    callee: _,
                    args,
                    result,
                } => {
                    // Sound over-approximation (CBMC/KLEE model):
                    // 1. Any pointer passed as an argument escapes and could be mutated/aliased.
                    for (arg_op, arg_ty) in args {
                        if *arg_ty == Type::Ptr {
                            if let Ok(pv) = operand_to_ptrval(arg_op, &ssa, &mem.global_objs) {
                                let mut local_escaped = BTreeSet::new();
                                pv.collect_objs(&mut local_escaped);
                                for &oid in &local_escaped {
                                    if mem
                                        .objects
                                        .get(&oid)
                                        .is_some_and(|m| !m.is_param && !m.is_global)
                                    {
                                        cur_mem.bulk_init.insert(oid, Formula::True);
                                    }
                                }
                                escaped_objs.extend(local_escaped);
                            }
                        }
                    }
                    // 2. Mark all reachable/escaped objects as possibly aliased with anything.
                    cur_mem.aliased_objs.extend(escaped_objs.iter().copied());
                    // 3. Havoc global memory, type/cfi/taint arrays, pointer slots, and tracked liveness.
                    //    No SMT constraint is emitted for the indirect call itself.
                    let cid = shared_load_counter;
                    shared_load_counter += 1;
                    let bv64 = Sort::BitVec(64);
                    let bv32 = Sort::BitVec(32);
                    cur_mem.mem = Term::var(
                        format!("{}.indirect_mem.{cid}", func.name),
                        Sort::array(bv64.clone(), Sort::BitVec(8)),
                    );
                    cur_mem.type_id_array = Term::var(
                        format!("{}.indirect_tid.{cid}", func.name),
                        Sort::array(bv32.clone(), bv32.clone()),
                    );
                    cur_mem.fn_sig_array = Term::var(
                        format!("{}.indirect_fsig.{cid}", func.name),
                        Sort::array(bv32.clone(), bv32),
                    );
                    cur_mem.taint_mem = Term::var(
                        format!("{}.indirect_taint.{cid}", func.name),
                        Sort::array(bv64, Sort::BitVec(1)),
                    );
                    cur_mem.ptr_slots.clear();
                    for &oid in &tracked_objs {
                        cur_mem.refcounts.insert(
                            oid,
                            Term::var(
                                format!("{}.indirect_rc.{cid}.{oid}", func.name),
                                Sort::BitVec(32),
                            ),
                        );
                        cur_mem.freed.insert(
                            oid,
                            Term::var(
                                format!("{}.indirect_fr.{cid}.{oid}", func.name),
                                Sort::BitVec(1),
                            ),
                        );
                    }
                    // 4. Bind unconstrained return value of `ret_ty` (if non-void).
                    if let Some(res_name) = result {
                        let ret_val = match ret_ty {
                            Type::Ptr => Val::Ptr(PtrVal::AliasedUnknown {
                                tag: format!("{}.indirect_ret_ptr.{cid}", func.name),
                            }),
                            Type::Int(1) => {
                                let sym = Term::var(
                                    format!("{}.indirect_ret.{cid}.1", func.name),
                                    Sort::BitVec(1),
                                );
                                Val::Bool(Formula::eq(sym, Term::bv_lit(1, 1)))
                            }
                            Type::Int(w) => Val::Bv(Term::var(
                                format!("{}.indirect_ret.{cid}.{w}", func.name),
                                Sort::BitVec(*w),
                            )),
                            Type::Struct(fields) => {
                                let vals = fields
                                    .iter()
                                    .enumerate()
                                    .map(|(fi, fty)| match fty {
                                        Type::Ptr => Val::Ptr(PtrVal::AliasedUnknown {
                                            tag: format!(
                                                "{}.indirect_ret_ptr.{cid}.{fi}",
                                                func.name
                                            ),
                                        }),
                                        Type::Int(1) => {
                                            let s = Term::var(
                                                format!("{}.indirect_ret.{cid}.{fi}.1", func.name),
                                                Sort::BitVec(1),
                                            );
                                            Val::Bool(Formula::eq(s, Term::bv_lit(1, 1)))
                                        }
                                        _ => {
                                            let fw = fty.bit_width().unwrap_or(64);
                                            Val::Bv(Term::var(
                                                format!(
                                                    "{}.indirect_ret.{cid}.{fi}.{fw}",
                                                    func.name
                                                ),
                                                Sort::BitVec(fw),
                                            ))
                                        }
                                    })
                                    .collect();
                                Val::Tuple(vals)
                            }
                            _ => Val::Bv(Term::var(
                                format!("{}.indirect_ret.{cid}.64", func.name),
                                Sort::BitVec(64),
                            )),
                        };
                        ssa.insert(res_name.clone(), ret_val);
                    }
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
                    if callee == "__probare_nondet_bool" {
                        if let Some(res_name) = result {
                            let cid = shared_load_counter;
                            shared_load_counter += 1;
                            let bv_flag = Term::var(
                                format!("{}.{res_name}.cbr.{cid}", func.name),
                                Sort::BitVec(1),
                            );
                            ssa.insert(
                                res_name.clone(),
                                Val::Bool(Formula::eq(bv_flag, Term::bv_lit(1, 1))),
                            );
                        }
                        continue;
                    }
                    if callee == "__probare_callbr_asm" {
                        if let Some(res_name) = result {
                            let cid = shared_load_counter;
                            shared_load_counter += 1;
                            let rval = match ret_ty {
                                Type::Ptr => Val::Ptr(PtrVal::AliasedUnknown {
                                    tag: format!("{}.{res_name}.callbr_ptr.{cid}", func.name),
                                }),
                                Type::Int(1) => Val::Bool(Formula::eq(
                                    Term::var(
                                        format!("{}.{res_name}.callbr_b.{cid}", func.name),
                                        Sort::BitVec(1),
                                    ),
                                    Term::bv_lit(1, 1),
                                )),
                                Type::Int(w) => Val::Bv(Term::var(
                                    format!("{}.{res_name}.callbr_v.{cid}", func.name),
                                    Sort::BitVec(*w),
                                )),
                                Type::Struct(fields) => {
                                    let vals = fields
                                        .iter()
                                        .enumerate()
                                        .map(|(fi, fty)| match fty {
                                            Type::Ptr => Val::Ptr(PtrVal::AliasedUnknown {
                                                tag: format!(
                                                    "{}.{res_name}.callbr_f{fi}.{cid}",
                                                    func.name
                                                ),
                                            }),
                                            Type::Int(1) => Val::Bool(Formula::eq(
                                                Term::var(
                                                    format!(
                                                        "{}.{res_name}.callbr_f{fi}.{cid}",
                                                        func.name
                                                    ),
                                                    Sort::BitVec(1),
                                                ),
                                                Term::bv_lit(1, 1),
                                            )),
                                            Type::Int(fw) => Val::Bv(Term::var(
                                                format!(
                                                    "{}.{res_name}.callbr_f{fi}.{cid}",
                                                    func.name
                                                ),
                                                Sort::BitVec(*fw),
                                            )),
                                            _ => Val::Bv(Term::var(
                                                format!(
                                                    "{}.{res_name}.callbr_f{fi}.{cid}",
                                                    func.name
                                                ),
                                                Sort::BitVec(64),
                                            )),
                                        })
                                        .collect();
                                    Val::Tuple(vals)
                                }
                                _ => Val::Bv(Term::var(
                                    format!("{}.{res_name}.callbr_x.{cid}", func.name),
                                    Sort::BitVec(64),
                                )),
                            };
                            ssa.insert(res_name.clone(), rval);
                        }
                        continue;
                    }

                    if callee == "__probare_requires" || callee.ends_with("__probare_requires") {
                        let Some((cond_op, cond_ty)) = args.first() else {
                            stack.pop();
                            return Err(LlvmError::Lowering {
                                msg: "__probare_requires expects one condition argument"
                                    .to_string(),
                            });
                        };
                        let req_formula = if *cond_ty == Type::Int(1) {
                            operand_to_bool(cond_op, &ssa)?
                        } else {
                            let w = int_width(cond_ty)?;
                            let t = operand_to_term(cond_op, w, &ssa)?;
                            Formula::negate(Formula::eq(t, Term::bv_lit(0, w)))
                        };
                        running_pc.push(req_formula);
                        continue;
                    }

                    // Bit-exact LLVM checked overflow intrinsics (`@llvm.{u,s}{add,sub,mul}.with.overflow.i*`),
                    // emitted by clang/rustc/swift for checked arithmetic returning `{ iW, i1 }`.
                    if (callee.starts_with("llvm.uadd.with.overflow.i")
                        || callee.starts_with("llvm.usub.with.overflow.i")
                        || callee.starts_with("llvm.umul.with.overflow.i")
                        || callee.starts_with("llvm.sadd.with.overflow.i")
                        || callee.starts_with("llvm.ssub.with.overflow.i")
                        || callee.starts_with("llvm.smul.with.overflow.i"))
                        && args.len() == 2
                    {
                        if let Some(res) = result {
                            let w = int_width(&args[0].1)?;
                            let a = operand_to_term(&args[0].0, w, &ssa)?;
                            let b = operand_to_term(&args[1].0, w, &ssa)?;
                            let (val_term, ovf_formula) =
                                if callee.starts_with("llvm.uadd.with.overflow.i") {
                                    (
                                        Term::BVAdd(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_add_nuw(a, b, w)),
                                    )
                                } else if callee.starts_with("llvm.usub.with.overflow.i") {
                                    (
                                        Term::BVSub(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_sub_nuw(a, b, w)),
                                    )
                                } else if callee.starts_with("llvm.umul.with.overflow.i") {
                                    (
                                        Term::BVMul(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_mul_nuw(a, b, w)),
                                    )
                                } else if callee.starts_with("llvm.sadd.with.overflow.i") {
                                    (
                                        Term::BVAdd(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_add_nsw(a, b, w)),
                                    )
                                } else if callee.starts_with("llvm.ssub.with.overflow.i") {
                                    (
                                        Term::BVSub(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_sub_nsw(a, b, w)),
                                    )
                                } else {
                                    (
                                        Term::BVMul(Box::new(a.clone()), Box::new(b.clone())),
                                        Formula::negate(probare_ir::c_mul_nsw(a, b, w)),
                                    )
                                };
                            ssa.insert(
                                res.clone(),
                                Val::Tuple(vec![Val::Bv(val_term), Val::Bool(ovf_formula)]),
                            );
                            continue;
                        }
                    }

                    // Bit-exact LLVM funnel-shift intrinsics (`@llvm.fshl.i*`, `@llvm.fshr.i*`),
                    // emitted by rustc/clang for `rotate_left`/`rotate_right` (e.g. SHA-256).
                    if (callee.starts_with("llvm.fshl.i") || callee.starts_with("llvm.fshr.i"))
                        && args.len() == 3
                    {
                        if let Some(res) = result {
                            let w = int_width(&args[0].1)?;
                            let a = operand_to_term(&args[0].0, w, &ssa)?;
                            let b = operand_to_term(&args[1].0, w, &ssa)?;
                            let c = operand_to_term(&args[2].0, w, &ssa)?;
                            let rem = Term::BVURem(
                                Box::new(c),
                                Box::new(Term::bv_lit(u128::from(w), w)),
                            );
                            let shift_wide = Term::ZeroExtend(w, Box::new(rem));
                            let wide = Term::BVConcat(Box::new(a), Box::new(b));
                            let out = if callee.starts_with("llvm.fshl.i") {
                                Term::Extract(
                                    2 * w - 1,
                                    w,
                                    Box::new(Term::BVShl(Box::new(wide), Box::new(shift_wide))),
                                )
                            } else {
                                Term::Extract(
                                    w - 1,
                                    0,
                                    Box::new(Term::BVLshr(Box::new(wide), Box::new(shift_wide))),
                                )
                            };
                            ssa.insert(res.clone(), Val::Bv(out));
                            continue;
                        }
                    }

                    // Pure LLVM integer intrinsics (`abs`, `bswap`, `ctpop`, `ctlz`, `cttz`, `bitreverse`, `expect`).
                    if let (Some(res), Some((arg0_op, arg0_ty))) = (result, args.first()) {
                        if let Ok(w) = int_width(arg0_ty) {
                            let arg0_t = operand_to_term(arg0_op, w, &ssa)?;
                            let flag_opt = args.get(1).and_then(|(op, _)| eval_const_i1_flag(op));
                            if let Some((val_term, ob_opt)) =
                                eval_pure_bv_intrinsic(callee, arg0_t, w, flag_opt)
                            {
                                if let Some((kind, goal)) = ob_opt {
                                    let (dbg_id, source_line) =
                                        lookup_inst_dbg(func, module, bname, res);
                                    obligations.push(Obligation {
                                        label: obligation_label(&func.name, bname, res, kind),
                                        kind: kind.to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal,
                                        dbg_id,
                                        source_line,
                                    });
                                }
                                let rw = int_width(ret_ty).unwrap_or(w);
                                let coerced = coerce_bv_width(&val_term, w, rw);
                                ssa.insert(res.clone(), Val::Bv(coerced));
                                continue;
                            }
                        }
                    }
                    if callee.starts_with("llvm.objectsize.i") && !args.is_empty() {
                        if let Some(res) = result {
                            let rw = int_width(ret_ty).unwrap_or(64);
                            let min_flag = args
                                .get(1)
                                .and_then(|(op, _)| eval_const_i1_flag(op))
                                .unwrap_or(false);
                            let mut size_term =
                                Term::bv_lit(if min_flag { 0 } else { u64::MAX as u128 }, rw);
                            if let Ok(PtrVal::Base {
                                obj,
                                off: Term::BitVecLit(off_v, _),
                            }) = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)
                            {
                                if let Some(ObjMeta {
                                    size: ObjSize::Fixed(sz),
                                    ..
                                }) = mem.objects.get(&obj)
                                {
                                    let rem =
                                        (*sz as i128).saturating_sub(off_v as i128).max(0) as u128;
                                    size_term = Term::bv_lit(rem, rw);
                                }
                            }
                            ssa.insert(res.clone(), Val::Bv(size_term));
                            continue;
                        }
                    }

                    // Pointer backing-size contract (`__probare_ptr_size(p, min_bytes)`).
                    if callee.ends_with("ptr_size") && args.len() >= 2 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let min_w = int_width(&args[1].1)?;
                        let min_t = operand_to_term(&args[1].0, min_w, &ssa)?;
                        let min64 = coerce_bv_width(&min_t, min_w, 64);
                        if let PtrVal::Base { obj, .. } = pval {
                            if let Some(ObjMeta {
                                size: ObjSize::Symbolic(sz_term),
                                ..
                            }) = mem.objects.get(&obj)
                            {
                                running_pc.push(Formula::BvUGe(
                                    Box::new(sz_term.clone()),
                                    Box::new(min64),
                                ));
                            }
                        }
                        continue;
                    }

                    // Primitive 2: Loop-acceleration fresh symbolic BV variable (`__probare_sym_bv(id)`).
                    if callee == "__probare_sym_bv" {
                        let rw = int_width(ret_ty)?;
                        let id_num = match args.first() {
                            Some((Operand::ConstInt(c), _)) => *c,
                            _ => 0,
                        };
                        let sym_name = format!("accel_sym_{id_num}_{rw}");
                        let sym_term = Term::var(sym_name, Sort::BitVec(rw));
                        if let Some(res_name) = result {
                            if rw == 1 {
                                ssa.insert(
                                    res_name.clone(),
                                    Val::Bool(Formula::eq(sym_term, Term::bv_lit(1, 1))),
                                );
                            } else {
                                ssa.insert(res_name.clone(), Val::Bv(sym_term));
                            }
                        }
                        continue;
                    }

                    // Primitive 2: Accelerated contiguous array constant fill (`__probare_accel_array_fill`).
                    if callee == "__probare_accel_array_fill" && args.len() >= 6 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let elem_bytes = match args[1].0 {
                            Operand::ConstInt(c) if c > 0 => c as u64,
                            _ => 4,
                        };
                        let start64 = operand_to_term(&args[2].0, 64, &ssa)?;
                        let n64 = operand_to_term(&args[3].0, 64, &ssa)?;
                        let val64 = operand_to_term(&args[4].0, 64, &ssa)?;
                        let elem_w = match args[5].0 {
                            Operand::ConstInt(c) if c > 0 => c as u32,
                            _ => (elem_bytes * 8) as u32,
                        };
                        let fill_val = coerce_bv_width(&val64, 64, elem_w);
                        if let PtrVal::Base { obj, off: base_off } = pval {
                            if let Some(ObjMeta {
                                size: ObjSize::Fixed(total_sz),
                                ..
                            }) = mem.objects.get(&obj).cloned()
                            {
                                let total_elems = total_sz / elem_bytes;
                                let end64 = bv_add64(&start64, &n64);
                                let call_key = format!("call:{callee}");
                                let (dbg_id, source_line) =
                                    lookup_inst_dbg(func, module, bname, &call_key);
                                let n_pos = Formula::BvUGt(
                                    Box::new(n64.clone()),
                                    Box::new(Term::bv_lit(0, 64)),
                                );
                                obligations.push(Obligation {
                                    label: obligation_label(&func.name, bname, &call_key, "Oob"),
                                    kind: "Oob".to_string(),
                                    hypotheses: running_pc.clone(),
                                    goal: Formula::implies(
                                        n_pos,
                                        Formula::and(vec![
                                            Formula::BvULe(
                                                Box::new(start64.clone()),
                                                Box::new(end64.clone()),
                                            ),
                                            Formula::BvULe(
                                                Box::new(end64.clone()),
                                                Box::new(Term::bv_lit(total_elems as u128, 64)),
                                            ),
                                        ]),
                                    ),
                                    dbg_id,
                                    source_line,
                                });
                                if total_sz <= 4096 {
                                    let snap_mem = cur_mem.mem.clone();
                                    let snap_wr = cur_mem.written.clone();
                                    for e in 0..total_elems {
                                        let e_term = Term::bv_lit(e as u128, 64);
                                        let in_range = Formula::and(vec![
                                            Formula::BvUGe(
                                                Box::new(e_term.clone()),
                                                Box::new(start64.clone()),
                                            ),
                                            Formula::BvULt(
                                                Box::new(e_term),
                                                Box::new(end64.clone()),
                                            ),
                                        ]);
                                        for b in 0..elem_bytes {
                                            let boff = bv_add64(
                                                &base_off,
                                                &Term::bv_lit((e * elem_bytes + b) as u128, 64),
                                            );
                                            let old_b = load_bytes(&snap_mem, obj, &boff, 1, 8);
                                            let new_b = if elem_w == 8 {
                                                fill_val.clone()
                                            } else {
                                                let lo = (b as u32) * 8;
                                                Term::Extract(
                                                    lo + 7,
                                                    lo,
                                                    Box::new(fill_val.clone()),
                                                )
                                            };
                                            let upd_b = Term::Ite(
                                                Box::new(in_range.clone()),
                                                Box::new(new_b),
                                                Box::new(old_b),
                                            );
                                            cur_mem.mem =
                                                store_bytes(&cur_mem.mem, obj, &boff, &upd_b, 1, 8);
                                            let addr = make_addr(obj, &boff);
                                            let old_wr = simplify_select(&snap_wr, &addr)
                                                .unwrap_or_else(|| {
                                                    Term::Select(
                                                        Box::new(snap_wr.clone()),
                                                        Box::new(addr.clone()),
                                                    )
                                                });
                                            let upd_wr = Term::Ite(
                                                Box::new(in_range.clone()),
                                                Box::new(Term::bv_lit(1, 1)),
                                                Box::new(old_wr),
                                            );
                                            cur_mem.written = Term::Store(
                                                Box::new(cur_mem.written),
                                                Box::new(addr),
                                                Box::new(upd_wr),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        continue;
                    }

                    // Primitive 2: Accelerated linear array recurrence (`__probare_accel_array_rec`: `arr[i] = arr[i-1] + delta`).
                    if callee == "__probare_accel_array_rec" && args.len() >= 6 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let elem_bytes = match args[1].0 {
                            Operand::ConstInt(c) if c > 0 => c as u64,
                            _ => 4,
                        };
                        let start64 = operand_to_term(&args[2].0, 64, &ssa)?;
                        let n64 = operand_to_term(&args[3].0, 64, &ssa)?;
                        let delta_signed = match args[4].0 {
                            Operand::ConstInt(c) => c,
                            _ => 1,
                        };
                        let elem_w = match args[5].0 {
                            Operand::ConstInt(c) if c > 0 => c as u32,
                            _ => (elem_bytes * 8) as u32,
                        };
                        if let PtrVal::Base { obj, off: base_off } = pval {
                            if let Some(ObjMeta {
                                size: ObjSize::Fixed(total_sz),
                                ..
                            }) = mem.objects.get(&obj).cloned()
                            {
                                let total_elems = total_sz / elem_bytes;
                                let start_const = const_bv_u64(&start64);
                                let start64_norm = match start_const {
                                    Some(sc) => Term::bv_lit(sc as u128, 64),
                                    None => start64.clone(),
                                };
                                let end64 = bv_add64(&start64_norm, &n64);
                                let call_key = format!("call:{callee}");
                                let (dbg_id, source_line) =
                                    lookup_inst_dbg(func, module, bname, &call_key);
                                let n_pos = Formula::BvUGt(
                                    Box::new(n64.clone()),
                                    Box::new(Term::bv_lit(0, 64)),
                                );
                                obligations.push(Obligation {
                                    label: obligation_label(&func.name, bname, &call_key, "Oob"),
                                    kind: "Oob".to_string(),
                                    hypotheses: running_pc.clone(),
                                    goal: Formula::implies(
                                        n_pos,
                                        Formula::and(vec![
                                            Formula::BvUGe(
                                                Box::new(start64_norm.clone()),
                                                Box::new(Term::bv_lit(1, 64)),
                                            ),
                                            Formula::BvULe(
                                                Box::new(start64_norm.clone()),
                                                Box::new(end64.clone()),
                                            ),
                                            Formula::BvULe(
                                                Box::new(end64.clone()),
                                                Box::new(Term::bv_lit(total_elems as u128, 64)),
                                            ),
                                        ]),
                                    ),
                                    dbg_id,
                                    source_line,
                                });
                                let seed_off = match start_const {
                                    Some(sc) if sc >= 1 => {
                                        Term::bv_lit(((sc - 1) * elem_bytes) as u128, 64)
                                    }
                                    _ => {
                                        let seed_idx = Term::BVSub(
                                            Box::new(start64_norm.clone()),
                                            Box::new(Term::bv_lit(1, 64)),
                                        );
                                        bv_add64(
                                            &base_off,
                                            &Term::BVMul(
                                                Box::new(seed_idx),
                                                Box::new(Term::bv_lit(elem_bytes as u128, 64)),
                                            ),
                                        )
                                    }
                                };
                                let seed_val =
                                    load_bytes(&cur_mem.mem, obj, &seed_off, elem_bytes, elem_w);
                                let delta_bv = Term::bv_lit(
                                    probare_ir::predicates::to_twos_complement(
                                        delta_signed,
                                        elem_w,
                                    ),
                                    elem_w,
                                );
                                if total_sz <= 4096 {
                                    let snap_mem = cur_mem.mem.clone();
                                    let snap_wr = cur_mem.written.clone();
                                    for e in 0..total_elems {
                                        let e_term = Term::bv_lit(e as u128, 64);
                                        let in_range = match start_const {
                                            Some(sc) if e < sc => Formula::False,
                                            _ => Formula::and(vec![
                                                Formula::BvUGe(
                                                    Box::new(e_term.clone()),
                                                    Box::new(start64_norm.clone()),
                                                ),
                                                Formula::BvULt(
                                                    Box::new(e_term.clone()),
                                                    Box::new(end64.clone()),
                                                ),
                                            ]),
                                        };
                                        if in_range == Formula::False {
                                            continue;
                                        }
                                        let elem_val = match (start_const, const_bv_u64(&seed_val))
                                        {
                                            (Some(sc), Some(sv)) if e >= sc => {
                                                let steps_i = i128::from(e - sc + 1);
                                                let total_i =
                                                    i128::from(sv) + steps_i * delta_signed;
                                                Term::bv_lit(
                                                    probare_ir::predicates::to_twos_complement(
                                                        total_i, elem_w,
                                                    ),
                                                    elem_w,
                                                )
                                            }
                                            _ => {
                                                let steps64 = Term::BVAdd(
                                                    Box::new(Term::BVSub(
                                                        Box::new(e_term),
                                                        Box::new(start64_norm.clone()),
                                                    )),
                                                    Box::new(Term::bv_lit(1, 64)),
                                                );
                                                let steps_w = coerce_bv_width(&steps64, 64, elem_w);
                                                Term::BVAdd(
                                                    Box::new(seed_val.clone()),
                                                    Box::new(Term::BVMul(
                                                        Box::new(steps_w),
                                                        Box::new(delta_bv.clone()),
                                                    )),
                                                )
                                            }
                                        };
                                        for b in 0..elem_bytes {
                                            let boff = bv_add64(
                                                &base_off,
                                                &Term::bv_lit((e * elem_bytes + b) as u128, 64),
                                            );
                                            let old_b = load_bytes(&snap_mem, obj, &boff, 1, 8);
                                            let new_b = if elem_w == 8 {
                                                elem_val.clone()
                                            } else {
                                                let lo = (b as u32) * 8;
                                                Term::Extract(
                                                    lo + 7,
                                                    lo,
                                                    Box::new(elem_val.clone()),
                                                )
                                            };
                                            let upd_b = Term::Ite(
                                                Box::new(in_range.clone()),
                                                Box::new(new_b),
                                                Box::new(old_b),
                                            );
                                            cur_mem.mem =
                                                store_bytes(&cur_mem.mem, obj, &boff, &upd_b, 1, 8);
                                            let addr = make_addr(obj, &boff);
                                            let old_wr = simplify_select(&snap_wr, &addr)
                                                .unwrap_or_else(|| {
                                                    Term::Select(
                                                        Box::new(snap_wr.clone()),
                                                        Box::new(addr.clone()),
                                                    )
                                                });
                                            let upd_wr = Term::Ite(
                                                Box::new(in_range.clone()),
                                                Box::new(Term::bv_lit(1, 1)),
                                                Box::new(old_wr),
                                            );
                                            cur_mem.written = Term::Store(
                                                Box::new(cur_mem.written),
                                                Box::new(addr),
                                                Box::new(upd_wr),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        continue;
                    }

                    // Primitive 1: Explicit shared-read helpers (`READ_ONCE*`, `smp_load_acquire*`, `mmio_read*`, `ioread*`, `readl`).
                    if is_shared_read_helper_call(callee) {
                        if let Some((ptr_op, _)) = args.first() {
                            let pval = operand_to_ptrval(ptr_op, &ssa, &mem.global_objs)?;
                            let rw = int_width(ret_ty)?;
                            let rbytes = rw.div_ceil(8) as u64;
                            let instr_key =
                                result.clone().unwrap_or_else(|| format!("call:{callee}"));
                            let (dbg_id, source_line) =
                                lookup_inst_dbg(func, module, bname, &instr_key);
                            if let PtrVal::Base { obj, off } = &pval {
                                if let Some(meta) = mem.objects.get(obj) {
                                    if mutant!("M118", false, true) {
                                        obligations.push(Obligation {
                                            label: obligation_label(
                                                &func.name, bname, &instr_key, "Oob",
                                            ),
                                            kind: "Oob".to_string(),
                                            hypotheses: running_pc.clone(),
                                            goal: oob_goal_for_size(off, &meta.size, rbytes),
                                            dbg_id,
                                            source_line,
                                        });
                                    }
                                }
                                let cached = load_bytes(&cur_mem.mem, *obj, off, rbytes, rw);
                                let loaded = if mutant!("M304", true, false) {
                                    cached
                                } else {
                                    let obj32 = Term::bv_lit(*obj as u128, 32);
                                    let is_sh = simplify_select(&shared_map.shared_flags, &obj32)
                                        .unwrap_or_else(|| {
                                            Term::Select(
                                                Box::new(shared_map.shared_flags.clone()),
                                                Box::new(obj32),
                                            )
                                        });
                                    let idx_num = if mutant!("M305", true, false) {
                                        0
                                    } else {
                                        let cur = shared_load_counter;
                                        shared_load_counter += 1;
                                        cur
                                    };
                                    let sym_name = format!("shared_load_{idx_num}_{rw}");
                                    if !shared_load_params.iter().any(|p| p.name == sym_name) {
                                        shared_load_params.push(ParamInfo {
                                            name: sym_name.clone(),
                                            sort: Sort::BitVec(rw),
                                        });
                                    }
                                    let fresh = Term::var(sym_name, Sort::BitVec(rw));
                                    if is_sh == Term::bv_lit(1, 1) {
                                        fresh
                                    } else if is_sh == Term::bv_lit(0, 1) {
                                        cached
                                    } else {
                                        Term::Ite(
                                            Box::new(Formula::eq(is_sh, Term::bv_lit(1, 1))),
                                            Box::new(fresh),
                                            Box::new(cached),
                                        )
                                    }
                                };
                                if let Some(res_name) = result {
                                    ssa.insert(res_name.clone(), Val::Bv(loaded));
                                    if let Some(tsrc) =
                                        crate::taint_diff::classify_taint_source_call(callee)
                                    {
                                        ssa_taint
                                            .insert(res_name.clone(), (Term::bv_lit(1, 1), tsrc));
                                    }
                                }
                            }
                            continue;
                        }
                    }

                    // Primitive 1: Explicit shared-write helpers (`WRITE_ONCE*`, `smp_store_release*`).
                    if is_shared_write_helper_call(callee) && args.len() >= 2 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let vw = int_width(&args[1].1)?;
                        let vbytes = vw.div_ceil(8) as u64;
                        let vterm = operand_to_term(&args[1].0, vw, &ssa)?;
                        if let PtrVal::Base { obj, off } = &pval {
                            cur_mem.mem = store_bytes(&cur_mem.mem, *obj, off, &vterm, vbytes, vw);
                            cur_mem.written = store_written(&cur_mem.written, *obj, off, vbytes);
                        }
                        continue;
                    }

                    // Primitive 1: `copy_from_user(to, from, n)` — single atomic copy from shared user
                    // memory into private kernel buffer `to` (`Rule 5`).
                    if copy_from_user_src_arg(callee).is_some() && args.len() >= 3 {
                        let dst_pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let nw = int_width(&args[2].1)?;
                        let n_term = operand_to_term(&args[2].0, nw, &ssa)?;
                        if let (
                            PtrVal::Base {
                                obj: dst_obj,
                                off: dst_off,
                            },
                            Term::BitVecLit(nbytes, _),
                        ) = (&dst_pval, &n_term)
                        {
                            let copy_len = (*nbytes as u64).min(256);
                            let call_key = format!("call:{callee}");
                            let (dbg_id, source_line) =
                                lookup_inst_dbg(func, module, bname, &call_key);
                            if let Some(dst_meta) = mem.objects.get(dst_obj) {
                                if mutant!("M118", false, true) && copy_len > 0 {
                                    obligations.push(Obligation {
                                        label: obligation_label(
                                            &func.name, bname, &call_key, "Oob",
                                        ),
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: oob_goal_for_size(dst_off, &dst_meta.size, copy_len),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }
                            for b in 0..copy_len {
                                let idx_num = if mutant!("M305", true, false) {
                                    0
                                } else {
                                    let cur = shared_load_counter;
                                    shared_load_counter += 1;
                                    cur
                                };
                                let sym_name = format!("shared_load_{idx_num}_8");
                                if !shared_load_params.iter().any(|p| p.name == sym_name) {
                                    shared_load_params.push(ParamInfo {
                                        name: sym_name.clone(),
                                        sort: Sort::BitVec(8),
                                    });
                                }
                                let fresh_byte = Term::var(sym_name, Sort::BitVec(8));
                                let boff = bv_add64(dst_off, &Term::bv_lit(b as u128, 64));
                                cur_mem.mem =
                                    store_bytes(&cur_mem.mem, *dst_obj, &boff, &fresh_byte, 1, 8);
                                cur_mem.written =
                                    store_written(&cur_mem.written, *dst_obj, &boff, 1);
                            }
                            if has_taint_sink {
                                cur_mem.taint_mem = store_taint_bytes(
                                    &cur_mem.taint_mem,
                                    *dst_obj,
                                    dst_off,
                                    &Term::bv_lit(1, 1),
                                    copy_len,
                                );
                            }
                        }
                        if let Some(res_name) = result {
                            if let Some(rw) = ret_ty.bit_width() {
                                ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, rw)));
                            }
                        }
                        continue;
                    }

                    // Primitive 3: Explicit runtime `type_id` / union / Mach-port `kotype` tag update.
                    if callee.ends_with("__probare_set_type_id") && args.len() >= 2 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let tw = int_width(&args[1].1)?;
                        let tid_t = operand_to_term(&args[1].0, tw, &ssa)?;
                        let tid32 = coerce_bv_width(&tid_t, tw, 32);
                        if let PtrVal::Base { obj, .. } = pval {
                            cur_mem.type_id_array = Term::Store(
                                Box::new(cur_mem.type_id_array),
                                Box::new(Term::bv_lit(obj as u128, 32)),
                                Box::new(tid32),
                            );
                        }
                        continue;
                    }

                    // Primitive 3: Explicit vtable / function-pointer `fn_sig` assignment.
                    if callee.ends_with("__probare_set_fn_sig") && args.len() >= 2 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let sw = int_width(&args[1].1)?;
                        let sig_t = operand_to_term(&args[1].0, sw, &ssa)?;
                        let sig32 = coerce_bv_width(&sig_t, sw, 32);
                        if let PtrVal::Base { obj, .. } = pval {
                            cur_mem.fn_sig_array = Term::Store(
                                Box::new(cur_mem.fn_sig_array),
                                Box::new(Term::bv_lit(obj as u128, 32)),
                                Box::new(sig32),
                            );
                        }
                        continue;
                    }

                    // Primitive 3: `container_of(ptr, target_tid, field_tid, offset)` downcast verification.
                    if callee.ends_with("__probare_container_of") && args.len() >= 4 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let target_tid = match args[1].0 {
                            Operand::ConstInt(c) => c as u32,
                            _ => 0,
                        };
                        let field_tid = match args[2].0 {
                            Operand::ConstInt(c) => c as u32,
                            _ => 0,
                        };
                        let ow = int_width(&args[3].1)?;
                        let off_t = operand_to_term(&args[3].0, ow, &ssa)?;
                        let off64 = coerce_bv_width(&off_t, ow, 64);
                        let instr_key = result.clone().unwrap_or_else(|| format!("call:{callee}"));
                        let (dbg_id, source_line) =
                            lookup_inst_dbg(func, module, bname, &instr_key);

                        if let Some(const_off) = const_bv_u64(&off64) {
                            if let PtrVal::Base { obj, .. } = &pval {
                                let obj32 = Term::bv_lit(*obj as u128, 32);
                                let actual_type = simplify_select(&cur_mem.type_id_array, &obj32)
                                    .unwrap_or_else(|| {
                                        Term::Select(
                                            Box::new(cur_mem.type_id_array.clone()),
                                            Box::new(obj32.clone()),
                                        )
                                    });
                                let assertion = if mutant!("M314", true, false)
                                    || untracked_slab_objs.contains(obj)
                                {
                                    Formula::True
                                } else {
                                    let exact_eq = Formula::eq(
                                        actual_type.clone(),
                                        Term::bv_lit(u128::from(target_tid), 32),
                                    );
                                    let compat = type_graph.check_compatibility(
                                        actual_type.clone(),
                                        field_tid,
                                        const_off,
                                    );
                                    Formula::or(vec![exact_eq, compat])
                                };
                                let pred = probare_ir::SafetyPredicate::TypeConfusion {
                                    obj_id: obj32,
                                    expected_type: target_tid,
                                    actual_type,
                                    assertion,
                                };
                                obligations.push(Obligation {
                                    label: obligation_label(
                                        &func.name,
                                        bname,
                                        &instr_key,
                                        pred.kind(),
                                    ),
                                    kind: pred.kind().to_string(),
                                    hypotheses: running_pc.clone(),
                                    goal: pred.to_formula(),
                                    dbg_id,
                                    source_line,
                                });
                            }
                        } else {
                            // Runtime-computed non-constant offset: static type graph compatibility is unknown.
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    &instr_key,
                                    "DynamicOffsetUnknown",
                                ),
                                kind: "DynamicOffsetUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                        }

                        let out_pv = pval.sub_offset(&off64);
                        if let Some(res_name) = result {
                            ssa.insert(res_name.clone(), Val::Ptr(out_pv));
                        }
                        continue;
                    }

                    // Primitive 3: Indirect-call / vtable CFI signature check (`__probare_indirect_call_check`).
                    if callee.ends_with("__probare_indirect_call_check") && args.len() >= 2 {
                        let pval = operand_to_ptrval(&args[0].0, &ssa, &mem.global_objs)?;
                        let expected_sig = match args[1].0 {
                            Operand::ConstInt(c) => c as u32,
                            _ => 0,
                        };
                        let instr_key = result.clone().unwrap_or_else(|| format!("call:{callee}"));
                        let (dbg_id, source_line) =
                            lookup_inst_dbg(func, module, bname, &instr_key);
                        if let PtrVal::Base { obj, .. } = &pval {
                            let obj32 = Term::bv_lit(*obj as u128, 32);
                            let actual_sig = simplify_select(&cur_mem.fn_sig_array, &obj32)
                                .unwrap_or_else(|| {
                                    Term::Select(
                                        Box::new(cur_mem.fn_sig_array.clone()),
                                        Box::new(obj32.clone()),
                                    )
                                });
                            let assertion = if mutant!("M316", true, false) {
                                Formula::True
                            } else {
                                Formula::eq(
                                    actual_sig.clone(),
                                    Term::bv_lit(u128::from(expected_sig), 32),
                                )
                            };
                            let pred = probare_ir::SafetyPredicate::CfiViolation {
                                obj_id: obj32,
                                expected_sig,
                                actual_sig,
                                assertion,
                            };
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, &instr_key, pred.kind()),
                                kind: pred.kind().to_string(),
                                hypotheses: running_pc.clone(),
                                goal: pred.to_formula(),
                                dbg_id,
                                source_line,
                            });
                        }
                        if let Some(res_name) = result {
                            if let Some(rw) = ret_ty.bit_width() {
                                ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, rw)));
                            }
                        }
                        continue;
                    }

                    // Primitive 5: Explicit taint sanitizer (`__probare_sanitize*`).
                    if crate::taint_diff::is_taint_sanitizer_call(callee) {
                        if let (Some((arg_op, arg_ty)), Some(res_name)) = (args.first(), result) {
                            let aw = int_width(arg_ty)?;
                            let av = operand_to_term(arg_op, aw, &ssa)?;
                            let rw = int_width(ret_ty)?;
                            ssa.insert(res_name.clone(), Val::Bv(coerce_bv_width(&av, aw, rw)));
                            ssa_taint.remove(res_name);
                        }
                        continue;
                    }

                    // Primitive 5: Kernel capability guard (`capable`, `ns_capable`).
                    if crate::taint_diff::is_capability_guard_call(callee) {
                        let rw = int_width(ret_ty)?;
                        let cid = shared_load_counter;
                        shared_load_counter += 1;
                        let cap_sym =
                            Term::var(format!("capable_guard_{cid}_{rw}"), Sort::BitVec(rw));
                        cap_auth_formulas.push(Formula::negate(Formula::eq(
                            cap_sym.clone(),
                            Term::bv_lit(0, rw),
                        )));
                        if let Some(res_name) = result {
                            ssa.insert(res_name.clone(), Val::Bv(cap_sym));
                        }
                        continue;
                    }

                    // Primitive 5: Sensitive taint sink (`commit_creds*`, `privileged_msr_write`, `__probare_taint_sink*`).
                    if let Some(sink_idx) = crate::taint_diff::classify_taint_sink_arg(callee) {
                        if let Some((arg_op, _)) = args.get(sink_idx) {
                            let (tbit, tsrc) = match arg_op {
                                Operand::Local(an) => {
                                    ssa_taint.get(an).cloned().unwrap_or_else(|| {
                                        (Term::bv_lit(0, 1), probare_ir::TaintSource::UserInput)
                                    })
                                }
                                _ => (Term::bv_lit(0, 1), probare_ir::TaintSource::UserInput),
                            };
                            let authorized = Formula::or(cap_auth_formulas.clone());
                            let pred = probare_ir::SafetyPredicate::TaintSink {
                                source: tsrc,
                                tainted: tbit,
                                authorized,
                            };
                            let call_key = format!("call:{callee}");
                            let (dbg_id, source_line) =
                                lookup_inst_dbg(func, module, bname, &call_key);
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, &call_key, pred.kind()),
                                kind: pred.kind().to_string(),
                                hypotheses: running_pc.clone(),
                                goal: pred.to_formula(),
                                dbg_id,
                                source_line,
                            });
                        }
                        if let Some(res_name) = result {
                            if let Some(rw) = ret_ty.bit_width() {
                                ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, rw)));
                            }
                        }
                        continue;
                    }

                    // Primitive 5: External taint source helpers (`get_user*`, `skb_pull*`, `dma_ring_read*`, `probare_taint_*`).
                    if callee.starts_with("get_user")
                        || callee.starts_with("__get_user")
                        || callee.starts_with("skb_pull")
                        || callee.starts_with("net_rx")
                        || callee.starts_with("dma_ring_read")
                        || callee.contains("probare_taint_")
                    {
                        if let Some(res_name) = result {
                            if let Some(rw) = ret_ty.bit_width() {
                                let sid = shared_load_counter;
                                shared_load_counter += 1;
                                let fresh =
                                    Term::var(format!("taint_src_{sid}_{rw}"), Sort::BitVec(rw));
                                ssa.insert(res_name.clone(), Val::Bv(fresh));
                                if let Some(tsrc) =
                                    crate::taint_diff::classify_taint_source_call(callee)
                                {
                                    ssa_taint.insert(res_name.clone(), (Term::bv_lit(1, 1), tsrc));
                                }
                            }
                        }
                        continue;
                    }

                    // Stage 1: Recognized heap/slab allocation call (`malloc`, `kmalloc`, `kzalloc`, `kmem_cache_alloc`, `zalloc`, `k_malloc`).
                    if let Some(res_name) = result {
                        if let Some(&(obj_id, spec)) = alloc_calls.get(res_name) {
                            if callee.ends_with("kmem_cache_alloc_typed") {
                                if mutant!("M318", true, false) {
                                    untracked_slab_objs.insert(obj_id);
                                } else if let Some((Operand::ConstInt(slab_tid), _)) = args.first()
                                {
                                    cur_mem.type_id_array = Term::Store(
                                        Box::new(cur_mem.type_id_array),
                                        Box::new(Term::bv_lit(obj_id as u128, 32)),
                                        Box::new(Term::bv_lit(*slab_tid as u128, 32)),
                                    );
                                }
                            }
                            if let (Some(sidx), Some(cidx)) = (spec.size_arg, spec.count_arg) {
                                if let (Some((cnt_op, cnt_ty)), Some((sz_op, sz_ty))) =
                                    (args.get(cidx), args.get(sidx))
                                {
                                    if !matches!(cnt_op, Operand::ConstInt(_))
                                        || !matches!(sz_op, Operand::ConstInt(_))
                                    {
                                        let cw = int_width(cnt_ty)?;
                                        let sw = int_width(sz_ty)?;
                                        let cnt64 = coerce_bv_width(
                                            &operand_to_term(cnt_op, cw, &ssa)?,
                                            cw,
                                            64,
                                        );
                                        let sz64 = coerce_bv_width(
                                            &operand_to_term(sz_op, sw, &ssa)?,
                                            sw,
                                            64,
                                        );
                                        let prod = Term::BVMul(
                                            Box::new(cnt64.clone()),
                                            Box::new(sz64.clone()),
                                        );
                                        let sym_sz = Term::var(
                                            format!("{}.{}.alloc_size", func.name, res_name),
                                            Sort::BitVec(64),
                                        );
                                        let (dbg_id, source_line) =
                                            lookup_inst_dbg(func, module, bname, res_name);
                                        obligations.push(Obligation {
                                            label: obligation_label(
                                                &func.name,
                                                bname,
                                                res_name,
                                                "SizeOverflow",
                                            ),
                                            kind: "SizeOverflow".to_string(),
                                            hypotheses: running_pc.clone(),
                                            goal: probare_ir::c_mul_nuw(cnt64, sz64, 64),
                                            dbg_id,
                                            source_line,
                                        });
                                        running_pc.push(Formula::eq(sym_sz, prod));
                                    }
                                }
                            } else if let Some(sidx) = spec.size_arg {
                                if let Some((arg_op, arg_ty)) = args.get(sidx) {
                                    if !matches!(arg_op, Operand::ConstInt(_)) {
                                        let aw = int_width(arg_ty)?;
                                        let dyn_sz = operand_to_term(arg_op, aw, &ssa)?;
                                        let dyn_sz64 = coerce_bv_width(&dyn_sz, aw, 64);
                                        let sym_sz = Term::var(
                                            format!("{}.{}.alloc_size", func.name, res_name),
                                            Sort::BitVec(64),
                                        );
                                        running_pc.push(Formula::eq(sym_sz, dyn_sz64));
                                    }
                                }
                            }
                            if spec.zero_init {
                                zero_init_objs.insert(obj_id);
                            }
                            cur_mem.refcounts.insert(obj_id, Term::bv_lit(1, 32));
                            cur_mem.freed.insert(obj_id, Term::bv_lit(0, 1));
                            let alloc_sz_term = match mem.objects.get(&obj_id).map(|m| &m.size) {
                                Some(ObjSize::Fixed(sz)) => Term::bv_lit(*sz as u128, 64),
                                Some(ObjSize::Symbolic(t)) => t.clone(),
                                None => Term::bv_lit(16, 64),
                            };
                            let _ = record_heap_alloc(
                                &mut cur_mem.alloc_state,
                                obj_id,
                                &alloc_sz_term,
                                &Formula::True,
                            );
                            if spec.zero_init {
                                if let Some(ObjMeta {
                                    size: ObjSize::Fixed(sz),
                                    ..
                                }) = mem.objects.get(&obj_id)
                                {
                                    if *sz <= 256 {
                                        let zero_b = Term::bv_lit(0, 8);
                                        for i in 0..*sz {
                                            let off = Term::bv_lit(i as u128, 64);
                                            cur_mem.mem = store_bytes(
                                                &cur_mem.mem,
                                                obj_id,
                                                &off,
                                                &zero_b,
                                                1,
                                                8,
                                            );
                                            cur_mem.written =
                                                store_written(&cur_mem.written, obj_id, &off, 1);
                                        }
                                    }
                                }
                            }
                            ssa.insert(
                                res_name.clone(),
                                Val::Ptr(PtrVal::Base {
                                    obj: obj_id,
                                    off: Term::bv_lit(0, 64),
                                }),
                            );
                            continue;
                        }
                    }

                    // Stage 1: Recognized explicit deallocation (`free`, `kfree`, `kmem_cache_free`, `zfree`, `k_free`, `CxPlatFree`).
                    if let Some(ptr_op) = classify_free_call(callee, args) {
                        let pval = operand_to_ptrval(ptr_op, &ssa, &mem.global_objs)?;
                        let call_key = format!("call:{callee}");
                        let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, &call_key);
                        let emit_ctx = RefcountEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: &call_key,
                            hypotheses: &running_pc,
                            dbg_id,
                            source_line,
                        };
                        apply_ptr_free(
                            &pval,
                            &emit_ctx,
                            &Formula::True,
                            &mut cur_mem,
                            &mut obligations,
                        );
                        continue;
                    }

                    // Stage 1: Recognized refcount API (`kref_init`, `kref_get`, `kref_put`, `refcount_inc`, `refcount_dec_and_test`, `ch_retain`, `ch_release`, etc.).
                    if let Some(rc_action) = classify_refcount_call(callee) {
                        let Some((ptr_op, _)) = args.first() else {
                            stack.pop();
                            return Err(LlvmError::Lowering {
                                msg: format!("refcount call '@{callee}' missing object pointer"),
                            });
                        };
                        let pval = operand_to_ptrval(ptr_op, &ssa, &mem.global_objs)?;
                        let explicit_val = match rc_action {
                            RefcountCallKind::SetVal { val_arg } => {
                                if let Some((vop, vty)) = args.get(val_arg) {
                                    let vw = int_width(vty)?;
                                    let vt = operand_to_term(vop, vw, &ssa)?;
                                    Some(coerce_bv_width(&vt, vw, 32))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        let instr_key = result.clone().unwrap_or_else(|| format!("call:{callee}"));
                        let (dbg_id, source_line) =
                            lookup_inst_dbg(func, module, bname, &instr_key);
                        let emit_ctx = RefcountEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: &instr_key,
                            hypotheses: &running_pc,
                            dbg_id,
                            source_line,
                        };
                        let (new_rc, dropped_to_zero) = apply_ptr_refcount_op(
                            &pval,
                            rc_action,
                            explicit_val.as_ref(),
                            &emit_ctx,
                            &Formula::True,
                            &mut cur_mem,
                            &mut obligations,
                        );
                        if let Some(res_name) = result {
                            match ret_ty {
                                Type::Int(1) => {
                                    ssa.insert(res_name.clone(), Val::Bool(dropped_to_zero));
                                }
                                Type::Int(w) => {
                                    let ret_term = match rc_action {
                                        RefcountCallKind::DecReturnRemaining => {
                                            coerce_bv_width(&new_rc, 32, *w)
                                        }
                                        _ => Term::Ite(
                                            Box::new(dropped_to_zero),
                                            Box::new(Term::bv_lit(1, *w)),
                                            Box::new(Term::bv_lit(0, *w)),
                                        ),
                                    };
                                    ssa.insert(res_name.clone(), Val::Bv(ret_term));
                                }
                                _ => {}
                            }
                        }
                        continue;
                    }

                    // Stage 2: Recognized concurrency primitives (`pthread_create`, `pthread_join`, `pthread_mutex_lock`, `spin_lock`, etc.).
                    if let Some(sync_op) = crate::concurrency::classify_sync_call(callee, args) {
                        match sync_op {
                            crate::concurrency::SyncKind::LockAcquire(_) => {
                                spinlock_held = true;
                            }
                            crate::concurrency::SyncKind::LockRelease(_) => {
                                spinlock_held = false;
                                locked_shared_reads.clear();
                            }
                            _ => {}
                        }
                        if let Some(res_name) = result {
                            if let Some(w) = ret_ty.bit_width() {
                                ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, w)));
                            }
                        }
                        continue;
                    }
                    if crate::concurrency::classify_thread_spawn(callee, args).is_some()
                        || crate::concurrency::is_concurrency_noop_call(callee)
                    {
                        if let Some(res_name) = result {
                            if let Some(w) = ret_ty.bit_width() {
                                ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, w)));
                            }
                        }
                        continue;
                    }

                    let callee_fn = module
                        .functions
                        .iter()
                        .find(|f| f.name == *callee)
                        .ok_or_else(|| LlvmError::Unsupported {
                            construct: format!("call to external function '@{callee}'"),
                            line: 0,
                        })?;

                    // Primitive 4: Inter-procedural summary substitution (`requires`, `modifies`, `ensures`, `return_rel`, `external_call_havoc`).
                    if let Some(summaries) = summaries_opt {
                        if let Some(csum) = summaries.get(callee) {
                            if csum.params.len() != args.len() {
                                stack.pop();
                                return Err(LlvmError::Lowering {
                                    msg: format!(
                                        "call to '@{callee}' with {} args but {} params",
                                        args.len(),
                                        csum.params.len()
                                    ),
                                });
                            }
                            let mut subst: Vec<(String, Term)> = Vec::new();
                            for ((pname, pty), (arg, argty)) in csum.params.iter().zip(args.iter())
                            {
                                if !argty.is_supported() {
                                    stack.pop();
                                    return Err(LlvmError::Unsupported {
                                        construct: argty.unsupported_name(),
                                        line: 0,
                                    });
                                }
                                let w = if *pty == Type::Ptr {
                                    64
                                } else {
                                    int_width(pty)?
                                };
                                let arg_term =
                                    call_arg_to_term(arg, pty, w, &ssa, &mem.global_objs)?;
                                subst.push((format!("{callee}.{pname}"), arg_term));
                            }

                            let instr_key =
                                result.clone().unwrap_or_else(|| format!("call:{callee}"));
                            let (dbg_id, source_line) =
                                lookup_inst_dbg(func, module, bname, &instr_key);

                            // 1. Check callee `requires` preconditions at the call site (`M323`).
                            if !mutant!("M323", true, false) {
                                for (ridx, req) in csum.requires.iter().enumerate() {
                                    let mut inst_req = req.clone();
                                    for (formal, actual) in &subst {
                                        inst_req = inst_req.substitute(formal, actual);
                                    }
                                    obligations.push(Obligation {
                                        label: obligation_label(
                                            &func.name,
                                            bname,
                                            &format!("{instr_key}.req{ridx}"),
                                            "Precondition",
                                        ),
                                        kind: "Precondition".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: inst_req,
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }

                            // 2. Havoc globals in callee `modifies` (`M320`), or full memory if callee has an indirect call.
                            if csum.has_indirect_call {
                                for (arg_op, arg_ty) in args {
                                    if *arg_ty == Type::Ptr {
                                        if let Ok(pv) =
                                            operand_to_ptrval(arg_op, &ssa, &mem.global_objs)
                                        {
                                            pv.collect_objs(&mut escaped_objs);
                                        }
                                    }
                                }
                                cur_mem.aliased_objs.extend(escaped_objs.iter().copied());
                                let cid = shared_load_counter;
                                shared_load_counter += 1;
                                cur_mem.mem = Term::var(
                                    format!("{}.indirect_sum_mem.{cid}", func.name),
                                    Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                                );
                                cur_mem.ptr_slots.clear();
                            }
                            if !mutant!("M320", true, false) {
                                for gname in &csum.modifies {
                                    if let Some(&gid) = mem.global_objs.get(gname) {
                                        if let Some(ObjMeta {
                                            size: ObjSize::Fixed(gsz),
                                            ..
                                        }) = mem.objects.get(&gid).cloned()
                                        {
                                            let hav_len = gsz.min(64);
                                            for b in 0..hav_len {
                                                let hid = shared_load_counter;
                                                shared_load_counter += 1;
                                                let hbyte = Term::var(
                                                    format!(
                                                        "summary_mod_{callee}_{gname}_{hid}_{b}"
                                                    ),
                                                    Sort::BitVec(8),
                                                );
                                                let boff = Term::bv_lit(b as u128, 64);
                                                cur_mem.mem = store_bytes(
                                                    &cur_mem.mem,
                                                    gid,
                                                    &boff,
                                                    &hbyte,
                                                    1,
                                                    8,
                                                );
                                                cur_mem.written =
                                                    store_written(&cur_mem.written, gid, &boff, 1);
                                            }
                                        }
                                    }
                                }
                            }

                            // 3. Bind return value and substitute callee `ensures` / `return_rel` (`M319`).
                            if let Some(res_name) = result {
                                if *ret_ty == Type::Ptr && csum.has_indirect_call {
                                    let call_uid = shared_load_counter;
                                    shared_load_counter += 1;
                                    ssa.insert(
                                        res_name.clone(),
                                        Val::Ptr(PtrVal::AliasedUnknown {
                                            tag: format!("summary_ret_ptr_{callee}_{call_uid}"),
                                        }),
                                    );
                                } else if let Some(rw) = ret_ty.bit_width() {
                                    let call_uid = shared_load_counter;
                                    shared_load_counter += 1;
                                    let fresh_ret = Term::var(
                                        format!("summary_ret_{callee}_{call_uid}_{rw}"),
                                        Sort::BitVec(rw),
                                    );
                                    if !csum.is_recursive
                                        && !csum.has_indirect_call
                                        && !mutant!("M319", true, false)
                                    {
                                        for ens in &csum.ensures {
                                            let mut inst_ens = ens.substitute("__ret", &fresh_ret);
                                            for (formal, actual) in &subst {
                                                inst_ens = inst_ens.substitute(formal, actual);
                                            }
                                            running_pc.push(inst_ens);
                                        }
                                        if let Some((_, ref ret_expr)) = csum.return_rel {
                                            let mut inst_ret = ret_expr.clone();
                                            for (formal, actual) in &subst {
                                                inst_ret = inst_ret.substitute(formal, actual);
                                            }
                                            ssa.insert(res_name.clone(), Val::Bv(inst_ret));
                                        } else {
                                            ssa.insert(res_name.clone(), Val::Bv(fresh_ret));
                                        }
                                    } else {
                                        ssa.insert(res_name.clone(), Val::Bv(fresh_ret));
                                    }
                                }
                            }
                            continue;
                        }
                    }

                    // Reject calls to functions that touch memory (v1: memory
                    // operations inside inlined callees are out of scope).
                    if callee_fn.blocks.iter().any(|b| {
                        b.insts.iter().any(|i| {
                            matches!(
                                i,
                                Inst::Alloca { .. }
                                    | Inst::Load { .. }
                                    | Inst::Store { .. }
                                    | Inst::GetElementPtr { .. }
                            )
                        })
                    }) {
                        stack.pop();
                        return Err(LlvmError::Unsupported {
                            construct: format!("call to memory-touching function '@{callee}'"),
                            line: 0,
                        });
                    }

                    // Inline the callee.
                    // Inline the callee in a fresh frame (callee locals don't collide with caller).
                    let callee_assumps = if assumptions.max_size.is_some() {
                        FunctionAssumptions {
                            max_size: assumptions.max_size,
                            ..callee_fn.assumptions.clone()
                        }
                    } else {
                        callee_fn.assumptions.clone()
                    };
                    let (callee_obs, callee_ret) =
                        lower_body(callee_fn, module, stack, mem, None, &callee_assumps)?;

                    // Bind callee parameters to the actual argument terms.
                    let mut subst: Vec<(String, Term)> = Vec::new();
                    if callee_fn.params.len() != args.len() {
                        stack.pop();
                        return Err(LlvmError::Lowering {
                            msg: format!(
                                "call to '@{callee}' with {} args but {} params",
                                args.len(),
                                callee_fn.params.len()
                            ),
                        });
                    }
                    for ((pname, pty), (arg, argty)) in callee_fn.params.iter().zip(args.iter()) {
                        if !argty.is_supported() {
                            stack.pop();
                            return Err(LlvmError::Unsupported {
                                construct: argty.unsupported_name(),
                                line: 0,
                            });
                        }
                        let w = if *pty == Type::Ptr {
                            64
                        } else {
                            int_width(pty)?
                        };
                        let arg_term = call_arg_to_term(arg, pty, w, &ssa, &mem.global_objs)?;
                        let qname = format!("{}.{}", callee, pname);
                        subst.push((qname, arg_term));
                        if *pty == Type::Ptr && is_ptr_param_dereferenced(callee_fn, pname) {
                            if let Ok(PtrVal::Base { obj, .. }) =
                                operand_to_ptrval_or_sentinel(arg, &ssa, &mem.global_objs)
                            {
                                if let Some(meta) = mem.objects.get(&obj) {
                                    let actual_sz = match &meta.size {
                                        ObjSize::Fixed(s) => Term::bv_lit(*s as u128, 64),
                                        ObjSize::Symbolic(t) => t.clone(),
                                    };
                                    subst.push((format!("{callee}.{pname}.size"), actual_sz));
                                }
                            }
                        }
                    }

                    // Substitute callee obligations and conjoin call-site PC.
                    for ob in callee_obs {
                        let mut hyps = running_pc.clone();
                        for h in &ob.hypotheses {
                            let mut hs = h.clone();
                            for (name, term) in &subst {
                                hs = hs.substitute(name, term);
                            }
                            hyps.push(hs);
                        }
                        let mut goal = ob.goal.clone();
                        for (name, term) in &subst {
                            goal = goal.substitute(name, term);
                        }
                        obligations.push(Obligation {
                            label: ob.label.clone(),
                            kind: ob.kind.clone(),
                            hypotheses: hyps,
                            goal,
                            dbg_id: ob.dbg_id,
                            source_line: ob.source_line,
                        });
                    }

                    // Bind the call result to the callee return value.
                    if let Some(res_name) = result {
                        let ret_term =
                            callee_ret.clone().ok_or_else(|| LlvmError::Unsupported {
                                construct: format!(
                                    "call to '@{callee}' with unusable return value"
                                ),
                                line: 0,
                            })?;
                        let mut rt = ret_term;
                        for (name, term) in &subst {
                            rt = rt.substitute(name, term);
                        }
                        ssa.insert(res_name.clone(), Val::Bv(rt));
                    } else if !matches!(ret_ty, Type::Void) {
                        // A non-void call whose result is discarded; fine.
                    }
                }
                Inst::BinOp { result, .. }
                | Inst::ICmp { result, .. }
                | Inst::Select { result, .. }
                | Inst::MinMax { result, .. }
                | Inst::Trunc { result, .. }
                | Inst::ZExt { result, .. }
                | Inst::SExt { result, .. } => {
                    if let Inst::BinOp {
                        op,
                        lhs,
                        rhs,
                        result,
                        ..
                    } = inst
                    {
                        match (op, lhs, rhs) {
                            (BinOp::Add, Operand::Local(_), Operand::ConstInt(d)) if *d < 0 => {
                                binop_step_dir.insert(result.clone(), -1);
                            }
                            (BinOp::Add, Operand::Local(_), Operand::ConstInt(d)) if *d > 0 => {
                                binop_step_dir.insert(result.clone(), 1);
                            }
                            (BinOp::Sub, Operand::Local(_), Operand::ConstInt(d)) if *d > 0 => {
                                binop_step_dir.insert(result.clone(), -1);
                            }
                            _ => {}
                        }
                    }
                    let lowered = lower_inst(
                        inst,
                        &ssa,
                        &mem.global_objs,
                        &size_ops,
                        &func.name,
                        bname,
                        result,
                    )?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);
                    let defer_this =
                        matches!(inst, Inst::BinOp { .. }) && select_guarded.contains(result);
                    for (label, kind, goal) in lowered.obligations {
                        if defer_this && kind != "SizeOverflow" {
                            deferred_poison.entry(result.clone()).or_default().push((
                                kind,
                                goal,
                                dbg_id,
                                source_line,
                            ));
                        } else {
                            obligations.push(Obligation {
                                label,
                                kind,
                                hypotheses: running_pc.clone(),
                                goal,
                                dbg_id,
                                source_line,
                            });
                        }
                    }
                    if let Inst::Select { cond, t, f, .. } = inst {
                        if let Ok(cf) = operand_to_bool(cond, &ssa) {
                            let mut flush_lane = |op: &Operand, lane_cond: Formula, side: &str| {
                                if let Operand::Local(ln) = op {
                                    if let Some(items) = deferred_poison.get(ln) {
                                        for (kind, goal, od, ol) in items {
                                            obligations.push(Obligation {
                                                label: obligation_label(
                                                    &func.name,
                                                    bname,
                                                    &format!("{result}.{side}"),
                                                    kind,
                                                ),
                                                kind: kind.clone(),
                                                hypotheses: running_pc.clone(),
                                                goal: Formula::implies(
                                                    lane_cond.clone(),
                                                    goal.clone(),
                                                ),
                                                dbg_id: *od,
                                                source_line: *ol,
                                            });
                                        }
                                    }
                                }
                            };
                            flush_lane(t, cf.clone(), "t");
                            flush_lane(f, Formula::negate(cf), "f");
                        }
                    }
                    ssa.insert(result.clone(), lowered.val);
                    match inst {
                        Inst::BinOp { op, lhs, rhs, .. } => {
                            let prov_side = match (lhs, rhs) {
                                (Operand::Local(ln), r) if ptr_prov.contains_key(ln) => {
                                    Some((ptr_prov[ln].clone(), r, false))
                                }
                                (l, Operand::Local(rn))
                                    if matches!(op, BinOp::Add) && ptr_prov.contains_key(rn) =>
                                {
                                    Some((ptr_prov[rn].clone(), l, true))
                                }
                                _ => None,
                            };
                            if let Some((pv, other_op, _)) = prov_side {
                                match op {
                                    BinOp::Add => {
                                        if let Ok(dt) = operand_to_term(other_op, 64, &ssa) {
                                            ptr_prov.insert(result.clone(), pv.add_offset(&dt));
                                        }
                                    }
                                    BinOp::Sub => {
                                        if let Ok(dt) = operand_to_term(other_op, 64, &ssa) {
                                            ptr_prov.insert(result.clone(), pv.sub_offset(&dt));
                                        }
                                    }
                                    BinOp::And => {
                                        if let Operand::ConstInt(m) = other_op {
                                            if (*m as i64) < 0 && (*m as i64) >= -64 {
                                                ptr_prov.insert(result.clone(), pv);
                                            }
                                        }
                                    }
                                    BinOp::Or => {
                                        if let Operand::ConstInt(tag) = other_op {
                                            if *tag >= 0 && *tag <= 63 {
                                                ptr_prov.insert(result.clone(), pv);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Inst::Trunc { val, .. }
                        | Inst::ZExt { val, .. }
                        | Inst::SExt { val, .. }
                        | Inst::Freeze { val, .. } => {
                            if let Operand::Local(vn) = val {
                                if let Some(pv) = ptr_prov.get(vn).cloned() {
                                    ptr_prov.insert(result.clone(), pv);
                                }
                            }
                        }
                        _ => {}
                    }
                    // Primitive 5: Propagate taint across SSA expressions.
                    let op_taint = |op: &Operand,
                                    st: &HashMap<String, (Term, probare_ir::TaintSource)>|
                     -> Option<(Term, probare_ir::TaintSource)> {
                        match op {
                            Operand::Local(n) => st.get(n).cloned(),
                            _ => None,
                        }
                    };
                    let propagated = match inst {
                        Inst::BinOp { lhs, rhs, .. }
                        | Inst::ICmp { lhs, rhs, .. }
                        | Inst::MinMax { lhs, rhs, .. } => {
                            match (op_taint(lhs, &ssa_taint), op_taint(rhs, &ssa_taint)) {
                                (Some((t1, s1)), Some((t2, _))) => {
                                    Some((probare_ir::TaintState::join_bits(&t1, &t2), s1))
                                }
                                (Some(a), None) | (None, Some(a)) => Some(a),
                                (None, None) => None,
                            }
                        }
                        Inst::Select { t, f, .. } => {
                            match (op_taint(t, &ssa_taint), op_taint(f, &ssa_taint)) {
                                (Some((t1, s1)), Some((t2, _))) => {
                                    Some((probare_ir::TaintState::join_bits(&t1, &t2), s1))
                                }
                                (Some(a), None) | (None, Some(a)) => Some(a),
                                (None, None) => None,
                            }
                        }
                        Inst::Trunc { val, .. }
                        | Inst::ZExt { val, .. }
                        | Inst::SExt { val, .. } => op_taint(val, &ssa_taint),
                        _ => None,
                    };
                    if let Some(tp) = propagated {
                        ssa_taint.insert(result.clone(), tp);
                    }
                }
                Inst::Ret { value } => {
                    if let Some((v, ty)) = value {
                        let t = if *ty == Type::Ptr {
                            match v {
                                Operand::ConstNull => Term::bv_lit(0, 64),
                                Operand::Local(n) => match ssa.get(n) {
                                    Some(Val::Bv(bt)) => bt.clone(),
                                    Some(Val::Ptr(_)) => Term::bv_lit(0, 64),
                                    _ => Term::bv_lit(0, 64),
                                },
                                _ => Term::bv_lit(0, 64),
                            }
                        } else {
                            let w = int_width(ty)?;
                            operand_to_term(v, w, &ssa)?
                        };
                        if return_set {
                            let here_pc = Formula::and(running_pc.clone());
                            return_value = match return_value.take() {
                                Some(prev) => {
                                    Some(Term::Ite(Box::new(here_pc), Box::new(t), Box::new(prev)))
                                }
                                None => Some(t),
                            };
                        } else {
                            return_value = Some(t);
                            return_set = true;
                        }
                    }
                }
                Inst::Fence { .. } => {}
                Inst::PtrToInt { val, to, result } => {
                    let tw = int_width(to)?;
                    let mut source_pv: Option<PtrVal> = None;
                    let addr64 = match val {
                        Operand::ConstNull => {
                            source_pv = Some(PtrVal::Base {
                                obj: SENTINEL_NULL_OBJ,
                                off: Term::bv_lit(0, 64),
                            });
                            Term::bv_lit(0, 64)
                        }
                        Operand::ConstPtrInt(v) => {
                            source_pv = Some(PtrVal::Base {
                                obj: SENTINEL_INT_OBJ,
                                off: Term::bv_lit((*v as u64) as u128, 64),
                            });
                            Term::bv_lit((*v as u64) as u128, 64)
                        }
                        Operand::Local(n) => match ssa.get(n) {
                            Some(Val::Ptr(pv)) => {
                                source_pv = Some(pv.clone());
                                ptrval_to_addr(pv)
                            }
                            Some(Val::Bv(bt)) => bt.clone(),
                            _ => operand_to_term(val, 64, &ssa)?,
                        },
                        Operand::Global(g) => {
                            if let Some(&gid) = mem.global_objs.get(g) {
                                let pv = PtrVal::Base {
                                    obj: gid,
                                    off: Term::bv_lit(0, 64),
                                };
                                source_pv = Some(pv.clone());
                                ptrval_to_addr(&pv)
                            } else {
                                return Err(LlvmError::Unsupported {
                                    construct: format!("global reference @{g}"),
                                    line: 0,
                                });
                            }
                        }
                        Operand::GlobalOffset(g, goff) => {
                            if let Some(&gid) = mem.global_objs.get(g) {
                                let pv = PtrVal::Base {
                                    obj: gid,
                                    off: Term::bv_lit((*goff as u64) as u128, 64),
                                };
                                source_pv = Some(pv.clone());
                                ptrval_to_addr(&pv)
                            } else {
                                return Err(LlvmError::Unsupported {
                                    construct: format!("global reference @{g}"),
                                    line: 0,
                                });
                            }
                        }
                        _ => operand_to_term(val, 64, &ssa)?,
                    };
                    if let Some(pv) = source_pv {
                        ptr_prov.insert(result.clone(), pv);
                    }
                    let out = coerce_bv_width(&addr64, 64, tw);
                    ssa.insert(result.clone(), Val::Bv(out));
                }
                Inst::IntToPtr { val, result, .. } => {
                    let pv = match val {
                        Operand::ConstNull | Operand::ConstInt(0) => PtrVal::Base {
                            obj: SENTINEL_NULL_OBJ,
                            off: Term::bv_lit(0, 64),
                        },
                        Operand::ConstInt(v) | Operand::ConstPtrInt(v) => PtrVal::Base {
                            obj: SENTINEL_INT_OBJ,
                            off: Term::bv_lit((*v as u64) as u128, 64),
                        },
                        Operand::Global(g) => operand_to_ptrval_or_sentinel(
                            &Operand::Global(g.clone()),
                            &ssa,
                            &mem.global_objs,
                        )?,
                        Operand::GlobalOffset(g, o) => operand_to_ptrval_or_sentinel(
                            &Operand::GlobalOffset(g.clone(), *o),
                            &ssa,
                            &mem.global_objs,
                        )?,
                        Operand::Local(n) => {
                            if let Some(origin_pv) = ptr_prov.get(n) {
                                origin_pv.clone()
                            } else if let Some(Val::Ptr(pv)) = ssa.get(n) {
                                pv.clone()
                            } else {
                                PtrVal::AliasedUnknown {
                                    tag: format!("{}.{result}.inttoptr", func.name),
                                }
                            }
                        }
                        _ => PtrVal::AliasedUnknown {
                            tag: format!("{}.{result}.inttoptr", func.name),
                        },
                    };
                    ssa.insert(result.clone(), Val::Ptr(pv));
                }
                Inst::Freeze { ty, val, result } => {
                    let frozen = if *ty == Type::Ptr {
                        match val {
                            Operand::ConstNull => Val::Bv(Term::bv_lit(0, 64)),
                            _ => Val::Ptr(operand_to_ptrval(val, &ssa, &mem.global_objs)?),
                        }
                    } else if *ty == Type::Int(1) {
                        Val::Bool(operand_to_bool(val, &ssa)?)
                    } else {
                        let w = int_width(ty)?;
                        Val::Bv(operand_to_term(val, w, &ssa)?)
                    };
                    ssa.insert(result.clone(), frozen);
                }
                Inst::ExtractValue {
                    agg,
                    index,
                    result,
                    ..
                } => {
                    let Operand::Local(agg_name) = agg else {
                        return Err(LlvmError::Unsupported {
                            construct: "extractvalue on non-local aggregate".to_string(),
                            line: 0,
                        });
                    };
                    let extracted = match ssa.get(agg_name) {
                        Some(Val::Tuple(fields)) => {
                            fields.get(*index).cloned().ok_or_else(|| LlvmError::Lowering {
                                msg: format!(
                                    "extractvalue index {index} out of bounds for '%{agg_name}'"
                                ),
                            })?
                        }
                        _ => {
                            return Err(LlvmError::Unsupported {
                                construct: format!("extractvalue on unsupported aggregate '%{agg_name}'"),
                                line: 0,
                            });
                        }
                    };
                    ssa.insert(result.clone(), extracted);
                }
                Inst::BrCond {
                    cond,
                    true_label,
                    false_label,
                } => {
                    let cf = operand_to_bool(cond, &ssa)?;
                    // Edge condition = full path condition at the terminator
                    // (entry PC + all assumes) conjoined with the branch
                    // condition (or its negation).
                    let pc_here = mutant!("M114", Formula::True, Formula::and(running_pc.clone()));
                    let ec_true = Formula::and(vec![pc_here.clone(), cf.clone()]);
                    let ec_false = Formula::and(vec![pc_here, Formula::negate(cf)]);
                    edge_cond.insert((bname.clone(), true_label.clone()), ec_true);
                    edge_cond.insert((bname.clone(), false_label.clone()), ec_false);
                }
                Inst::BrUncond { dest } => {
                    let pc_here = Formula::and(running_pc.clone());
                    edge_cond.insert((bname.clone(), dest.clone()), pc_here);
                }
                Inst::Unreachable => {
                    let label = obligation_label(&func.name, bname, "unreachable", "Unreachable");
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, "unreachable");
                    obligations.push(Obligation {
                        label,
                        kind: "Unreachable".to_string(),
                        hypotheses: running_pc.clone(),
                        goal: Formula::False,
                        dbg_id,
                        source_line,
                    });
                }
                Inst::Unwind => {
                    let label = obligation_label(&func.name, bname, "unwind", "Unwind");
                    if mutant!("M115", false, true) {
                        obligations.push(Obligation {
                            label,
                            kind: "Unwind".to_string(),
                            hypotheses: running_pc.clone(),
                            goal: mutant!("M116", Formula::True, Formula::False),
                            dbg_id: None,
                            source_line: None,
                        });
                    }
                }
                Inst::Alloca { result, .. } => {
                    let id = *alloca_obj.get(result).ok_or_else(|| LlvmError::Lowering {
                        msg: format!("alloca '{result}' not pre-scanned"),
                    })?;
                    ssa.insert(
                        result.clone(),
                        Val::Ptr(PtrVal::Base {
                            obj: id,
                            off: Term::bv_lit(0, 64),
                        }),
                    );
                }
                Inst::Load {
                    volatile,
                    ty,
                    ptr,
                    result,
                    ..
                } => {
                    let pval = operand_to_ptrval(ptr, &ssa, &mem.global_objs)?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);

                    // Pointer load (`%p = load ptr, ptr %slot`) for `-O0` stack/struct pointer slots.
                    if *ty == Type::Ptr {
                        if pval.is_aliased(&cur_mem.aliased_objs) {
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    result,
                                    "IndirectCallAliasUnknown",
                                ),
                                kind: "IndirectCallAliasUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                            let lid = shared_load_counter;
                            shared_load_counter += 1;
                            ssa.insert(
                                result.clone(),
                                Val::Ptr(PtrVal::AliasedUnknown {
                                    tag: format!("{}.{result}.aliased_ptr.{lid}", func.name),
                                }),
                            );
                            continue;
                        }
                        if let PtrVal::Base {
                            obj,
                            off: Term::BitVecLit(off_val, _),
                        } = &pval
                        {
                            let meta_opt = mem.objects.get(obj);
                            if let Some(meta) = meta_opt {
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label: obligation_label(&func.name, bname, result, "Oob"),
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: oob_goal_for_size(
                                            &Term::bv_lit(*off_val, 64),
                                            &meta.size,
                                            8,
                                        ),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }
                            if let Some(stored_pv) =
                                cur_mem.ptr_slots.get(&(*obj, *off_val as u64)).cloned()
                            {
                                ssa.insert(result.clone(), Val::Ptr(stored_pv));
                                continue;
                            }
                            if meta_opt.is_some_and(|m| m.is_param || m.is_global) {
                                let lid = shared_load_counter;
                                shared_load_counter += 1;
                                ssa.insert(
                                    result.clone(),
                                    Val::Ptr(PtrVal::AliasedUnknown {
                                        tag: format!("{}.{result}.ext_ptr.{lid}", func.name),
                                    }),
                                );
                                continue;
                            }
                        }
                        return Err(LlvmError::Unsupported {
                            construct: format!(
                                "load of uninitialized or dynamic pointer '{result}'"
                            ),
                            line: 0,
                        });
                    }

                    let w = int_width(ty)?;
                    let bytes = w.div_ceil(8) as u64;

                    // Direct struct-field refcount load (`obj->refcnt` / `obj->refcount`)
                    if let (Operand::Local(pname), PtrVal::Base { obj, off }) = (ptr, &pval) {
                        if refcount_field_ptrs.contains(pname) && tracked_objs.contains(obj) {
                            if let Some(meta) = mem.objects.get(obj) {
                                let oob_label = obligation_label(&func.name, bname, result, "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label: oob_label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: oob_goal_for_size(off, &meta.size, bytes),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }
                            let fr = cur_mem
                                .freed
                                .get(obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(0, 1));
                            let rc = cur_mem
                                .refcounts
                                .get(obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(1, 32));
                            let emit_ctx = RefcountEmitCtx {
                                func_name: &func.name,
                                block_name: bname,
                                instr_label: result,
                                hypotheses: &running_pc,
                                dbg_id,
                                source_line,
                            };
                            push_free_liveness_obligation(&emit_ctx, &fr, &mut obligations);
                            ssa.insert(result.clone(), Val::Bv(coerce_bv_width(&rc, 32, w)));
                            continue;
                        }
                    }

                    struct LoadLowerCtx<'a> {
                        func_name: &'a str,
                        bname: &'a str,
                        result: &'a str,
                        bytes: u64,
                        w: u32,
                        is_volatile: bool,
                        spinlock_held: bool,
                        dbg_id: Option<u64>,
                        source_line: Option<u32>,
                        mem: &'a MemCtx,
                        tracked_objs: &'a HashSet<u64>,
                        zero_init_objs: &'a HashSet<u64>,
                        cur_mem: &'a GlobalMemState,
                        shared_flags: &'a Term,
                        cap_size: Option<u64>,
                    }

                    #[allow(clippy::too_many_arguments)]
                    fn lower_load(
                        pval: &PtrVal,
                        ctx: &LoadLowerCtx<'_>,
                        running_pc: &[Formula],
                        shared_counter: &mut u64,
                        shared_params: &mut Vec<ParamInfo>,
                        locked_reads: &mut HashMap<(u64, u64, u32), Term>,
                        obligations: &mut Vec<Obligation>,
                        load_caps: &mut Vec<Formula>,
                    ) -> LlvmResult<Term> {
                        match pval {
                            PtrVal::AliasedUnknown { .. } => {
                                obligations.push(Obligation {
                                    label: obligation_label(
                                        ctx.func_name,
                                        ctx.bname,
                                        ctx.result,
                                        "IndirectCallAliasUnknown",
                                    ),
                                    kind: "IndirectCallAliasUnknown".to_string(),
                                    hypotheses: running_pc.to_vec(),
                                    goal: Formula::False,
                                    dbg_id: ctx.dbg_id,
                                    source_line: ctx.source_line,
                                });
                                let sid = *shared_counter;
                                *shared_counter += 1;
                                Ok(Term::var(
                                    format!("{}.{}.indirect_load.{sid}", ctx.func_name, ctx.result),
                                    Sort::BitVec(ctx.w),
                                ))
                            }
                            PtrVal::Base { obj, .. } if ctx.cur_mem.aliased_objs.contains(obj) => {
                                obligations.push(Obligation {
                                    label: obligation_label(
                                        ctx.func_name,
                                        ctx.bname,
                                        ctx.result,
                                        "IndirectCallAliasUnknown",
                                    ),
                                    kind: "IndirectCallAliasUnknown".to_string(),
                                    hypotheses: running_pc.to_vec(),
                                    goal: Formula::False,
                                    dbg_id: ctx.dbg_id,
                                    source_line: ctx.source_line,
                                });
                                let sid = *shared_counter;
                                *shared_counter += 1;
                                Ok(Term::var(
                                    format!("{}.{}.indirect_load.{sid}", ctx.func_name, ctx.result),
                                    Sort::BitVec(ctx.w),
                                ))
                            }
                            PtrVal::Base { obj, off } => {
                                let meta = ctx.mem.objects.get(obj).ok_or_else(|| {
                                    LlvmError::Lowering {
                                        msg: format!("load from unknown object {obj}"),
                                    }
                                })?;
                                if ctx.tracked_objs.contains(obj) {
                                    let rc = ctx
                                        .cur_mem
                                        .refcounts
                                        .get(obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(1, 32));
                                    let fr = ctx
                                        .cur_mem
                                        .freed
                                        .get(obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(0, 1));
                                    let emit_ctx = RefcountEmitCtx {
                                        func_name: ctx.func_name,
                                        block_name: ctx.bname,
                                        instr_label: ctx.result,
                                        hypotheses: running_pc,
                                        dbg_id: ctx.dbg_id,
                                        source_line: ctx.source_line,
                                    };
                                    push_uaf_obligation(&emit_ctx, &rc, &fr, obligations);
                                }
                                let label =
                                    obligation_label(ctx.func_name, ctx.bname, ctx.result, "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.to_vec(),
                                        goal: oob_goal_for_size(off, &meta.size, ctx.bytes),
                                        dbg_id: ctx.dbg_id,
                                        source_line: ctx.source_line,
                                    });
                                }

                                let obj32 = Term::bv_lit(*obj as u128, 32);
                                let is_shared_term = simplify_select(ctx.shared_flags, &obj32)
                                    .unwrap_or_else(|| {
                                        Term::Select(
                                            Box::new(ctx.shared_flags.clone()),
                                            Box::new(obj32),
                                        )
                                    });
                                let statically_shared = is_shared_term == Term::bv_lit(1, 1);

                                let binit = ctx
                                    .cur_mem
                                    .bulk_init
                                    .get(obj)
                                    .cloned()
                                    .unwrap_or(Formula::False);
                                if !meta.is_param
                                    && !meta.is_global
                                    && !statically_shared
                                    && !ctx.zero_init_objs.contains(obj)
                                    && binit != Formula::True
                                {
                                    let raw_uninit =
                                        uninit_goal(&ctx.cur_mem.written, *obj, off, ctx.bytes);
                                    let goal = if binit == Formula::False {
                                        raw_uninit
                                    } else {
                                        Formula::or(vec![binit, raw_uninit])
                                    };
                                    let label = obligation_label(
                                        ctx.func_name,
                                        ctx.bname,
                                        ctx.result,
                                        "Uninit",
                                    );
                                    if mutant!("M119", false, true) {
                                        obligations.push(Obligation {
                                            label,
                                            kind: "Uninit".to_string(),
                                            hypotheses: running_pc.to_vec(),
                                            goal,
                                            dbg_id: ctx.dbg_id,
                                            source_line: ctx.source_line,
                                        });
                                    }
                                }

                                let cached_read =
                                    load_bytes(&ctx.cur_mem.mem, *obj, off, ctx.bytes, ctx.w);

                                // Primitive 1: Hostile shared-memory fresh-read encoding
                                // `Ite(Select(shared_flags, obj_id) == 1, shared_load_<N>, cached_read)`
                                if mutant!("M304", true, false)
                                    || (ctx.is_volatile && mutant!("M308", true, false))
                                    || is_shared_term == Term::bv_lit(0, 1)
                                {
                                    return Ok(cached_read);
                                }

                                if ctx.spinlock_held {
                                    if let Term::BitVecLit(const_off, _) = off {
                                        let lkey = (*obj, *const_off as u64, ctx.w);
                                        if let Some(prev_sym) = locked_reads.get(&lkey) {
                                            return Ok(prev_sym.clone());
                                        }
                                        let idx_num = if mutant!("M305", true, false) {
                                            0
                                        } else {
                                            let cur = *shared_counter;
                                            *shared_counter += 1;
                                            cur
                                        };
                                        let sym_name = format!("shared_load_{idx_num}_{}", ctx.w);
                                        if !shared_params.iter().any(|p| p.name == sym_name) {
                                            shared_params.push(ParamInfo {
                                                name: sym_name.clone(),
                                                sort: Sort::BitVec(ctx.w),
                                            });
                                        }
                                        let fresh = Term::var(sym_name, Sort::BitVec(ctx.w));
                                        if let Some(cf) =
                                            cap_symbolic_size_formula(&fresh, ctx.w, ctx.cap_size)
                                        {
                                            load_caps.push(cf);
                                        }
                                        locked_reads.insert(lkey, fresh.clone());
                                        return Ok(fresh);
                                    }
                                }

                                let idx_num = if mutant!("M305", true, false) {
                                    0
                                } else {
                                    let cur = *shared_counter;
                                    *shared_counter += 1;
                                    cur
                                };
                                let sym_name = format!("shared_load_{idx_num}_{}", ctx.w);
                                if !shared_params.iter().any(|p| p.name == sym_name) {
                                    shared_params.push(ParamInfo {
                                        name: sym_name.clone(),
                                        sort: Sort::BitVec(ctx.w),
                                    });
                                }
                                let fresh_symbol = Term::var(sym_name, Sort::BitVec(ctx.w));
                                if let Some(cf) =
                                    cap_symbolic_size_formula(&fresh_symbol, ctx.w, ctx.cap_size)
                                {
                                    load_caps.push(cf);
                                }
                                if statically_shared {
                                    Ok(fresh_symbol)
                                } else {
                                    Ok(Term::Ite(
                                        Box::new(Formula::eq(is_shared_term, Term::bv_lit(1, 1))),
                                        Box::new(fresh_symbol),
                                        Box::new(cached_read),
                                    ))
                                }
                            }
                            PtrVal::Union {
                                cond,
                                true_ptr,
                                false_ptr,
                            } => {
                                let mut true_pc = running_pc.to_vec();
                                true_pc.push((**cond).clone());
                                let val_true = lower_load(
                                    true_ptr,
                                    ctx,
                                    &true_pc,
                                    shared_counter,
                                    shared_params,
                                    locked_reads,
                                    obligations,
                                    load_caps,
                                )?;

                                let mut false_pc = running_pc.to_vec();
                                false_pc.push(Formula::negate((**cond).clone()));
                                let val_false = lower_load(
                                    false_ptr,
                                    ctx,
                                    &false_pc,
                                    shared_counter,
                                    shared_params,
                                    locked_reads,
                                    obligations,
                                    load_caps,
                                )?;

                                Ok(Term::Ite(
                                    cond.clone(),
                                    Box::new(val_true),
                                    Box::new(val_false),
                                ))
                            }
                        }
                    }

                    let cap_size = if size_ops.contains_key(result) || is_size_like_name(result) {
                        assumptions.max_size
                    } else {
                        None
                    };
                    let mut load_caps = Vec::new();
                    let load_ctx = LoadLowerCtx {
                        func_name: &func.name,
                        bname,
                        result,
                        bytes,
                        w,
                        is_volatile: *volatile,
                        spinlock_held,
                        dbg_id,
                        source_line,
                        mem,
                        tracked_objs: &tracked_objs,
                        zero_init_objs: &zero_init_objs,
                        cur_mem: &cur_mem,
                        shared_flags: &shared_map.shared_flags,
                        cap_size,
                    };
                    let loaded_val = lower_load(
                        &pval,
                        &load_ctx,
                        &running_pc,
                        &mut shared_load_counter,
                        &mut shared_load_params,
                        &mut locked_shared_reads,
                        &mut obligations,
                        &mut load_caps,
                    )?;
                    running_pc.extend(load_caps);
                    if let Some(&(lo, hi)) = func.inst_ranges.get(&(bname.clone(), result.clone()))
                    {
                        if let Some(rf) =
                            crate::assumptions::half_open_range_formula(&loaded_val, w, lo, hi)
                        {
                            running_pc.push(rf);
                        }
                    }
                    ssa.insert(result.clone(), Val::Bv(loaded_val));
                    if has_taint_sink {
                        if let PtrVal::Base { obj, off } = &pval {
                            let loaded_taint =
                                load_taint_bytes(&cur_mem.taint_mem, *obj, off, bytes);
                            if loaded_taint != Term::bv_lit(0, 1) {
                                ssa_taint.insert(
                                    result.clone(),
                                    (loaded_taint, probare_ir::TaintSource::UserInput),
                                );
                            }
                        }
                    }
                }
                Inst::Store { ty, val, ptr, .. } => {
                    let pval = operand_to_ptrval(ptr, &ssa, &mem.global_objs)?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, "store");

                    // Pointer store (`store ptr %val, ptr %slot`) for `-O0` stack/struct pointer slots.
                    if *ty == Type::Ptr {
                        let stored_pv = operand_to_ptrval_or_sentinel(val, &ssa, &mem.global_objs)?;
                        stored_pv.collect_objs(&mut escaped_objs);
                        if pval.is_aliased(&cur_mem.aliased_objs) {
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    "store",
                                    "IndirectCallAliasUnknown",
                                ),
                                kind: "IndirectCallAliasUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                            cur_mem.ptr_slots.clear();
                            let sid = shared_load_counter;
                            shared_load_counter += 1;
                            cur_mem.mem = Term::var(
                                format!("{}.aliased_store_mem.{sid}", func.name),
                                Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                            );
                            continue;
                        }
                        if let PtrVal::Base {
                            obj,
                            off: Term::BitVecLit(off_val, _),
                        } = &pval
                        {
                            if let Some(meta) = mem.objects.get(obj) {
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label: obligation_label(&func.name, bname, "store", "Oob"),
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: oob_goal_for_size(
                                            &Term::bv_lit(*off_val, 64),
                                            &meta.size,
                                            8,
                                        ),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }
                            cur_mem.ptr_slots.insert((*obj, *off_val as u64), stored_pv);
                            cur_mem.written = store_written(
                                &cur_mem.written,
                                *obj,
                                &Term::bv_lit(*off_val, 64),
                                8,
                            );
                            continue;
                        }
                        return Err(LlvmError::Unsupported {
                            construct: "store of pointer to dynamic offset".to_string(),
                            line: 0,
                        });
                    }

                    let w = int_width(ty)?;
                    let bytes = w.div_ceil(8) as u64;
                    let vterm = operand_to_term(val, w, &ssa)?;

                    // Direct struct-field refcount store (`--obj->refcnt` / `++obj->refcnt` / `obj->refcnt = v`)
                    if let (Operand::Local(pname), PtrVal::Base { obj, off }) = (ptr, &pval) {
                        if refcount_field_ptrs.contains(pname) && tracked_objs.contains(obj) {
                            if let Some(meta) = mem.objects.get(obj) {
                                let oob_label = obligation_label(&func.name, bname, "store", "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label: oob_label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: oob_goal_for_size(off, &meta.size, bytes),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                            }
                            let cur_rc = cur_mem
                                .refcounts
                                .get(obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(1, 32));
                            let cur_fr = cur_mem
                                .freed
                                .get(obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(0, 1));
                            let emit_ctx = RefcountEmitCtx {
                                func_name: &func.name,
                                block_name: bname,
                                instr_label: "store",
                                hypotheses: &running_pc,
                                dbg_id,
                                source_line,
                            };
                            let step = match val {
                                Operand::Local(vn) => binop_step_dir.get(vn).copied().unwrap_or(0),
                                _ => 0,
                            };
                            let next_rc32 = coerce_bv_width(&vterm, w, 32);
                            match step.cmp(&0) {
                                std::cmp::Ordering::Less => {
                                    push_refcount_underflow_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                }
                                std::cmp::Ordering::Greater => {
                                    push_uaf_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                }
                                std::cmp::Ordering::Equal => {
                                    push_free_liveness_obligation(
                                        &emit_ctx,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                }
                            }
                            cur_mem.refcounts.insert(*obj, next_rc32);
                            cur_mem.mem = store_bytes(&cur_mem.mem, *obj, off, &vterm, bytes, w);
                            cur_mem.written = store_written(&cur_mem.written, *obj, off, bytes);
                            continue;
                        }
                    }

                    struct StoreLowerCtx<'a> {
                        func_name: &'a str,
                        bname: &'a str,
                        bytes: u64,
                        w: u32,
                        vterm: &'a Term,
                        dbg_id: Option<u64>,
                        source_line: Option<u32>,
                        mem: &'a MemCtx,
                        tracked_objs: &'a HashSet<u64>,
                    }

                    fn lower_store(
                        pval: &PtrVal,
                        ctx: &StoreLowerCtx<'_>,
                        path_cond: Formula,
                        running_pc: &[Formula],
                        cur_mem: &mut GlobalMemState,
                        shared_counter: &mut u64,
                        obligations: &mut Vec<Obligation>,
                    ) -> LlvmResult<()> {
                        match pval {
                            PtrVal::AliasedUnknown { .. } => {
                                obligations.push(Obligation {
                                    label: obligation_label(
                                        ctx.func_name,
                                        ctx.bname,
                                        "store",
                                        "IndirectCallAliasUnknown",
                                    ),
                                    kind: "IndirectCallAliasUnknown".to_string(),
                                    hypotheses: running_pc.to_vec(),
                                    goal: Formula::False,
                                    dbg_id: ctx.dbg_id,
                                    source_line: ctx.source_line,
                                });
                                let sid = *shared_counter;
                                *shared_counter += 1;
                                cur_mem.mem = Term::var(
                                    format!("{}.aliased_store_mem.{sid}", ctx.func_name),
                                    Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                                );
                                Ok(())
                            }
                            PtrVal::Base { obj, .. } if cur_mem.aliased_objs.contains(obj) => {
                                obligations.push(Obligation {
                                    label: obligation_label(
                                        ctx.func_name,
                                        ctx.bname,
                                        "store",
                                        "IndirectCallAliasUnknown",
                                    ),
                                    kind: "IndirectCallAliasUnknown".to_string(),
                                    hypotheses: running_pc.to_vec(),
                                    goal: Formula::False,
                                    dbg_id: ctx.dbg_id,
                                    source_line: ctx.source_line,
                                });
                                let sid = *shared_counter;
                                *shared_counter += 1;
                                cur_mem.mem = Term::var(
                                    format!("{}.aliased_store_mem.{sid}", ctx.func_name),
                                    Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                                );
                                Ok(())
                            }
                            PtrVal::Base { obj, off } => {
                                let meta = ctx.mem.objects.get(obj).ok_or_else(|| {
                                    LlvmError::Lowering {
                                        msg: format!("store to unknown object {obj}"),
                                    }
                                })?;
                                if ctx.tracked_objs.contains(obj) {
                                    let rc = cur_mem
                                        .refcounts
                                        .get(obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(1, 32));
                                    let fr = cur_mem
                                        .freed
                                        .get(obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(0, 1));
                                    let emit_ctx = RefcountEmitCtx {
                                        func_name: ctx.func_name,
                                        block_name: ctx.bname,
                                        instr_label: "store",
                                        hypotheses: running_pc,
                                        dbg_id: ctx.dbg_id,
                                        source_line: ctx.source_line,
                                    };
                                    push_uaf_obligation(&emit_ctx, &rc, &fr, obligations);
                                }
                                let label =
                                    obligation_label(ctx.func_name, ctx.bname, "store", "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.to_vec(),
                                        goal: oob_goal_for_size(off, &meta.size, ctx.bytes),
                                        dbg_id: ctx.dbg_id,
                                        source_line: ctx.source_line,
                                    });
                                }
                                let heap_ctx = HeapEmitCtx {
                                    func_name: ctx.func_name,
                                    block_name: ctx.bname,
                                    instr_label: "store",
                                    hypotheses: running_pc,
                                    dbg_id: ctx.dbg_id,
                                    source_line: ctx.source_line,
                                };
                                push_heap_write_obligations(
                                    &cur_mem.alloc_state,
                                    *obj,
                                    off,
                                    ctx.bytes,
                                    &heap_ctx,
                                    obligations,
                                );
                                let updated_m = store_bytes(
                                    &cur_mem.mem,
                                    *obj,
                                    off,
                                    ctx.vterm,
                                    ctx.bytes,
                                    ctx.w,
                                );
                                let updated_w =
                                    store_written(&cur_mem.written, *obj, off, ctx.bytes);

                                let (final_m, final_w) = if path_cond == Formula::True {
                                    (updated_m, updated_w)
                                } else {
                                    (
                                        Term::Ite(
                                            Box::new(path_cond.clone()),
                                            Box::new(updated_m),
                                            Box::new(cur_mem.mem.clone()),
                                        ),
                                        Term::Ite(
                                            Box::new(path_cond),
                                            Box::new(updated_w),
                                            Box::new(cur_mem.written.clone()),
                                        ),
                                    )
                                };
                                cur_mem.mem = final_m;
                                cur_mem.written = final_w;
                                Ok(())
                            }
                            PtrVal::Union {
                                cond,
                                true_ptr,
                                false_ptr,
                            } => {
                                let mut true_pc = running_pc.to_vec();
                                true_pc.push((**cond).clone());
                                let true_cond = if path_cond == Formula::True {
                                    (**cond).clone()
                                } else {
                                    Formula::and(vec![path_cond.clone(), (**cond).clone()])
                                };
                                lower_store(
                                    true_ptr,
                                    ctx,
                                    true_cond,
                                    &true_pc,
                                    cur_mem,
                                    shared_counter,
                                    obligations,
                                )?;

                                let not_cond = Formula::negate((**cond).clone());
                                let mut false_pc = running_pc.to_vec();
                                false_pc.push(not_cond.clone());
                                let false_cond = if path_cond == Formula::True {
                                    not_cond
                                } else {
                                    Formula::and(vec![path_cond, not_cond])
                                };
                                lower_store(
                                    false_ptr,
                                    ctx,
                                    false_cond,
                                    &false_pc,
                                    cur_mem,
                                    shared_counter,
                                    obligations,
                                )?;
                                Ok(())
                            }
                        }
                    }

                    let store_ctx = StoreLowerCtx {
                        func_name: &func.name,
                        bname,
                        bytes,
                        w,
                        vterm: &vterm,
                        dbg_id,
                        source_line,
                        mem,
                        tracked_objs: &tracked_objs,
                    };
                    lower_store(
                        &pval,
                        &store_ctx,
                        Formula::True,
                        &running_pc,
                        &mut cur_mem,
                        &mut shared_load_counter,
                        &mut obligations,
                    )?;
                    if has_taint_sink {
                        if let PtrVal::Base { obj, off } = &pval {
                            let drop_gep_taint = mutant!("M326", true, false)
                                && matches!(ptr, Operand::Local(pn) if gep_ptrs.contains(pn));
                            if !drop_gep_taint {
                                let val_tbit = match val {
                                    Operand::Local(vn) => ssa_taint
                                        .get(vn)
                                        .map(|(tb, _)| tb.clone())
                                        .unwrap_or_else(|| Term::bv_lit(0, 1)),
                                    _ => Term::bv_lit(0, 1),
                                };
                                if val_tbit != Term::bv_lit(0, 1)
                                    || cur_mem.taint_mem != mem.initial_mem.taint_mem
                                {
                                    cur_mem.taint_mem = store_taint_bytes(
                                        &cur_mem.taint_mem,
                                        *obj,
                                        off,
                                        &val_tbit,
                                        bytes,
                                    );
                                }
                            }
                        }
                    }
                }
                Inst::AtomicRmw {
                    op,
                    ptr,
                    ty,
                    val,
                    result,
                    ..
                } => {
                    let pval = operand_to_ptrval(ptr, &ssa, &mem.global_objs)?;
                    let w = int_width(ty)?;
                    let bytes = w.div_ceil(8) as u64;
                    let vterm = operand_to_term(val, w, &ssa)?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);

                    match &pval {
                        PtrVal::AliasedUnknown { .. } => {
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    result,
                                    "IndirectCallAliasUnknown",
                                ),
                                kind: "IndirectCallAliasUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                            let sid = shared_load_counter;
                            shared_load_counter += 1;
                            cur_mem.mem = Term::var(
                                format!("{}.aliased_rmw_mem.{sid}", func.name),
                                Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                            );
                            ssa.insert(
                                result.clone(),
                                Val::Bv(Term::var(
                                    format!("{}.{result}.aliased_rmw.{sid}", func.name),
                                    Sort::BitVec(w),
                                )),
                            );
                        }
                        PtrVal::Base { obj, .. } if cur_mem.aliased_objs.contains(obj) => {
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    result,
                                    "IndirectCallAliasUnknown",
                                ),
                                kind: "IndirectCallAliasUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                            let sid = shared_load_counter;
                            shared_load_counter += 1;
                            cur_mem.mem = Term::var(
                                format!("{}.aliased_rmw_mem.{sid}", func.name),
                                Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                            );
                            ssa.insert(
                                result.clone(),
                                Val::Bv(Term::var(
                                    format!("{}.{result}.aliased_rmw.{sid}", func.name),
                                    Sort::BitVec(w),
                                )),
                            );
                        }
                        PtrVal::Base { obj, off } => {
                            let meta = mem.objects.get(obj).ok_or_else(|| LlvmError::Lowering {
                                msg: format!("atomicrmw on unknown object {obj}"),
                            })?;
                            if mutant!("M118", false, true) {
                                obligations.push(Obligation {
                                    label: obligation_label(&func.name, bname, result, "Oob"),
                                    kind: "Oob".to_string(),
                                    hypotheses: running_pc.clone(),
                                    goal: oob_goal_for_size(off, &meta.size, bytes),
                                    dbg_id,
                                    source_line,
                                });
                            }
                            let is_rc_target = tracked_objs.contains(obj)
                                && (matches!(ptr, Operand::Local(p) if refcount_field_ptrs.contains(p))
                                    || *off == Term::bv_lit(0, 64));
                            if is_rc_target && matches!(op, AtomicRmwOp::Add | AtomicRmwOp::Sub) {
                                let cur_rc = cur_mem
                                    .refcounts
                                    .get(obj)
                                    .cloned()
                                    .unwrap_or_else(|| Term::bv_lit(1, 32));
                                let cur_fr = cur_mem
                                    .freed
                                    .get(obj)
                                    .cloned()
                                    .unwrap_or_else(|| Term::bv_lit(0, 1));
                                let emit_ctx = RefcountEmitCtx {
                                    func_name: &func.name,
                                    block_name: bname,
                                    instr_label: result,
                                    hypotheses: &running_pc,
                                    dbg_id,
                                    source_line,
                                };
                                let delta32 = coerce_bv_width(&vterm, w, 32);
                                let new_rc = if *op == AtomicRmwOp::Sub {
                                    push_refcount_underflow_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                    Term::BVSub(Box::new(cur_rc.clone()), Box::new(delta32))
                                } else {
                                    push_uaf_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                    Term::BVAdd(Box::new(cur_rc.clone()), Box::new(delta32))
                                };
                                cur_mem.refcounts.insert(*obj, new_rc);
                                ssa.insert(
                                    result.clone(),
                                    Val::Bv(coerce_bv_width(&cur_rc, 32, w)),
                                );
                            } else {
                                if !meta.is_param && !meta.is_global && mutant!("M119", false, true)
                                {
                                    obligations.push(Obligation {
                                        label: obligation_label(
                                            &func.name, bname, result, "Uninit",
                                        ),
                                        kind: "Uninit".to_string(),
                                        hypotheses: running_pc.clone(),
                                        goal: uninit_goal(&cur_mem.written, *obj, off, bytes),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                                let old_val = load_bytes(&cur_mem.mem, *obj, off, bytes, w);
                                let new_val = match op {
                                    AtomicRmwOp::Add => {
                                        Term::BVAdd(Box::new(old_val.clone()), Box::new(vterm))
                                    }
                                    AtomicRmwOp::Sub => {
                                        Term::BVSub(Box::new(old_val.clone()), Box::new(vterm))
                                    }
                                    AtomicRmwOp::Xchg => vterm,
                                    AtomicRmwOp::And => {
                                        Term::BVAnd(Box::new(old_val.clone()), Box::new(vterm))
                                    }
                                    AtomicRmwOp::Or => {
                                        Term::BVOr(Box::new(old_val.clone()), Box::new(vterm))
                                    }
                                    AtomicRmwOp::Xor => {
                                        Term::BVXor(Box::new(old_val.clone()), Box::new(vterm))
                                    }
                                };
                                cur_mem.mem =
                                    store_bytes(&cur_mem.mem, *obj, off, &new_val, bytes, w);
                                cur_mem.written = store_written(&cur_mem.written, *obj, off, bytes);
                                ssa.insert(result.clone(), Val::Bv(old_val));
                            }
                        }
                        PtrVal::Union { .. } => {
                            return Err(LlvmError::Unsupported {
                                construct: "atomicrmw on conditional pointer union".to_string(),
                                line: 0,
                            });
                        }
                    }
                }
                Inst::GetElementPtr {
                    inbounds,
                    ty,
                    base,
                    indices,
                    result,
                } => {
                    let base_pval = operand_to_ptrval(base, &ssa, &mem.global_objs)?;
                    let (delta, oobs) = gep_offset(ty, indices, module, &ssa)?;
                    let new_pval = base_pval.add_offset(&delta);
                    gep_ptrs.insert(result.clone());
                    if is_refcount_field_name(result) {
                        refcount_field_ptrs.insert(result.clone());
                    }
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);
                    // M120 drops the in-bounds gep obligation.
                    if mutant!("M120", false, *inbounds) {
                        if base_pval.is_aliased(&cur_mem.aliased_objs) {
                            obligations.push(Obligation {
                                label: obligation_label(
                                    &func.name,
                                    bname,
                                    result,
                                    "IndirectCallAliasUnknown",
                                ),
                                kind: "IndirectCallAliasUnknown".to_string(),
                                hypotheses: running_pc.clone(),
                                goal: Formula::False,
                                dbg_id,
                                source_line,
                            });
                        } else {
                            for g in oobs {
                                let label = obligation_label(&func.name, bname, result, "OobGep");
                                obligations.push(Obligation {
                                    label,
                                    kind: "OobGep".to_string(),
                                    hypotheses: running_pc.clone(),
                                    goal: g,
                                    dbg_id,
                                    source_line,
                                });
                            }
                        }
                    }
                    ssa.insert(result.clone(), Val::Ptr(new_pval));
                }
                Inst::Unsupported { .. } => {
                    // Rejected up front; unreachable here.
                    return Err(LlvmError::Lowering {
                        msg: "unsupported instruction reached lowering".to_string(),
                    });
                }
            }
        }

        // Record this block's output memory for joins at successor blocks.
        block_mem.insert(bname.clone(), cur_mem.clone());
        block_lock_out.insert(bname.clone(), (spinlock_held, locked_shared_reads));
    }

    let _ = shared_load_params;
    stack.pop();
    Ok((obligations, return_value))
}

/// Extracts the symbolic return `Term` of a small acyclic function (`< 50` blocks)
/// using already-computed bottom-up [`crate::summary::FunctionSummary`] contracts.
pub(crate) fn extract_function_return_term(
    func: &Function,
    module: &Module,
    summaries: &HashMap<String, crate::summary::FunctionSummary>,
) -> Option<Term> {
    let mut stack = Vec::new();
    let mut mem = MemCtx::default();
    let bv64 = Sort::BitVec(64);
    mem.initial_mem.mem = Term::var(
        format!("{}.summary.mem.0", func.name),
        Sort::array(bv64.clone(), Sort::BitVec(8)),
    );
    mem.initial_mem.written = Term::var(
        format!("{}.summary.written.0", func.name),
        Sort::array(bv64, Sort::BitVec(1)),
    );
    let (_obs, ret_opt) = lower_body(
        func,
        module,
        &mut stack,
        &mut mem,
        Some(summaries),
        &func.assumptions,
    )
    .ok()?;
    ret_opt
}

/// Lowers a single function using precomputed inter-procedural [`crate::summary::FunctionSummary`]
/// contracts and merged verification [`FunctionAssumptions`].
pub fn lower_function_with_config(
    func: &Function,
    module: &Module,
    summaries: &HashMap<String, crate::summary::FunctionSummary>,
    assumptions: &FunctionAssumptions,
) -> LlvmResult<LoweredFunction> {
    lower_function_inner(func, module, Some(summaries), assumptions)
}

/// Lowers a single function using precomputed inter-procedural [`crate::summary::FunctionSummary`]
/// contracts for same-module callees (`Primitive 4`).
pub fn lower_function_with_summaries(
    func: &Function,
    module: &Module,
    summaries: &HashMap<String, crate::summary::FunctionSummary>,
) -> LlvmResult<LoweredFunction> {
    lower_function_inner(func, module, Some(summaries), &func.assumptions)
}

/// Lowers a single function (inlining its same-file callees and emitting context-bounded
/// concurrency `DataRace` obligations when threads are spawned or declared).
pub fn lower_function(func: &Function, module: &Module) -> LlvmResult<LoweredFunction> {
    lower_function_inner(func, module, None, &func.assumptions)
}

fn lower_function_inner(
    func: &Function,
    module: &Module,
    summaries_opt: Option<&HashMap<String, crate::summary::FunctionSummary>>,
    assumptions: &FunctionAssumptions,
) -> LlvmResult<LoweredFunction> {
    let mut stack = Vec::new();
    let mut mem = MemCtx::default();
    let (mut obligations, _ret) = lower_body(
        func,
        module,
        &mut stack,
        &mut mem,
        summaries_opt,
        assumptions,
    )?;
    let (_thread_infos, race_obs) = crate::concurrency::generate_concurrency_obligations(
        func,
        module,
        crate::concurrency::DEFAULT_CTX_BOUND,
        crate::verify::DEFAULT_UNWIND_BOUND,
    )?;
    obligations.extend(race_obs);
    let mut params: Vec<ParamInfo> = Vec::new();
    for (pname, pty) in &func.params {
        match pty {
            Type::Int(w) => params.push(ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(*w),
            }),
            Type::Ptr if is_ptr_param_dereferenced(func, pname) => {
                params.push(ParamInfo {
                    name: format!("{}.{}.size", func.name, pname),
                    sort: Sort::BitVec(64),
                });
                if is_root_ptr_lifecycle_tracked(func, pname) {
                    params.push(ParamInfo {
                        name: format!("{}.{}.refcount", func.name, pname),
                        sort: Sort::BitVec(32),
                    });
                }
            }
            Type::Ptr => params.push(ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(64),
            }),
            _ => params.push(ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(0),
            }),
        }
    }
    Ok(LoweredFunction {
        name: func.name.clone(),
        params,
        obligations,
        unmodeled_reasons: Vec::new(),
    })
}

/// Lowers every function in a module.
pub fn lower_module(module: &Module) -> LlvmResult<Vec<LoweredFunction>> {
    module
        .functions
        .iter()
        .map(|f| lower_function(f, module))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use probare_ir::eval::{eval_term, ModelValue as Ev};

    fn byte_env() -> HashMap<String, Ev> {
        // A concrete empty byte array (default 0) standing in for fresh memory.
        let mut env = HashMap::new();
        env.insert("m".to_string(), Ev::Array(HashMap::new(), 0));
        env
    }

    /// Little-endian: byte 0 of a stored i32 is the least-significant byte.
    // SPEC: T8.R005
    #[test]
    fn store_bytes_is_little_endian() {
        let mem = Term::var("m", Sort::array(Sort::BitVec(64), Sort::BitVec(8)));
        let off = Term::bv_lit(0, 64);
        let val = Term::bv_lit(0x0102_0304u128, 32);
        let stored = store_bytes(&mem, 0, &off, &val, 4, 32);
        let byte0 = load_bytes(&stored, 0, &off, 1, 8);
        let env = byte_env();
        assert_eq!(eval_term(&byte0, &env).unwrap(), Ev::BitVec(0x04, 8));
    }

    /// load_bytes reconstructs the full word from little-endian bytes.
    #[test]
    fn load_bytes_roundtrip() {
        let mem = Term::var("m", Sort::array(Sort::BitVec(64), Sort::BitVec(8)));
        let off = Term::bv_lit(0, 64);
        let val = Term::bv_lit(0xdead_beefu128, 32);
        let stored = store_bytes(&mem, 0, &off, &val, 4, 32);
        let loaded = load_bytes(&stored, 0, &off, 4, 32);
        let env = byte_env();
        assert_eq!(
            eval_term(&loaded, &env).unwrap(),
            Ev::BitVec(0xdead_beef, 32)
        );
    }

    /// The Oob goal rejects accesses that would run past the object end.
    #[test]
    fn oob_goal_bounds() {
        let off = Term::bv_lit(0, 64);
        let ok = oob_goal(&off, 16, 4);
        assert_eq!(
            ok,
            Formula::BvULe(Box::new(off.clone()), Box::new(Term::bv_lit(12, 64)))
        );
        // bytes > size is always out of bounds.
        assert_eq!(oob_goal(&off, 2, 4), Formula::False);
    }
}
