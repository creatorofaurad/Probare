//! Lowering: CFG -> path conditions -> obligations in the logic IR (playbook T5).
//!
//! Each instruction with a definedness condition `Def(I)` in block `B` yields
//! the obligation `PC(B) => Def(I)` with label `<fn>:<block>:<instr>:<kind>`.
//! `unreachable` yields `PC(B) => false`. `llvm.assume(c)` conjoins `c` into
//! the path condition for everything after it. Calls to same-file non-recursive
//! functions are inlined by substitution.

use std::collections::HashMap;

use probare_core::mutant;
use probare_ir::predicates::{safe_index, to_twos_complement};
use probare_ir::{Formula, Sort, Term};

use crate::error::{LlvmError, LlvmResult};
use crate::ir::{
    size_and_align, BinOp, Block, Function, ICmpPred, Inst, Module, Operand, StructLayout, Type,
};
use crate::labels::obligation_label;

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

/// A lowered function: its obligations and parameter metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredFunction {
    /// Function name (no `@`).
    pub name: String,
    /// Parameters (for replay).
    pub params: Vec<ParamInfo>,
    /// Obligations (in source order).
    pub obligations: Vec<Obligation>,
}

/// A pointer representation supporting single concrete objects and conditional unions (PtrUnion).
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
        }
    }
}

/// An SSA value: a bit-vector term, a boolean (i1) formula, or a pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Bv(Term),
    Bool(Formula),
    /// A pointer into statically-allocated objects (T8 / PtrUnion).
    Ptr(PtrVal),
}

/// The single, monolithic memory state (Array(BitVec 64, BitVec 8)) and
/// written flags (Array(BitVec 64, BitVec 1)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalMemState {
    /// Global monolithic byte-addressed memory array.
    pub mem: Term,
    /// Global monolithic written-flags array.
    pub written: Term,
}

/// Size representation for a modeled memory object.
#[derive(Clone, Debug)]
enum ObjSize {
    /// Statically known allocation byte size (e.g. stack `alloca`).
    Fixed(u64),
    /// Symbolic 64-bit byte size for an unsized pointer parameter.
    Symbolic(Term),
}

/// Metadata for an allocated object: size and whether it originates from a pointer parameter.
#[derive(Clone, Debug)]
struct ObjMeta {
    size: ObjSize,
    is_param: bool,
}

/// The global memory context.
/// Memory addresses are 64-bit bitvectors: Concat(obj_id[32], offset[32]).
#[derive(Clone, Debug)]
struct MemCtx {
    objects: HashMap<u64, ObjMeta>,
    next_id: u64,
    initial_mem: GlobalMemState,
}

impl Default for MemCtx {
    fn default() -> Self {
        let bv64 = Sort::BitVec(64);
        Self {
            objects: HashMap::new(),
            next_id: 0,
            initial_mem: GlobalMemState {
                mem: Term::var("global.mem.0", Sort::array(bv64.clone(), Sort::BitVec(8))),
                written: Term::var("global.written.0", Sort::array(bv64, Sort::BitVec(1))),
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
                Val::Ptr { .. } => Err(LlvmError::Lowering {
                    msg: format!("expected bit-vector '%{name}', found pointer"),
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
                Val::Ptr { .. } => Err(LlvmError::Lowering {
                    msg: format!("expected boolean '%{name}', found pointer"),
                }),
            }
        }
        Operand::ConstBool(b) => Ok(if *b { Formula::True } else { Formula::False }),
        other => Err(LlvmError::Unsupported {
            construct: format!("boolean operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a pointer-typed operand to its `PtrVal`.
fn operand_to_ptrval(op: &Operand, ssa: &HashMap<String, Val>) -> LlvmResult<PtrVal> {
    match op {
        Operand::Local(name) => {
            let val = ssa.get(name).ok_or_else(|| LlvmError::Lowering {
                msg: format!("use of undefined SSA value '%{name}'"),
            })?;
            match val {
                Val::Ptr(pval) => Ok(pval.clone()),
                Val::Bv(_) => Err(LlvmError::Unsupported {
                    construct: format!("integer used as pointer '%{name}'"),
                    line: 0,
                }),
                Val::Bool(_) => Err(LlvmError::Lowering {
                    msg: format!("expected pointer '%{name}', found boolean"),
                }),
            }
        }
        Operand::ConstNull => Err(LlvmError::Unsupported {
            construct: "null pointer dereference (no object)".to_string(),
            line: 0,
        }),
        other => Err(LlvmError::Unsupported {
            construct: format!("pointer operand {other:?}"),
            line: 0,
        }),
    }
}

/// Converts a pointer-typed operand to its `(object id, byte offset)` pair.
/// Returns error if the pointer is an unresolved conditional union.
#[allow(dead_code)]
fn operand_to_ptr(op: &Operand, ssa: &HashMap<String, Val>) -> LlvmResult<(u64, Term)> {
    let pval = operand_to_ptrval(op, ssa)?;
    match pval {
        PtrVal::Base { obj, off } => Ok((obj, off)),
        PtrVal::Union { .. } => Err(LlvmError::Lowering {
            msg: "unresolved conditional pointer union in simple pointer context".to_string(),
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

/// Constant-folds or reduces Read-Over-Write (ROW) on SMT array terms.
fn simplify_select(mem: &Term, target_addr: &Term) -> Option<Term> {
    match mem {
        Term::Store(inner_m, store_addr, store_val) => {
            if **store_addr == *target_addr {
                Some((**store_val).clone())
            } else if let (Term::BitVecLit(sa, 64), Term::BitVecLit(ta, 64)) =
                (&**store_addr, target_addr)
            {
                if sa != ta {
                    simplify_select(inner_m, target_addr)
                } else {
                    Some((**store_val).clone())
                }
            } else {
                None
            }
        }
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

/// Determines whether pointer parameter `pname` (or any GEP/Phi/Select alias of it)
/// is ever dereferenced by a `load` or `store` in `func`.
fn is_ptr_param_dereferenced(func: &Function, pname: &str) -> bool {
    let mut aliases: std::collections::HashSet<String> = std::collections::HashSet::new();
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
                _ => {}
            }
        }
    }
    false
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

            Val::Bv(result)
        }
        Inst::ICmp {
            pred, ty, lhs, rhs, ..
        } => {
            let w = int_width(ty)?;
            let lt = operand_to_term(lhs, w, ssa)?;
            let rt = operand_to_term(rhs, w, ssa)?;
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
                let tp = operand_to_ptrval(t, ssa)?;
                let fp = operand_to_ptrval(f, ssa)?;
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
        | Inst::Assume { .. }
        | Inst::Alloca { .. }
        | Inst::Load { .. }
        | Inst::Store { .. }
        | Inst::GetElementPtr { .. }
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

/// Lowers a single function's body into obligations (excluding calls, which are
/// inlined by the caller of this function).
fn lower_body(
    func: &Function,
    module: &Module,
    stack: &mut Vec<String>,
    mem: &mut MemCtx,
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

    // Qualify parameter names to avoid capture across inlined functions.
    let mut ssa: HashMap<String, Val> = HashMap::new();
    let mut params: Vec<ParamInfo> = Vec::new();
    for (pname, pty) in &func.params {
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
                let obj_id = mem.fresh_param_object(sz_term);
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
            } else {
                let qname = format!("{}.{}", func.name, pname);
                ssa.insert(
                    pname.clone(),
                    Val::Bv(Term::var(qname.clone(), Sort::BitVec(64))),
                );
                params.push(ParamInfo {
                    name: qname,
                    sort: Sort::BitVec(64),
                });
            }
            continue;
        }
        let w = int_width(pty)?;
        let qname = format!("{}.{}", func.name, pname);
        ssa.insert(
            pname.clone(),
            Val::Bv(Term::var(qname.clone(), Sort::BitVec(w))),
        );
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

    // Pre-scan allocas (T8): assign each a fresh object up front so every block
    // sees a uniform object set for memory merging at CFG joins.
    let mut alloca_obj: HashMap<String, u64> = HashMap::new();
    for block in &func.blocks {
        for inst in &block.insts {
            if let Inst::Alloca { ty, result } = inst {
                let size = type_size(ty, module)?;
                let id = mem.fresh_object(size, &func.name);
                alloca_obj.insert(result.clone(), id);
            }
        }
    }

    // Current memory state threaded through the CFG; per-block output for joins.
    let mut cur_mem: GlobalMemState = mem.initial_mem.clone();
    let mut block_mem: HashMap<String, GlobalMemState> = HashMap::new();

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
        // (O(K) monolithic SMT array join).
        if bname != &entry {
            let preds = cfg.preds.get(bname).cloned().unwrap_or_default();
            let mut mem_term: Option<Term> = None;
            let mut wr_term: Option<Term> = None;
            for p in &preds {
                let ec = edge_cond
                    .get(&(p.clone(), bname.clone()))
                    .cloned()
                    .unwrap_or(Formula::False);
                let pred_mem = block_mem
                    .get(p)
                    .cloned()
                    .unwrap_or_else(|| mem.initial_mem.clone());
                mem_term = Some(match mem_term {
                    None => pred_mem.mem,
                    Some(rest) => {
                        Term::Ite(Box::new(ec.clone()), Box::new(pred_mem.mem), Box::new(rest))
                    }
                });
                wr_term = Some(match wr_term {
                    None => pred_mem.written,
                    Some(rest) => {
                        Term::Ite(Box::new(ec), Box::new(pred_mem.written), Box::new(rest))
                    }
                });
            }
            cur_mem = GlobalMemState {
                mem: mem_term.unwrap_or_else(|| mem.initial_mem.mem.clone()),
                written: wr_term.unwrap_or_else(|| mem.initial_mem.written.clone()),
            };
        }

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
                        let pv = operand_to_ptrval(val, &ssa)?;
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
        for inst in block.insts.iter() {
            match inst {
                Inst::Phi { .. } => continue,
                Inst::Assume { cond } => {
                    let cf = operand_to_bool(cond, &ssa)?;
                    running_pc.push(cf);
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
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

                    let callee_fn = module
                        .functions
                        .iter()
                        .find(|f| f.name == *callee)
                        .ok_or_else(|| LlvmError::Unsupported {
                            construct: format!("call to external function '@{callee}'"),
                            line: 0,
                        })?;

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
                    let (callee_obs, callee_ret) = lower_body(callee_fn, module, stack, mem)?;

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
                        let arg_term = operand_to_term(arg, w, &ssa)?;
                        let qname = format!("{}.{}", callee, pname);
                        subst.push((qname, arg_term));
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
                    let lowered = lower_inst(inst, &ssa, &func.name, bname, result)?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);
                    for (label, kind, goal) in lowered.obligations {
                        obligations.push(Obligation {
                            label,
                            kind,
                            hypotheses: running_pc.clone(),
                            goal,
                            dbg_id,
                            source_line,
                        });
                    }
                    ssa.insert(result.clone(), lowered.val);
                }
                Inst::Ret { value } => {
                    if let Some((v, ty)) = value {
                        let w = int_width(ty)?;
                        let t = operand_to_term(v, w, &ssa)?;
                        if return_set {
                            return_value = None; // multiple return blocks: ambiguous
                        } else {
                            return_value = Some(t);
                            return_set = true;
                        }
                    }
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
                Inst::Load { ty, ptr, result } => {
                    let pval = operand_to_ptrval(ptr, &ssa)?;
                    let w = int_width(ty)?;
                    let bytes = w.div_ceil(8) as u64;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);

                    #[allow(clippy::too_many_arguments)]
                    fn lower_load(
                        pval: &PtrVal,
                        func_name: &str,
                        bname: &str,
                        result: &str,
                        bytes: u64,
                        w: u32,
                        dbg_id: Option<u64>,
                        source_line: Option<u32>,
                        running_pc: &[Formula],
                        mem: &MemCtx,
                        cur_mem: &GlobalMemState,
                        obligations: &mut Vec<Obligation>,
                    ) -> LlvmResult<Term> {
                        match pval {
                            PtrVal::Base { obj, off } => {
                                let meta =
                                    mem.objects.get(obj).ok_or_else(|| LlvmError::Lowering {
                                        msg: format!("load from unknown object {obj}"),
                                    })?;
                                let label = obligation_label(func_name, bname, result, "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.to_vec(),
                                        goal: oob_goal_for_size(off, &meta.size, bytes),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                                if !meta.is_param {
                                    let label =
                                        obligation_label(func_name, bname, result, "Uninit");
                                    if mutant!("M119", false, true) {
                                        obligations.push(Obligation {
                                            label,
                                            kind: "Uninit".to_string(),
                                            hypotheses: running_pc.to_vec(),
                                            goal: uninit_goal(&cur_mem.written, *obj, off, bytes),
                                            dbg_id,
                                            source_line,
                                        });
                                    }
                                }
                                Ok(load_bytes(&cur_mem.mem, *obj, off, bytes, w))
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
                                    func_name,
                                    bname,
                                    result,
                                    bytes,
                                    w,
                                    dbg_id,
                                    source_line,
                                    &true_pc,
                                    mem,
                                    cur_mem,
                                    obligations,
                                )?;

                                let mut false_pc = running_pc.to_vec();
                                false_pc.push(Formula::negate((**cond).clone()));
                                let val_false = lower_load(
                                    false_ptr,
                                    func_name,
                                    bname,
                                    result,
                                    bytes,
                                    w,
                                    dbg_id,
                                    source_line,
                                    &false_pc,
                                    mem,
                                    cur_mem,
                                    obligations,
                                )?;

                                Ok(Term::Ite(
                                    cond.clone(),
                                    Box::new(val_true),
                                    Box::new(val_false),
                                ))
                            }
                        }
                    }

                    let loaded_val = lower_load(
                        &pval,
                        &func.name,
                        bname,
                        result,
                        bytes,
                        w,
                        dbg_id,
                        source_line,
                        &running_pc,
                        mem,
                        &cur_mem,
                        &mut obligations,
                    )?;
                    ssa.insert(result.clone(), Val::Bv(loaded_val));
                }
                Inst::Store { ty, val, ptr } => {
                    let pval = operand_to_ptrval(ptr, &ssa)?;
                    let w = int_width(ty)?;
                    let bytes = w.div_ceil(8) as u64;
                    let vterm = operand_to_term(val, w, &ssa)?;
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, "store");

                    #[allow(clippy::too_many_arguments)]
                    fn lower_store(
                        pval: &PtrVal,
                        func_name: &str,
                        bname: &str,
                        bytes: u64,
                        w: u32,
                        vterm: &Term,
                        dbg_id: Option<u64>,
                        source_line: Option<u32>,
                        path_cond: Formula,
                        running_pc: &[Formula],
                        mem: &MemCtx,
                        cur_mem: &mut GlobalMemState,
                        obligations: &mut Vec<Obligation>,
                    ) -> LlvmResult<()> {
                        match pval {
                            PtrVal::Base { obj, off } => {
                                let meta =
                                    mem.objects.get(obj).ok_or_else(|| LlvmError::Lowering {
                                        msg: format!("store to unknown object {obj}"),
                                    })?;
                                let label = obligation_label(func_name, bname, "store", "Oob");
                                if mutant!("M118", false, true) {
                                    obligations.push(Obligation {
                                        label,
                                        kind: "Oob".to_string(),
                                        hypotheses: running_pc.to_vec(),
                                        goal: oob_goal_for_size(off, &meta.size, bytes),
                                        dbg_id,
                                        source_line,
                                    });
                                }
                                let updated_m =
                                    store_bytes(&cur_mem.mem, *obj, off, vterm, bytes, w);
                                let updated_w = store_written(&cur_mem.written, *obj, off, bytes);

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
                                    func_name,
                                    bname,
                                    bytes,
                                    w,
                                    vterm,
                                    dbg_id,
                                    source_line,
                                    true_cond,
                                    &true_pc,
                                    mem,
                                    cur_mem,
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
                                    func_name,
                                    bname,
                                    bytes,
                                    w,
                                    vterm,
                                    dbg_id,
                                    source_line,
                                    false_cond,
                                    &false_pc,
                                    mem,
                                    cur_mem,
                                    obligations,
                                )?;
                                Ok(())
                            }
                        }
                    }

                    lower_store(
                        &pval,
                        &func.name,
                        bname,
                        bytes,
                        w,
                        &vterm,
                        dbg_id,
                        source_line,
                        Formula::True,
                        &running_pc,
                        mem,
                        &mut cur_mem,
                        &mut obligations,
                    )?;
                }
                Inst::GetElementPtr {
                    inbounds,
                    ty,
                    base,
                    indices,
                    result,
                } => {
                    let base_pval = operand_to_ptrval(base, &ssa)?;
                    let (delta, oobs) = gep_offset(ty, indices, module, &ssa)?;
                    let new_pval = base_pval.add_offset(&delta);
                    let (dbg_id, source_line) = lookup_inst_dbg(func, module, bname, result);
                    // M120 drops the in-bounds gep obligation.
                    if mutant!("M120", false, *inbounds) {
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
    }

    stack.pop();
    Ok((obligations, return_value))
}

/// Lowers a single function (inlining its same-file callees).
pub fn lower_function(func: &Function, module: &Module) -> LlvmResult<LoweredFunction> {
    let mut stack = Vec::new();
    let mut mem = MemCtx::default();
    let (obligations, _ret) = lower_body(func, module, &mut stack, &mut mem)?;
    let params: Vec<ParamInfo> = func
        .params
        .iter()
        .map(|(pname, pty)| match pty {
            Type::Int(w) => ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(*w),
            },
            Type::Ptr if is_ptr_param_dereferenced(func, pname) => ParamInfo {
                name: format!("{}.{}.size", func.name, pname),
                sort: Sort::BitVec(64),
            },
            Type::Ptr => ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(64),
            },
            _ => ParamInfo {
                name: format!("{}.{}", func.name, pname),
                sort: Sort::BitVec(0),
            },
        })
        .collect();
    Ok(LoweredFunction {
        name: func.name.clone(),
        params,
        obligations,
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
