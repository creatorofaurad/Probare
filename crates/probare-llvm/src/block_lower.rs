//! Basic-block-level CFG lowering for directed hybrid fuzzing (`probare-fuzz`).
//!
//! Memory-Hardened Linear-Space Tseitin Encoding:
//! Naive inline path-condition substitution (`entry_pc(B) = Or(pred_1, pred_2)`)
//! clones predecessor ASTs across every CFG diamond, causing $\Theta(2^D)$ heap
//! blowup (~15+ GB RSS at $D \approx 28$ unrolled diamonds in nested loops).
//!
//! This module encodes CFG reachability and SSA join values in strictly
//! **$\Theta(|V| + |E|)$ space and time** using Tseitin variables:
//! - Each block $i$ defines `__blk_i <=> Or(incoming_edge_vars)`.
//! - Each edge $(p \to s)$ defines `__edge_p_s <=> (__exit_p /\ branch_guard)`.
//! - Non-leaf SSA integer expressions (`Phi`, `BinOp`, `Select`, casts, `bswap`)
//!   and `ICmp` predicates bind flat SSA variables (`__ssa.*`, `__cmp.*`),
//!   eliminating expression-tree duplication across fanout uses.
//! - Monolithic `Array(64, 8)` memory joins are omitted entirely when a function
//!   contains zero local `alloca` buffers.

use std::collections::{BTreeMap, HashMap, HashSet};

use probare_ir::predicates::{safe_index, to_twos_complement};
use probare_ir::{AllocatorState, Formula, Sort, Term};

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
use crate::lower::{Obligation, ParamInfo};
use crate::refcount::{
    classify_alloc_call, classify_free_call, classify_refcount_call, infer_slab_object_size,
    push_free_liveness_obligation, push_refcount_underflow_obligation, push_uaf_obligation,
    AllocSpec, RefcountCallKind, RefcountEmitCtx,
};

/// A topological Tseitin definition emitted during linear-space CFG lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TseitinDef {
    /// Boolean equivalence `var <=> rhs`.
    BoolDef {
        /// Tseitin boolean variable name.
        var: String,
        /// Defining boolean formula (referencing only earlier variables).
        rhs: Formula,
    },
    /// Bit-vector equality `var == rhs`.
    BvDef {
        /// Tseitin bit-vector variable name.
        var: String,
        /// Bit width of `var`.
        width: u32,
        /// Defining bit-vector term (referencing only earlier variables).
        rhs: Term,
    },
    /// General-sort (e.g. `Array(BV64, BV8)`) term equality `var == rhs` preventing
    /// $\Theta(2^D)$ `Term::Ite` memory-array tree blowup across CFG diamonds.
    TermDef {
        /// Tseitin term variable name.
        var: String,
        /// Sort of `var`.
        sort: Sort,
        /// Defining term (referencing only earlier Tseitin variables).
        rhs: Term,
    },
}

impl TseitinDef {
    /// Converts this definition into a flat logic-IR [`Formula`].
    pub fn to_formula(&self) -> Formula {
        match self {
            TseitinDef::BoolDef { var, rhs } => {
                Formula::Iff(Box::new(Formula::Var(var.clone())), Box::new(rhs.clone()))
            }
            TseitinDef::BvDef { var, width, rhs } => {
                Formula::eq(Term::var(var.clone(), Sort::BitVec(*width)), rhs.clone())
            }
            TseitinDef::TermDef { var, sort, rhs } => {
                Formula::eq(Term::var(var.clone(), sort.clone()), rhs.clone())
            }
        }
    }
}

/// Per-basic-block symbolic verification summary for directed fuzzing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredBlock {
    /// Basic block label in the (unrolled) CFG.
    pub name: String,
    /// Topological index in the CFG.
    pub block_index: usize,
    /// Predecessor block labels.
    pub predecessors: Vec<String>,
    /// Successor block labels.
    pub successors: Vec<String>,
    /// Linear-space path condition `PC(B)` (conjunction of prefix Tseitin defs + `__blk_i`).
    pub entry_pc: Formula,
    /// Path condition variable/formula at block exit (including `llvm.assume` guards in `B`).
    pub exit_pc: Formula,
    /// Human-readable summary of the incoming branch guard, if conditional.
    pub guard_description: Option<String>,
    /// Safety obligations originating inside this block (excluding `Unwind`).
    pub obligations: Vec<Obligation>,
    /// Whether this block terminates in (or contains) a loop `Unwind` assertion.
    pub has_unwind: bool,
    /// If `Some`, explains why this block has unmodeled semantics that prevent
    /// proving local safety when `entry_pc` is satisfiable.
    pub unmodeled_reason: Option<String>,
}

/// Whole-function block-level lowering output for `probare-fuzz`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredCfg {
    /// Function name (without `@`).
    pub name: String,
    /// Scalar function parameters in declaration order.
    pub params: Vec<ParamInfo>,
    /// Additional symbolic variables introduced for external memory reads, in
    /// deterministic discovery order.
    pub symbolic_vars: Vec<ParamInfo>,
    /// Ordered topological Tseitin definitions across the entire function,
    /// enabling $O(|V| + |E|)$ forward concrete evaluation without an SMT solver.
    pub tseitin_defs: Vec<TseitinDef>,
    /// Lowered basic blocks in topological order.
    pub blocks: Vec<LoweredBlock>,
}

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

    fn primary_obj(&self) -> u64 {
        match self {
            PtrVal::Base { obj, .. } => *obj,
            PtrVal::Union { true_ptr, .. } => true_ptr.primary_obj(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Bv(Term, u32),
    Bool(Formula),
    Ptr(PtrVal),
    Tuple(Vec<Val>),
}

fn ptrval_to_addr(pv: &PtrVal) -> Term {
    match pv {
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
    }
}

#[derive(Clone, Debug)]
struct ObjInfo {
    size: u64,
    is_external: bool,
    tag: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GlobalMemState {
    mem: Term,
    written: Term,
    refcounts: BTreeMap<u64, Term>,
    freed: BTreeMap<u64, Term>,
    alloc_state: AllocatorState,
}

struct FuzzMemCtx {
    objects: HashMap<u64, ObjInfo>,
    next_id: u64,
    initial_mem: GlobalMemState,
    ext_generation: HashMap<u64, u64>,
    ext_read_memo: HashMap<(u64, u64, Term, u32), Term>,
    symbolic_vars: Vec<ParamInfo>,
    seen_sym_names: HashSet<String>,
    tseitin_defs: Vec<TseitinDef>,
    tseitin_formulas: Vec<Formula>,
    next_tseitin_id: usize,
}

impl FuzzMemCtx {
    fn new() -> Self {
        let bv64 = Sort::BitVec(64);
        Self {
            objects: HashMap::new(),
            next_id: 0,
            initial_mem: GlobalMemState {
                mem: Term::var("global.mem.0", Sort::array(bv64.clone(), Sort::BitVec(8))),
                written: Term::var("global.written.0", Sort::array(bv64, Sort::BitVec(1))),
                refcounts: BTreeMap::new(),
                freed: BTreeMap::new(),
                alloc_state: new_function_allocator(),
            },
            ext_generation: HashMap::new(),
            ext_read_memo: HashMap::new(),
            symbolic_vars: Vec::new(),
            seen_sym_names: HashSet::new(),
            tseitin_defs: Vec::new(),
            tseitin_formulas: Vec::new(),
            next_tseitin_id: 0,
        }
    }

    fn sanitize_ident(raw: &str) -> String {
        raw.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn bind_bool_def(&mut self, prefix: &str, rhs: Formula) -> Formula {
        if matches!(rhs, Formula::True | Formula::False | Formula::Var(_)) {
            return rhs;
        }
        let id = self.next_tseitin_id;
        self.next_tseitin_id += 1;
        let var = format!("__tbool.{}.{id}", Self::sanitize_ident(prefix));
        let def = TseitinDef::BoolDef {
            var: var.clone(),
            rhs,
        };
        self.tseitin_formulas.push(def.to_formula());
        self.tseitin_defs.push(def);
        Formula::Var(var)
    }

    fn bind_bv_def(&mut self, prefix: &str, rhs: Term, width: u32) -> Term {
        if matches!(
            rhs,
            Term::Var(_, _) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) | Term::BoolLit(_)
        ) {
            return rhs;
        }
        let id = self.next_tseitin_id;
        self.next_tseitin_id += 1;
        let var = format!("__tbv.{}.{id}", Self::sanitize_ident(prefix));
        let def = TseitinDef::BvDef {
            var: var.clone(),
            width,
            rhs,
        };
        self.tseitin_formulas.push(def.to_formula());
        self.tseitin_defs.push(def);
        Term::var(var, Sort::BitVec(width))
    }

    fn bind_term_def(&mut self, prefix: &str, rhs: Term, sort: Sort) -> Term {
        if matches!(
            rhs,
            Term::Var(_, _) | Term::BitVecLit(_, _) | Term::BigBitVecLit(_, _) | Term::BoolLit(_)
        ) {
            return rhs;
        }
        let id = self.next_tseitin_id;
        self.next_tseitin_id += 1;
        let var = format!("__tterm.{}.{id}", Self::sanitize_ident(prefix));
        let def = TseitinDef::TermDef {
            var: var.clone(),
            sort: sort.clone(),
            rhs,
        };
        self.tseitin_formulas.push(def.to_formula());
        self.tseitin_defs.push(def);
        Term::var(var, sort)
    }

    fn snapshot_hypotheses(&self, active_pc: &Formula) -> Vec<Formula> {
        let mut hyps = Vec::with_capacity(self.tseitin_formulas.len() + 1);
        hyps.extend(self.tseitin_formulas.iter().cloned());
        if *active_pc != Formula::True {
            hyps.push(active_pc.clone());
        }
        hyps
    }

    fn snapshot_pc_formula(&self, active_pc: &Formula) -> Formula {
        if *active_pc == Formula::False {
            return Formula::False;
        }
        let hyps = self.snapshot_hypotheses(active_pc);
        if hyps.is_empty() {
            Formula::True
        } else if hyps.len() == 1 {
            hyps[0].clone()
        } else {
            Formula::And(hyps)
        }
    }

    fn fresh_local(&mut self, size: u64, tag: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjInfo {
                size,
                is_external: false,
                tag,
            },
        );
        id
    }

    fn fresh_external(&mut self, tag: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjInfo {
                size: 0x1_0000,
                is_external: true,
                tag,
            },
        );
        self.ext_generation.insert(id, 0);
        id
    }

    fn fresh_sym_bv(&mut self, func_name: &str, hint: &str, width: u32) -> Term {
        let sanitized = Self::sanitize_ident(hint);
        let base = format!("sym.{func_name}.{sanitized}");
        let mut candidate = base.clone();
        let mut idx = 1u32;
        while self.seen_sym_names.contains(&candidate) {
            candidate = format!("{base}_{idx}");
            idx += 1;
        }
        self.seen_sym_names.insert(candidate.clone());
        let sort = Sort::BitVec(width);
        self.symbolic_vars.push(ParamInfo {
            name: candidate.clone(),
            sort: sort.clone(),
        });
        Term::var(candidate, sort)
    }

    fn read_external(
        &mut self,
        func_name: &str,
        obj: u64,
        off: &Term,
        hint: &str,
        width: u32,
    ) -> Term {
        let gen = self.ext_generation.get(&obj).copied().unwrap_or(0);
        let key = (obj, gen, off.clone(), width);
        if let Some(existing) = self.ext_read_memo.get(&key) {
            return existing.clone();
        }
        let tag = self
            .objects
            .get(&obj)
            .map(|o| o.tag.clone())
            .unwrap_or_else(|| format!("ext{obj}"));
        let full_hint = format!("{tag}_{hint}");
        let term = self.fresh_sym_bv(func_name, &full_hint, width);
        self.ext_read_memo.insert(key, term.clone());
        term
    }

    fn bump_external_gen(&mut self, obj: u64) {
        let e = self.ext_generation.entry(obj).or_insert(0);
        *e += 1;
    }
}

fn bv_add64(a: &Term, b: &Term) -> Term {
    if let (Term::BitVecLit(va, 64), Term::BitVecLit(vb, 64)) = (a, b) {
        return Term::bv_lit(va.wrapping_add(*vb) & 0xffff_ffff_ffff_ffff, 64);
    }
    if matches!(a, Term::BitVecLit(0, 64)) {
        return b.clone();
    }
    if matches!(b, Term::BitVecLit(0, 64)) {
        return a.clone();
    }
    Term::BVAdd(Box::new(a.clone()), Box::new(b.clone()))
}

fn bv_mul64(a: &Term, b: &Term) -> Term {
    if let (Term::BitVecLit(va, 64), Term::BitVecLit(vb, 64)) = (a, b) {
        return Term::bv_lit(va.wrapping_mul(*vb) & 0xffff_ffff_ffff_ffff, 64);
    }
    if matches!(a, Term::BitVecLit(0, 64)) || matches!(b, Term::BitVecLit(0, 64)) {
        return Term::bv_lit(0, 64);
    }
    if matches!(b, Term::BitVecLit(1, 64)) {
        return a.clone();
    }
    Term::BVMul(Box::new(a.clone()), Box::new(b.clone()))
}

fn sext_to_64(t: &Term, w: u32) -> Term {
    if let Term::BitVecLit(val, cur_w) = t {
        let sign_bit = if *cur_w > 0 {
            (val >> (*cur_w - 1)) & 1
        } else {
            0
        };
        let extended = if sign_bit == 1 && *cur_w < 64 {
            let mask = (1u128 << (64 - *cur_w)) - 1;
            (mask << *cur_w) | val
        } else {
            *val
        };
        return Term::bv_lit(extended & 0xffff_ffff_ffff_ffff, 64);
    }
    match w.cmp(&64) {
        std::cmp::Ordering::Equal => t.clone(),
        std::cmp::Ordering::Greater => Term::Extract(63, 0, Box::new(t.clone())),
        std::cmp::Ordering::Less => Term::SignExtend(64 - w, Box::new(t.clone())),
    }
}

fn make_addr(obj: u64, off: &Term) -> Term {
    if let Term::BitVecLit(v, _) = off {
        let addr = ((obj as u128) << 32) | (*v & 0xffff_ffff);
        return Term::bv_lit(addr, 64);
    }
    let obj_bv = Term::bv_lit(obj as u128, 32);
    let off_32 = Term::Extract(31, 0, Box::new(off.clone()));
    Term::BVConcat(Box::new(obj_bv), Box::new(off_32))
}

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

fn load_bytes(mem: &Term, obj: u64, off: &Term, bytes: u64, width: u32) -> Term {
    let mut acc: Option<Term> = None;
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        let byte = simplify_select(mem, &addr)
            .unwrap_or_else(|| Term::Select(Box::new(mem.clone()), Box::new(addr)));
        let ext = match width.cmp(&8) {
            std::cmp::Ordering::Greater => Term::ZeroExtend(width - 8, Box::new(byte)),
            std::cmp::Ordering::Less => Term::Extract(width - 1, 0, Box::new(byte)),
            std::cmp::Ordering::Equal => byte,
        };
        let shifted = if i == 0 || width <= 8 {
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

fn store_bytes(mem: &Term, obj: u64, off: &Term, value: &Term, bytes: u64, width: u32) -> Term {
    let mut m = mem.clone();
    for i in 0..bytes {
        let byte = match width.cmp(&8) {
            std::cmp::Ordering::Equal => value.clone(),
            std::cmp::Ordering::Less => Term::ZeroExtend(8 - width, Box::new(value.clone())),
            std::cmp::Ordering::Greater => {
                Term::Extract((8 * i + 7) as u32, (8 * i) as u32, Box::new(value.clone()))
            }
        };
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        m = Term::Store(Box::new(m), Box::new(addr), Box::new(byte));
    }
    m
}

fn store_written(written: &Term, obj: u64, off: &Term, bytes: u64) -> Term {
    let mut w = written.clone();
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_addr(obj, &byte_off);
        w = Term::Store(Box::new(w), Box::new(addr), Box::new(Term::bv_lit(1, 1)));
    }
    w
}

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

fn bswap_term(x: &Term, width: u32) -> Option<Term> {
    if width == 8 {
        return Some(x.clone());
    }
    if width % 8 != 0 || width == 0 {
        return None;
    }
    let num_bytes = width / 8;
    let mut acc: Option<Term> = None;
    for b in (0..num_bytes).rev() {
        let hi = b * 8 + 7;
        let lo = b * 8;
        let slice = Term::Extract(hi, lo, Box::new(x.clone()));
        acc = Some(match acc {
            None => slice,
            Some(msb_so_far) => Term::BVConcat(Box::new(slice), Box::new(msb_so_far)),
        });
    }
    acc
}

fn type_size_lenient(ty: &Type, module: &Module) -> u64 {
    match ty {
        Type::Array(n, elem) => n.saturating_mul(type_size_lenient(elem, module)),
        Type::Other(name) => module
            .structs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, l)| l.size.max(1))
            .unwrap_or(8),
        _ => size_and_align(ty).map(|(s, _)| s).unwrap_or(8),
    }
}

fn int_width_opt(ty: &Type) -> Option<u32> {
    match ty {
        Type::Int(w) if (1..=1026).contains(w) => Some(*w),
        Type::Ptr => Some(64),
        _ => None,
    }
}

fn coerce_bv_width(t: Term, cur_w: u32, target_w: u32) -> Term {
    match cur_w.cmp(&target_w) {
        std::cmp::Ordering::Equal => t,
        std::cmp::Ordering::Less => Term::ZeroExtend(target_w - cur_w, Box::new(t)),
        std::cmp::Ordering::Greater => Term::Extract(target_w - 1, 0, Box::new(t)),
    }
}

fn operand_to_term_fuzz(
    op: &Operand,
    width: u32,
    func_name: &str,
    ssa: &mut HashMap<String, Val>,
    mem: &mut FuzzMemCtx,
) -> Term {
    match op {
        Operand::Local(name) => {
            if let Some(val) = ssa.get(name).cloned() {
                match val {
                    Val::Bv(t, w) => coerce_bv_width(t, w, width),
                    Val::Bool(f) => {
                        let b1 = Term::Ite(
                            Box::new(f),
                            Box::new(Term::bv_lit(1, 1)),
                            Box::new(Term::bv_lit(0, 1)),
                        );
                        let coerced = coerce_bv_width(b1, 1, width);
                        mem.bind_bv_def(name, coerced, width)
                    }
                    Val::Ptr(pv) => {
                        let addr = ptrval_to_addr(&pv);
                        coerce_bv_width(addr, 64, width)
                    }
                    Val::Tuple(_) => mem.fresh_sym_bv(func_name, name, width),
                }
            } else {
                let sym = mem.fresh_sym_bv(func_name, name, width);
                ssa.insert(name.clone(), Val::Bv(sym.clone(), width));
                sym
            }
        }
        Operand::ConstInt(v) => Term::bv_lit(to_twos_complement(*v, width), width),
        Operand::ConstBigInt(s) => match probare_ir::BigBv::parse_str(s, width) {
            Ok(bv) => Term::big_bv_lit(bv, width),
            Err(_) => Term::bv_lit(0, width),
        },
        Operand::ConstBool(b) => Term::bv_lit(if *b { 1 } else { 0 }, width),
        Operand::ConstNull => Term::bv_lit(0, width),
        _ => mem.fresh_sym_bv(func_name, "const_unmodeled", width),
    }
}

fn operand_to_bool_fuzz(
    op: &Operand,
    func_name: &str,
    ssa: &mut HashMap<String, Val>,
    mem: &mut FuzzMemCtx,
) -> Formula {
    match op {
        Operand::Local(name) => {
            if let Some(Val::Bool(f)) = ssa.get(name) {
                return f.clone();
            }
            let t = operand_to_term_fuzz(op, 1, func_name, ssa, mem);
            Formula::eq(t, Term::bv_lit(1, 1))
        }
        Operand::ConstBool(b) => {
            if *b {
                Formula::True
            } else {
                Formula::False
            }
        }
        Operand::ConstInt(v) => {
            if (*v & 1) != 0 {
                Formula::True
            } else {
                Formula::False
            }
        }
        _ => {
            let t = mem.fresh_sym_bv(func_name, "cond", 1);
            Formula::eq(t, Term::bv_lit(1, 1))
        }
    }
}

fn operand_to_ptrval_fuzz(
    op: &Operand,
    ssa: &mut HashMap<String, Val>,
    mem: &mut FuzzMemCtx,
    global_objs: &mut HashMap<String, u64>,
) -> (PtrVal, bool) {
    match op {
        Operand::Local(name) => {
            if let Some(Val::Ptr(pv)) = ssa.get(name) {
                return (pv.clone(), false);
            }
            if let Some(gname) = name.strip_prefix("__global_") {
                let id = *global_objs
                    .entry(gname.to_string())
                    .or_insert_with(|| mem.fresh_external(format!("global_{gname}")));
                let pv = PtrVal::Base {
                    obj: id,
                    off: Term::bv_lit(0, 64),
                };
                ssa.insert(name.clone(), Val::Ptr(pv.clone()));
                return (pv, false);
            }
            let id = mem.fresh_external(format!("ptr_{name}"));
            let pv = PtrVal::Base {
                obj: id,
                off: Term::bv_lit(0, 64),
            };
            ssa.insert(name.clone(), Val::Ptr(pv.clone()));
            (pv, true)
        }
        Operand::ConstNull => {
            let id = mem.fresh_external("null_ptr".to_string());
            (
                PtrVal::Base {
                    obj: id,
                    off: Term::bv_lit(0, 64),
                },
                true,
            )
        }
        Operand::Global(gname) => {
            let id = *global_objs
                .entry(gname.clone())
                .or_insert_with(|| mem.fresh_external(format!("global_{gname}")));
            (
                PtrVal::Base {
                    obj: id,
                    off: Term::bv_lit(0, 64),
                },
                false,
            )
        }
        _ => {
            let id = mem.fresh_external("anon_ptr".to_string());
            (
                PtrVal::Base {
                    obj: id,
                    off: Term::bv_lit(0, 64),
                },
                true,
            )
        }
    }
}

fn gep_offset_fuzz(
    ty: &Type,
    indices: &[(Operand, Type)],
    module: &Module,
    func_name: &str,
    ssa: &mut HashMap<String, Val>,
    mem: &mut FuzzMemCtx,
    is_local_base: bool,
) -> (Term, Vec<Formula>, Option<String>) {
    let mut offset = Term::bv_lit(0, 64);
    let mut oob = Vec::new();
    let mut iter = indices.iter();
    let Some((i0, i0ty)) = iter.next() else {
        return (offset, oob, Some("gep_no_indices".to_string()));
    };
    let i0w = int_width_opt(i0ty).unwrap_or(64);
    let i0term = operand_to_term_fuzz(i0, i0w, func_name, ssa, mem);
    let i064 = sext_to_64(&i0term, i0w);
    let total = type_size_lenient(ty, module);
    offset = bv_add64(&offset, &bv_mul64(&i064, &Term::bv_lit(total as u128, 64)));

    let mut cur = ty.clone();
    for (idx_op, idx_ty) in iter {
        let idxw = int_width_opt(idx_ty).unwrap_or(64);
        let idx = operand_to_term_fuzz(idx_op, idxw, func_name, ssa, mem);
        let idx64 = sext_to_64(&idx, idxw);
        match &cur {
            Type::Array(n, elem) => {
                let esz = type_size_lenient(elem, module);
                if is_local_base && *n > 0 {
                    oob.push(safe_index(idx.clone(), *n, true, idxw));
                }
                offset = bv_add64(&offset, &bv_mul64(&idx64, &Term::bv_lit(esz as u128, 64)));
                cur = (**elem).clone();
            }
            Type::Other(name) => {
                let layout_opt: Option<&StructLayout> = module
                    .structs
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, l)| l);
                if let (Some(layout), Operand::ConstInt(k)) = (layout_opt, idx_op) {
                    if *k >= 0 {
                        if let Some((fty, foff)) = layout.fields.get(*k as usize) {
                            offset = bv_add64(&offset, &Term::bv_lit(*foff as u128, 64));
                            cur = fty.clone();
                            continue;
                        }
                    }
                }
                let bound_off = mem.bind_bv_def("gep_off", offset, 64);
                return (
                    bound_off,
                    oob,
                    Some(format!("gep_unmodeled_struct_field:{name}")),
                );
            }
            _ => {
                let sz = type_size_lenient(&cur, module);
                offset = bv_add64(&offset, &bv_mul64(&idx64, &Term::bv_lit(sz as u128, 64)));
            }
        }
    }

    let bound_off = mem.bind_bv_def("gep_off", offset, 64);
    (bound_off, oob, None)
}

fn simplify_conjuncts(formulas: &[Formula]) -> Formula {
    let mut flat = Vec::new();
    for f in formulas {
        if *f == Formula::False {
            return Formula::False;
        }
        if *f != Formula::True && !flat.contains(f) {
            flat.push(f.clone());
        }
    }
    if flat.is_empty() {
        Formula::True
    } else if flat.len() == 1 {
        flat.remove(0)
    } else {
        Formula::And(flat)
    }
}

fn simplify_disjuncts(formulas: &[Formula]) -> Formula {
    let mut flat = Vec::new();
    for f in formulas {
        if *f == Formula::True {
            return Formula::True;
        }
        if *f != Formula::False && !flat.contains(f) {
            flat.push(f.clone());
        }
    }
    if flat.is_empty() {
        Formula::False
    } else if flat.len() == 1 {
        flat.remove(0)
    } else {
        Formula::Or(flat)
    }
}

fn describe_guard(cond_op: &Operand, negated: bool, dst: &str) -> String {
    let raw = match cond_op {
        Operand::Local(s) => format!("%{s}"),
        Operand::ConstBool(b) => b.to_string(),
        Operand::ConstInt(v) => v.to_string(),
        other => format!("{other:?}"),
    };
    if negated {
        format!("!({raw}) -> %{dst}")
    } else {
        format!("{raw} -> %{dst}")
    }
}

/// Lowers an (already loop-unrolled) [`Function`] into per-basic-block path
/// conditions, obligations, and soundness annotations in $\Theta(|V| + |E|)$ space.
pub fn lower_function_blocks(func: &Function, module: &Module) -> LlvmResult<LoweredCfg> {
    if func.blocks.is_empty() {
        return Err(LlvmError::Lowering {
            msg: format!("function '{}' has no basic blocks", func.name),
        });
    }

    let block_names: HashSet<String> = func.blocks.iter().map(|b| b.name.clone()).collect();
    let mut succs: HashMap<String, Vec<String>> = HashMap::new();
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();
    for b in &func.blocks {
        preds.entry(b.name.clone()).or_default();
        let mut targets = Vec::new();
        if let Some(last) = b.insts.last() {
            match last {
                Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    if block_names.contains(true_label) {
                        targets.push(true_label.clone());
                    }
                    if block_names.contains(false_label) {
                        targets.push(false_label.clone());
                    }
                }
                Inst::BrUncond { dest } => {
                    if block_names.contains(dest) {
                        targets.push(dest.clone());
                    }
                }
                _ => {}
            }
        }
        for t in &targets {
            preds.entry(t.clone()).or_default().push(b.name.clone());
        }
        succs.insert(b.name.clone(), targets);
    }

    let entry = func.blocks[0].name.clone();
    let mut indeg: BTreeMap<String, usize> =
        func.blocks.iter().map(|b| (b.name.clone(), 0)).collect();
    for ts in succs.values() {
        for t in ts {
            if let Some(d) = indeg.get_mut(t) {
                *d += 1;
            }
        }
    }
    let mut queue: Vec<String> = indeg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(b, _)| b.clone())
        .collect();
    let mut order = Vec::new();
    while let Some(b) = queue.first().cloned() {
        queue.remove(0);
        order.push(b.clone());
        if let Some(ts) = succs.get(&b) {
            for t in ts {
                if let Some(d) = indeg.get_mut(t) {
                    *d -= 1;
                    if *d == 0 {
                        queue.push(t.clone());
                    }
                }
            }
        }
    }
    if order.len() != func.blocks.len() {
        return Err(LlvmError::Unsupported {
            construct: "cfg_contains_cycle_unroll_first".to_string(),
            line: 0,
        });
    }
    if let Some(pos) = order.iter().position(|b| b == &entry) {
        let e = order.remove(pos);
        order.insert(0, e);
    }

    let mut mem = FuzzMemCtx::new();
    let mut ssa: HashMap<String, Val> = HashMap::new();
    let mut global_objs: HashMap<String, u64> = HashMap::new();
    let mut params: Vec<ParamInfo> = Vec::new();

    for (pname, pty) in &func.params {
        match pty {
            Type::Int(w) if (1..=1026).contains(w) => {
                let qname = format!("{}.{}", func.name, pname);
                ssa.insert(
                    pname.clone(),
                    Val::Bv(Term::var(qname.clone(), Sort::BitVec(*w)), *w),
                );
                params.push(ParamInfo {
                    name: qname,
                    sort: Sort::BitVec(*w),
                });
            }
            Type::Ptr => {
                let obj = mem.fresh_external(format!("param_{pname}"));
                ssa.insert(
                    pname.clone(),
                    Val::Ptr(PtrVal::Base {
                        obj,
                        off: Term::bv_lit(0, 64),
                    }),
                );
            }
            _ => {
                let w = pty.bit_width().unwrap_or(64);
                let sym = mem.fresh_sym_bv(&func.name, pname, w);
                ssa.insert(pname.clone(), Val::Bv(sym, w));
            }
        }
    }

    // Pre-scan local allocas and heap allocations
    let mut alloca_obj: HashMap<String, (u64, Type)> = HashMap::new();
    let mut alloc_calls: HashMap<String, (u64, AllocSpec)> = HashMap::new();
    let mut tracked_objs: HashSet<u64> = HashSet::new();
    for b in &func.blocks {
        for inst in &b.insts {
            match inst {
                Inst::Alloca { ty, result } => {
                    let sz = type_size_lenient(ty, module).max(1);
                    let id = mem.fresh_local(sz, format!("alloca_{result}"));
                    alloca_obj.insert(result.clone(), (id, ty.clone()));
                }
                Inst::Call {
                    ret_ty: Type::Ptr,
                    callee,
                    args,
                    result: Some(res),
                } => {
                    if let Some(spec) = classify_alloc_call(callee) {
                        let sz = match spec.size_arg.and_then(|idx| args.get(idx)) {
                            Some((Operand::ConstInt(n), _)) if *n > 0 => *n as u64,
                            _ => infer_slab_object_size(func, module, res).max(8),
                        };
                        let id = mem.fresh_local(sz, format!("heap_{res}"));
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
    let has_local_allocas = !alloca_obj.is_empty() || !alloc_calls.is_empty();
    let mut ptr_slot_store: HashMap<u64, PtrVal> = HashMap::new();

    let block_map: HashMap<String, &Block> =
        func.blocks.iter().map(|b| (b.name.clone(), b)).collect();
    // Stores 1-node Tseitin edge variables (`Formula::True` / `Formula::False` / `Formula::Var`)
    let mut edge_cond: HashMap<(String, String), Formula> = HashMap::new();
    let mut edge_desc: HashMap<(String, String), String> = HashMap::new();
    let mut block_mem: HashMap<String, GlobalMemState> = HashMap::new();
    let mut cur_mem = mem.initial_mem.clone();
    let mut lowered_blocks = Vec::with_capacity(order.len());

    for (block_index, bname) in order.iter().enumerate() {
        let Some(block) = block_map.get(bname).copied() else {
            continue;
        };
        let b_preds = preds.get(bname).cloned().unwrap_or_default();
        let b_succs = succs.get(bname).cloned().unwrap_or_default();

        // Entry PC bound to a 1-node Tseitin variable `blk_pc_var` (`O(in-degree)` flat formula!)
        let blk_pc_var = if bname == &entry {
            Formula::True
        } else {
            let mut disj = Vec::with_capacity(b_preds.len());
            for p in &b_preds {
                if let Some(ec) = edge_cond.get(&(p.clone(), bname.clone())) {
                    disj.push(ec.clone());
                }
            }
            let raw_disj = simplify_disjuncts(&disj);
            mem.bind_bool_def(&format!("blk_{block_index}"), raw_disj)
        };

        let guard_description = if bname == &entry {
            Some("entry".to_string())
        } else {
            let descs: Vec<String> = b_preds
                .iter()
                .filter_map(|p| edge_desc.get(&(p.clone(), bname.clone())).cloned())
                .collect();
            if descs.is_empty() {
                None
            } else {
                Some(descs.join(" || "))
            }
        };

        let mut active_pc = blk_pc_var.clone();
        let entry_pc_full = mem.snapshot_pc_formula(&blk_pc_var);
        let mut obligations: Vec<Obligation> = Vec::new();
        let mut has_unwind = false;
        let mut unmodeled_reasons: Vec<String> = Vec::new();

        // Only thread/join `GlobalMemState` when local stack or heap objects exist!
        if (has_local_allocas || !tracked_objs.is_empty()) && bname != &entry {
            let mut mem_term: Option<Term> = None;
            let mut wr_term: Option<Term> = None;
            let mut rc_joined: BTreeMap<u64, Term> = BTreeMap::new();
            let mut fr_joined: BTreeMap<u64, Term> = BTreeMap::new();
            let mut alloc_joined: Option<AllocatorState> = None;
            for p in &b_preds {
                let ec = edge_cond
                    .get(&(p.clone(), bname.clone()))
                    .cloned()
                    .unwrap_or(Formula::False);
                let pred_m = block_mem
                    .get(p)
                    .cloned()
                    .unwrap_or_else(|| mem.initial_mem.clone());
                alloc_joined = Some(match alloc_joined {
                    None => pred_m.alloc_state.clone(),
                    Some(rest) if pred_m.alloc_state == rest => rest,
                    Some(rest) => {
                        let mut j = AllocatorState::join(&ec, &pred_m.alloc_state, &rest);
                        j.top_addr =
                            mem.bind_bv_def(&format!("alloc_top_{block_index}"), j.top_addr, 64);
                        j.top_size =
                            mem.bind_bv_def(&format!("alloc_tsz_{block_index}"), j.top_size, 32);
                        j.freelist_head = mem.bind_bv_def(
                            &format!("alloc_flh_{block_index}"),
                            j.freelist_head,
                            64,
                        );
                        j
                    }
                });
                mem_term = Some(match mem_term {
                    None => pred_m.mem,
                    Some(rest) => {
                        if pred_m.mem == rest {
                            rest
                        } else {
                            let ite = Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_m.mem),
                                Box::new(rest),
                            );
                            mem.bind_term_def(
                                &format!("mem_join_{block_index}"),
                                ite,
                                Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                            )
                        }
                    }
                });
                wr_term = Some(match wr_term {
                    None => pred_m.written,
                    Some(rest) => {
                        if pred_m.written == rest {
                            rest
                        } else {
                            let ite = Term::Ite(
                                Box::new(ec.clone()),
                                Box::new(pred_m.written),
                                Box::new(rest),
                            );
                            mem.bind_term_def(
                                &format!("wr_join_{block_index}"),
                                ite,
                                Sort::array(Sort::BitVec(64), Sort::BitVec(1)),
                            )
                        }
                    }
                });
                for &oid in &tracked_objs {
                    let prc = pred_m
                        .refcounts
                        .get(&oid)
                        .cloned()
                        .unwrap_or_else(|| Term::bv_lit(1, 32));
                    let next_rc = match rc_joined.remove(&oid) {
                        None => prc,
                        Some(rest) if prc == rest => rest,
                        Some(rest) => {
                            let ite =
                                Term::Ite(Box::new(ec.clone()), Box::new(prc), Box::new(rest));
                            mem.bind_bv_def(&format!("rc_{oid}_{block_index}"), ite, 32)
                        }
                    };
                    rc_joined.insert(oid, next_rc);

                    let pfr = pred_m
                        .freed
                        .get(&oid)
                        .cloned()
                        .unwrap_or_else(|| Term::bv_lit(0, 1));
                    let next_fr = match fr_joined.remove(&oid) {
                        None => pfr,
                        Some(rest) if pfr == rest => rest,
                        Some(rest) => {
                            let ite =
                                Term::Ite(Box::new(ec.clone()), Box::new(pfr), Box::new(rest));
                            mem.bind_bv_def(&format!("fr_{oid}_{block_index}"), ite, 1)
                        }
                    };
                    fr_joined.insert(oid, next_fr);
                }
            }
            cur_mem = GlobalMemState {
                mem: mem_term.unwrap_or_else(|| mem.initial_mem.mem.clone()),
                written: wr_term.unwrap_or_else(|| mem.initial_mem.written.clone()),
                refcounts: rc_joined,
                freed: fr_joined,
                alloc_state: alloc_joined.unwrap_or_else(|| mem.initial_mem.alloc_state.clone()),
            };
        }

        // Phi nodes (linearized via `bind_bv_def` / `bind_bool_def`!)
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
                        let (pv, unmod) =
                            operand_to_ptrval_fuzz(val, &mut ssa, &mut mem, &mut global_objs);
                        if unmod {
                            unmodeled_reasons.push(format!("phi_ptr:{result}"));
                        }
                        pval = Some(match pval {
                            None => pv,
                            Some(rest) => {
                                if pv == rest {
                                    rest
                                } else {
                                    PtrVal::Union {
                                        cond: Box::new(ec),
                                        true_ptr: Box::new(pv),
                                        false_ptr: Box::new(rest),
                                    }
                                }
                            }
                        });
                    }
                    if let Some(p) = pval {
                        ssa.insert(result.clone(), Val::Ptr(p));
                    }
                } else if *ty == Type::Int(1) {
                    let mut f_acc: Option<Formula> = None;
                    for (val, from_block) in incoming.iter().rev() {
                        let ec = edge_cond
                            .get(&(from_block.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        let bf = operand_to_bool_fuzz(val, &func.name, &mut ssa, &mut mem);
                        f_acc = Some(match f_acc {
                            None => bf,
                            Some(rest) => {
                                let step = Formula::or(vec![
                                    simplify_conjuncts(&[ec.clone(), bf]),
                                    simplify_conjuncts(&[Formula::negate(ec), rest]),
                                ]);
                                mem.bind_bool_def(&format!("phi1_{result}"), step)
                            }
                        });
                    }
                    let bound = mem
                        .bind_bool_def(&format!("phi_{result}"), f_acc.unwrap_or(Formula::False));
                    ssa.insert(result.clone(), Val::Bool(bound));
                } else {
                    let w = int_width_opt(ty).unwrap_or(64);
                    let mut term: Option<Term> = None;
                    for (val, from_block) in incoming.iter().rev() {
                        let ec = edge_cond
                            .get(&(from_block.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        let vt = operand_to_term_fuzz(val, w, &func.name, &mut ssa, &mut mem);
                        term = Some(match term {
                            None => vt,
                            Some(rest) => {
                                let step = Term::Ite(Box::new(ec), Box::new(vt), Box::new(rest));
                                mem.bind_bv_def(&format!("phi_{result}"), step, w)
                            }
                        });
                    }
                    let t = term.unwrap_or_else(|| Term::bv_lit(0, w));
                    let bound = mem.bind_bv_def(&format!("phi_{result}"), t, w);
                    ssa.insert(result.clone(), Val::Bv(bound, w));
                }
            }
        }

        // Body instructions
        for inst in &block.insts {
            match inst {
                Inst::Phi { .. } => {}
                Inst::Assume { cond } => {
                    let cf = operand_to_bool_fuzz(cond, &func.name, &mut ssa, &mut mem);
                    if cf != Formula::True {
                        let next_pc = simplify_conjuncts(&[active_pc.clone(), cf]);
                        active_pc = mem.bind_bool_def(&format!("assume_{block_index}"), next_pc);
                    }
                }
                Inst::BinOp {
                    op,
                    nsw,
                    nuw,
                    ty,
                    lhs,
                    rhs,
                    result,
                } => {
                    let Some(w) = int_width_opt(ty) else {
                        unmodeled_reasons.push(format!("binop_non_int:{ty}"));
                        let sym = mem.fresh_sym_bv(&func.name, result, 64);
                        ssa.insert(result.clone(), Val::Bv(sym, 64));
                        continue;
                    };
                    let lt = operand_to_term_fuzz(lhs, w, &func.name, &mut ssa, &mut mem);
                    let rt = operand_to_term_fuzz(rhs, w, &func.name, &mut ssa, &mut mem);
                    let raw_term = match op {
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
                            let max = Term::bv_lit(
                                if w >= 128 {
                                    u128::MAX
                                } else {
                                    (1u128 << w) - 1
                                },
                                w,
                            );
                            let sum = Term::BVAdd(Box::new(lt.clone()), Box::new(rt.clone()));
                            let ok = Formula::BvULt(
                                Box::new(lt.clone()),
                                Box::new(Term::BVSub(Box::new(max.clone()), Box::new(rt.clone()))),
                            );
                            Term::Ite(Box::new(ok), Box::new(sum), Box::new(max))
                        }
                        BinOp::USubSat => {
                            let zero = Term::bv_lit(0, w);
                            let diff = Term::BVSub(Box::new(lt.clone()), Box::new(rt.clone()));
                            let ok = Formula::BvUGe(Box::new(lt.clone()), Box::new(rt.clone()));
                            Term::Ite(Box::new(ok), Box::new(diff), Box::new(zero))
                        }
                    };

                    let hyps = mem.snapshot_hypotheses(&active_pc);
                    let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                    let source_line = dbg_id
                        .and_then(|id| module.debug_info.get_location(id))
                        .map(|loc| loc.line)
                        .filter(|&l| l > 0);
                    let mut add_ob = |kind: &str, goal: Formula| {
                        obligations.push(Obligation {
                            label: obligation_label(&func.name, bname, result, kind),
                            kind: kind.to_string(),
                            hypotheses: hyps.clone(),
                            goal,
                            dbg_id,
                            source_line,
                        });
                    };
                    let is_neg_zero =
                        matches!(op, BinOp::Sub) && *nsw && matches!(lhs, Operand::ConstInt(0));
                    match op {
                        BinOp::Add => {
                            if *nsw {
                                add_ob("AddNsw", probare_ir::c_add_nsw(lt.clone(), rt.clone(), w));
                            }
                            if *nuw {
                                add_ob("AddNuw", probare_ir::c_add_nuw(lt, rt, w));
                            }
                        }
                        BinOp::Sub => {
                            if is_neg_zero {
                                add_ob("NegMin", probare_ir::c_neg(rt.clone(), w));
                            } else if *nsw {
                                add_ob("SubNsw", probare_ir::c_sub_nsw(lt.clone(), rt.clone(), w));
                            }
                            if *nuw {
                                add_ob("SubNuw", probare_ir::c_sub_nuw(lt, rt, w));
                            }
                        }
                        BinOp::Mul => {
                            if *nsw {
                                add_ob("MulNsw", probare_ir::c_mul_nsw(lt.clone(), rt.clone(), w));
                            }
                            if *nuw {
                                add_ob("MulNuw", probare_ir::c_mul_nuw(lt, rt, w));
                            }
                        }
                        BinOp::SDiv => add_ob("DivZero", probare_ir::c_sdiv(lt, rt, w)),
                        BinOp::SRem => add_ob("DivZero", probare_ir::c_srem(lt, rt, w)),
                        BinOp::UDiv => add_ob("DivZero", probare_ir::c_udiv(lt, rt, w)),
                        BinOp::URem => add_ob("DivZero", probare_ir::c_urem(lt, rt, w)),
                        BinOp::Shl => add_ob("ShiftRange", probare_ir::c_shl(lt, rt, w)),
                        BinOp::LShr => add_ob("ShiftRange", probare_ir::c_lshr(lt, rt, w)),
                        BinOp::AShr => add_ob("ShiftRange", probare_ir::c_ashr(lt, rt, w)),
                        _ => {}
                    }
                    let bound = mem.bind_bv_def(result, raw_term, w);
                    ssa.insert(result.clone(), Val::Bv(bound, w));
                }
                Inst::ICmp {
                    pred,
                    ty,
                    lhs,
                    rhs,
                    result,
                } => {
                    let w = int_width_opt(ty).unwrap_or(64);
                    let lt = operand_to_term_fuzz(lhs, w, &func.name, &mut ssa, &mut mem);
                    let rt = operand_to_term_fuzz(rhs, w, &func.name, &mut ssa, &mut mem);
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
                    let bound = mem.bind_bool_def(result, f);
                    ssa.insert(result.clone(), Val::Bool(bound));
                }
                Inst::Select {
                    ty,
                    cond,
                    t,
                    f,
                    result,
                } => {
                    let cf = operand_to_bool_fuzz(cond, &func.name, &mut ssa, &mut mem);
                    if *ty == Type::Ptr {
                        let (tp, u1) =
                            operand_to_ptrval_fuzz(t, &mut ssa, &mut mem, &mut global_objs);
                        let (fp, u2) =
                            operand_to_ptrval_fuzz(f, &mut ssa, &mut mem, &mut global_objs);
                        if u1 || u2 {
                            unmodeled_reasons.push(format!("select_ptr:{result}"));
                        }
                        ssa.insert(
                            result.clone(),
                            Val::Ptr(PtrVal::Union {
                                cond: Box::new(cf),
                                true_ptr: Box::new(tp),
                                false_ptr: Box::new(fp),
                            }),
                        );
                    } else {
                        let w = int_width_opt(ty).unwrap_or(64);
                        let tt = operand_to_term_fuzz(t, w, &func.name, &mut ssa, &mut mem);
                        let ft = operand_to_term_fuzz(f, w, &func.name, &mut ssa, &mut mem);
                        let raw = Term::Ite(Box::new(cf), Box::new(tt), Box::new(ft));
                        let bound = mem.bind_bv_def(result, raw, w);
                        ssa.insert(result.clone(), Val::Bv(bound, w));
                    }
                }
                Inst::MinMax {
                    pred,
                    ty,
                    lhs,
                    rhs,
                    result,
                } => {
                    let w = int_width_opt(ty).unwrap_or(64);
                    let lt = operand_to_term_fuzz(lhs, w, &func.name, &mut ssa, &mut mem);
                    let rt = operand_to_term_fuzz(rhs, w, &func.name, &mut ssa, &mut mem);
                    let cond = match pred {
                        ICmpPred::Ult => Formula::BvULt(Box::new(lt.clone()), Box::new(rt.clone())),
                        ICmpPred::Ugt => Formula::BvUGt(Box::new(lt.clone()), Box::new(rt.clone())),
                        ICmpPred::Slt => Formula::BvSLt(Box::new(lt.clone()), Box::new(rt.clone())),
                        _ => Formula::BvSGt(Box::new(lt.clone()), Box::new(rt.clone())),
                    };
                    let raw = Term::Ite(Box::new(cond), Box::new(lt), Box::new(rt));
                    let bound = mem.bind_bv_def(result, raw, w);
                    ssa.insert(result.clone(), Val::Bv(bound, w));
                }
                Inst::Trunc {
                    from,
                    to,
                    val,
                    result,
                } => {
                    let fw = int_width_opt(from).unwrap_or(64);
                    let tw = int_width_opt(to).unwrap_or(32);
                    let vt = operand_to_term_fuzz(val, fw, &func.name, &mut ssa, &mut mem);
                    let out = coerce_bv_width(vt, fw, tw);
                    let bound = mem.bind_bv_def(result, out, tw);
                    ssa.insert(result.clone(), Val::Bv(bound, tw));
                }
                Inst::ZExt {
                    from,
                    to,
                    val,
                    result,
                } => {
                    let fw = int_width_opt(from).unwrap_or(32);
                    let tw = int_width_opt(to).unwrap_or(64);
                    let vt = operand_to_term_fuzz(val, fw, &func.name, &mut ssa, &mut mem);
                    let out = coerce_bv_width(vt, fw, tw);
                    let bound = mem.bind_bv_def(result, out, tw);
                    ssa.insert(result.clone(), Val::Bv(bound, tw));
                }
                Inst::SExt {
                    from,
                    to,
                    val,
                    result,
                } => {
                    let fw = int_width_opt(from).unwrap_or(32);
                    let tw = int_width_opt(to).unwrap_or(64);
                    let vt = operand_to_term_fuzz(val, fw, &func.name, &mut ssa, &mut mem);
                    let out = if tw > fw {
                        Term::SignExtend(tw - fw, Box::new(vt))
                    } else {
                        coerce_bv_width(vt, fw, tw)
                    };
                    let bound = mem.bind_bv_def(result, out, tw);
                    ssa.insert(result.clone(), Val::Bv(bound, tw));
                }
                Inst::Alloca { result, .. } => {
                    if let Some(&(id, _)) = alloca_obj.get(result) {
                        ssa.insert(
                            result.clone(),
                            Val::Ptr(PtrVal::Base {
                                obj: id,
                                off: Term::bv_lit(0, 64),
                            }),
                        );
                    }
                }
                Inst::GetElementPtr {
                    inbounds,
                    ty,
                    base,
                    indices,
                    result,
                } => {
                    let (base_pval, unmod_base) =
                        operand_to_ptrval_fuzz(base, &mut ssa, &mut mem, &mut global_objs);
                    let obj = base_pval.primary_obj();
                    let is_local = mem
                        .objects
                        .get(&obj)
                        .map(|o| !o.is_external)
                        .unwrap_or(false);
                    let (delta, oobs, gep_unmod) = gep_offset_fuzz(
                        ty, indices, module, &func.name, &mut ssa, &mut mem, is_local,
                    );
                    if unmod_base {
                        unmodeled_reasons.push(format!("gep_base:{result}"));
                    }
                    if let Some(reason) = gep_unmod {
                        unmodeled_reasons.push(reason);
                    }
                    if *inbounds && is_local {
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        for g in oobs {
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, result, "OobGep"),
                                kind: "OobGep".to_string(),
                                hypotheses: hyps.clone(),
                                goal: g,
                                dbg_id,
                                source_line,
                            });
                        }
                    }
                    ssa.insert(result.clone(), Val::Ptr(base_pval.add_offset(&delta)));
                }
                Inst::Load {
                    ty, ptr, result, ..
                } => {
                    let (pval, unmod_ptr) =
                        operand_to_ptrval_fuzz(ptr, &mut ssa, &mut mem, &mut global_objs);
                    let obj = pval.primary_obj();
                    let is_ext = mem.objects.get(&obj).map(|o| o.is_external).unwrap_or(true);
                    if *ty == Type::Ptr {
                        if !is_ext {
                            if let Some(stored_pv) = ptr_slot_store.get(&obj).cloned() {
                                ssa.insert(result.clone(), Val::Ptr(stored_pv));
                                continue;
                            }
                        }
                        let child = mem.fresh_external(format!("deref_{result}"));
                        ssa.insert(
                            result.clone(),
                            Val::Ptr(PtrVal::Base {
                                obj: child,
                                off: Term::bv_lit(0, 64),
                            }),
                        );
                        unmodeled_reasons.push(format!("load_ptr:{result}"));
                        continue;
                    }

                    let Some(w) = int_width_opt(ty) else {
                        let sym = mem.fresh_sym_bv(&func.name, result, 64);
                        ssa.insert(result.clone(), Val::Bv(sym, 64));
                        unmodeled_reasons.push(format!("load_non_int:{result}"));
                        continue;
                    };

                    if is_ext || unmod_ptr {
                        let off_term = match &pval {
                            PtrVal::Base { off, .. } => off.clone(),
                            PtrVal::Union { .. } => Term::bv_lit(0, 64),
                        };
                        let sym = mem.read_external(&func.name, obj, &off_term, result, w);
                        ssa.insert(result.clone(), Val::Bv(sym, w));
                        unmodeled_reasons.push(format!("external_load:{result}"));
                    } else if let PtrVal::Base { obj, off } = &pval {
                        let obj_size = mem.objects.get(obj).map(|o| o.size).unwrap_or(8);
                        let bytes = w.div_ceil(8) as u64;
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        if tracked_objs.contains(obj) {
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
                                func_name: &func.name,
                                block_name: bname,
                                instr_label: result,
                                hypotheses: &hyps,
                                dbg_id,
                                source_line,
                            };
                            push_uaf_obligation(&emit_ctx, &rc, &fr, &mut obligations);
                        }
                        obligations.push(Obligation {
                            label: obligation_label(&func.name, bname, result, "Oob"),
                            kind: "Oob".to_string(),
                            hypotheses: hyps.clone(),
                            goal: oob_goal(off, obj_size, bytes),
                            dbg_id,
                            source_line,
                        });
                        obligations.push(Obligation {
                            label: obligation_label(&func.name, bname, result, "Uninit"),
                            kind: "Uninit".to_string(),
                            hypotheses: hyps,
                            goal: uninit_goal(&cur_mem.written, *obj, off, bytes),
                            dbg_id,
                            source_line,
                        });
                        let loaded = load_bytes(&cur_mem.mem, *obj, off, bytes, w);
                        let bound = mem.bind_bv_def(result, loaded, w);
                        ssa.insert(result.clone(), Val::Bv(bound, w));
                    } else {
                        let sym = mem.fresh_sym_bv(&func.name, result, w);
                        ssa.insert(result.clone(), Val::Bv(sym, w));
                        unmodeled_reasons.push(format!("union_load:{result}"));
                    }
                }
                Inst::Store { ty, val, ptr, .. } => {
                    let (pval, unmod_ptr) =
                        operand_to_ptrval_fuzz(ptr, &mut ssa, &mut mem, &mut global_objs);
                    let obj = pval.primary_obj();
                    let is_ext = mem.objects.get(&obj).map(|o| o.is_external).unwrap_or(true);
                    if *ty == Type::Ptr {
                        let (val_pv, _) =
                            operand_to_ptrval_fuzz(val, &mut ssa, &mut mem, &mut global_objs);
                        if !is_ext {
                            ptr_slot_store.insert(obj, val_pv);
                        } else {
                            mem.bump_external_gen(obj);
                            unmodeled_reasons.push("external_store_ptr".to_string());
                        }
                        continue;
                    }
                    let Some(w) = int_width_opt(ty) else {
                        unmodeled_reasons.push(format!("store_non_int:{ty}"));
                        continue;
                    };
                    let vterm = operand_to_term_fuzz(val, w, &func.name, &mut ssa, &mut mem);
                    if is_ext || unmod_ptr {
                        mem.bump_external_gen(obj);
                        unmodeled_reasons.push("external_store".to_string());
                    } else if let PtrVal::Base { obj, off } = &pval {
                        let obj_size = mem.objects.get(obj).map(|o| o.size).unwrap_or(8);
                        let bytes = w.div_ceil(8) as u64;
                        let dbg_id = func
                            .inst_dbg
                            .get(&(bname.clone(), "store".to_string()))
                            .copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        if tracked_objs.contains(obj) {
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
                                func_name: &func.name,
                                block_name: bname,
                                instr_label: "store",
                                hypotheses: &hyps,
                                dbg_id,
                                source_line,
                            };
                            push_uaf_obligation(&emit_ctx, &rc, &fr, &mut obligations);
                        }
                        obligations.push(Obligation {
                            label: obligation_label(&func.name, bname, "store", "Oob"),
                            kind: "Oob".to_string(),
                            hypotheses: hyps.clone(),
                            goal: oob_goal(off, obj_size, bytes),
                            dbg_id,
                            source_line,
                        });
                        let heap_ctx = HeapEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: "store",
                            hypotheses: &hyps,
                            dbg_id,
                            source_line,
                        };
                        push_heap_write_obligations(
                            &cur_mem.alloc_state,
                            *obj,
                            off,
                            bytes,
                            &heap_ctx,
                            &mut obligations,
                        );
                        cur_mem.mem = store_bytes(&cur_mem.mem, *obj, off, &vterm, bytes, w);
                        cur_mem.written = store_written(&cur_mem.written, *obj, off, bytes);
                    } else {
                        unmodeled_reasons.push("union_store".to_string());
                    }
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
                    if callee == "__probare_requires" || callee.ends_with("__probare_requires") {
                        if let Some((cond_op, cond_ty)) = args.first() {
                            let req_f = if *cond_ty == Type::Int(1) {
                                operand_to_bool_fuzz(cond_op, &func.name, &mut ssa, &mut mem)
                            } else {
                                let w = int_width_opt(cond_ty).unwrap_or(32);
                                let t = operand_to_term_fuzz(
                                    cond_op, w, &func.name, &mut ssa, &mut mem,
                                );
                                Formula::negate(Formula::eq(t, Term::bv_lit(0, w)))
                            };
                            let raw = simplify_conjuncts(&[active_pc, req_f]);
                            active_pc = mem.bind_bool_def(&format!("req_{block_index}"), raw);
                        }
                        continue;
                    }
                    if (callee.starts_with("llvm.uadd.with.overflow.i")
                        || callee.starts_with("llvm.usub.with.overflow.i")
                        || callee.starts_with("llvm.umul.with.overflow.i")
                        || callee.starts_with("llvm.sadd.with.overflow.i")
                        || callee.starts_with("llvm.ssub.with.overflow.i")
                        || callee.starts_with("llvm.smul.with.overflow.i"))
                        && args.len() == 2
                    {
                        if let Some(res) = result {
                            let w = int_width_opt(&args[0].1).unwrap_or(32);
                            let a =
                                operand_to_term_fuzz(&args[0].0, w, &func.name, &mut ssa, &mut mem);
                            let b =
                                operand_to_term_fuzz(&args[1].0, w, &func.name, &mut ssa, &mut mem);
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
                            let bound_val = mem.bind_bv_def(&format!("{res}.val"), val_term, w);
                            let bound_ovf = mem.bind_bool_def(&format!("{res}.ovf"), ovf_formula);
                            ssa.insert(
                                res.clone(),
                                Val::Tuple(vec![Val::Bv(bound_val, w), Val::Bool(bound_ovf)]),
                            );
                            continue;
                        }
                    }
                    if callee.starts_with("llvm.bswap.i") {
                        if let (Some(res), Some((arg0, aty0))) = (result, args.first()) {
                            let w = int_width_opt(aty0).unwrap_or(16);
                            let xt = operand_to_term_fuzz(arg0, w, &func.name, &mut ssa, &mut mem);
                            if let Some(swapped) = bswap_term(&xt, w) {
                                let bound = mem.bind_bv_def(res, swapped, w);
                                ssa.insert(res.clone(), Val::Bv(bound, w));
                                continue;
                            }
                        }
                    }
                    if (callee.starts_with("llvm.fshl.i") || callee.starts_with("llvm.fshr.i"))
                        && args.len() == 3
                    {
                        if let Some(res) = result {
                            let w = int_width_opt(&args[0].1).unwrap_or(32);
                            let a =
                                operand_to_term_fuzz(&args[0].0, w, &func.name, &mut ssa, &mut mem);
                            let b =
                                operand_to_term_fuzz(&args[1].0, w, &func.name, &mut ssa, &mut mem);
                            let c =
                                operand_to_term_fuzz(&args[2].0, w, &func.name, &mut ssa, &mut mem);
                            let rem =
                                Term::BVURem(Box::new(c), Box::new(Term::bv_lit(u128::from(w), w)));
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
                            let bound = mem.bind_bv_def(res, out, w);
                            ssa.insert(res.clone(), Val::Bv(bound, w));
                            continue;
                        }
                    }
                    if callee == "llvm.trap" || callee == "llvm.ubsantrap" {
                        let dbg_key = format!("call:{callee}");
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), dbg_key)).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        obligations.push(Obligation {
                            label: obligation_label(&func.name, bname, "trap", "Trap"),
                            kind: "Trap".to_string(),
                            hypotheses: mem.snapshot_hypotheses(&active_pc),
                            goal: Formula::False,
                            dbg_id,
                            source_line,
                        });
                        continue;
                    }
                    if let Some(res_name) = result {
                        if let Some(&(obj_id, spec)) = alloc_calls.get(res_name) {
                            cur_mem.refcounts.insert(obj_id, Term::bv_lit(1, 32));
                            cur_mem.freed.insert(obj_id, Term::bv_lit(0, 1));
                            let sz = mem.objects.get(&obj_id).map(|o| o.size).unwrap_or(16);
                            let _ = record_heap_alloc(
                                &mut cur_mem.alloc_state,
                                obj_id,
                                &Term::bv_lit(sz as u128, 64),
                                &Formula::True,
                            );
                            if spec.zero_init {
                                let sz = mem.objects.get(&obj_id).map(|o| o.size).unwrap_or(8);
                                if sz <= 256 {
                                    let zb = Term::bv_lit(0, 8);
                                    for i in 0..sz {
                                        let off = Term::bv_lit(i as u128, 64);
                                        cur_mem.mem =
                                            store_bytes(&cur_mem.mem, obj_id, &off, &zb, 1, 8);
                                        cur_mem.written =
                                            store_written(&cur_mem.written, obj_id, &off, 1);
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
                    if let Some(ptr_op) = classify_free_call(callee, args) {
                        let (pval, _) =
                            operand_to_ptrval_fuzz(ptr_op, &mut ssa, &mut mem, &mut global_objs);
                        let obj = pval.primary_obj();
                        tracked_objs.insert(obj);
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let call_key = format!("call:{callee}");
                        let dbg_id = func
                            .inst_dbg
                            .get(&(bname.clone(), call_key.clone()))
                            .copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        let fr = cur_mem
                            .freed
                            .get(&obj)
                            .cloned()
                            .unwrap_or_else(|| Term::bv_lit(0, 1));
                        let emit_ctx = RefcountEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: &call_key,
                            hypotheses: &hyps,
                            dbg_id,
                            source_line,
                        };
                        push_free_liveness_obligation(&emit_ctx, &fr, &mut obligations);
                        cur_mem.freed.insert(obj, Term::bv_lit(1, 1));
                        cur_mem.refcounts.insert(obj, Term::bv_lit(0, 32));
                        record_heap_free(&mut cur_mem.alloc_state, obj, &Formula::True);
                        continue;
                    }
                    if let Some(rc_action) = classify_refcount_call(callee) {
                        if let Some((ptr_op, _)) = args.first() {
                            let (pval, _) = operand_to_ptrval_fuzz(
                                ptr_op,
                                &mut ssa,
                                &mut mem,
                                &mut global_objs,
                            );
                            let obj = pval.primary_obj();
                            tracked_objs.insert(obj);
                            let cur_rc = cur_mem
                                .refcounts
                                .get(&obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(1, 32));
                            let cur_fr = cur_mem
                                .freed
                                .get(&obj)
                                .cloned()
                                .unwrap_or_else(|| Term::bv_lit(0, 1));
                            let hyps = mem.snapshot_hypotheses(&active_pc);
                            let instr_key =
                                result.clone().unwrap_or_else(|| format!("call:{callee}"));
                            let dbg_id = func
                                .inst_dbg
                                .get(&(bname.clone(), instr_key.clone()))
                                .copied();
                            let source_line = dbg_id
                                .and_then(|id| module.debug_info.get_location(id))
                                .map(|loc| loc.line)
                                .filter(|&l| l > 0);
                            let emit_ctx = RefcountEmitCtx {
                                func_name: &func.name,
                                block_name: bname,
                                instr_label: &instr_key,
                                hypotheses: &hyps,
                                dbg_id,
                                source_line,
                            };
                            let (next_rc, next_fr, hit_zero) = match rc_action {
                                RefcountCallKind::InitOne => {
                                    (Term::bv_lit(1, 32), Term::bv_lit(0, 1), Formula::False)
                                }
                                RefcountCallKind::SetVal { val_arg } => {
                                    let vt = if let Some((vop, vty)) = args.get(val_arg) {
                                        let vw = int_width_opt(vty).unwrap_or(32);
                                        let raw = operand_to_term_fuzz(
                                            vop, vw, &func.name, &mut ssa, &mut mem,
                                        );
                                        coerce_bv_width(raw, vw, 32)
                                    } else {
                                        Term::bv_lit(1, 32)
                                    };
                                    let z = Formula::eq(vt.clone(), Term::bv_lit(0, 32));
                                    let f = Term::Ite(
                                        Box::new(z.clone()),
                                        Box::new(Term::bv_lit(1, 1)),
                                        Box::new(Term::bv_lit(0, 1)),
                                    );
                                    (vt, f, z)
                                }
                                RefcountCallKind::Inc => {
                                    push_uaf_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                    let inc = Term::BVAdd(
                                        Box::new(cur_rc),
                                        Box::new(Term::bv_lit(1, 32)),
                                    );
                                    let b = mem.bind_bv_def("rc_inc", inc, 32);
                                    (b, cur_fr, Formula::False)
                                }
                                _ => {
                                    push_refcount_underflow_obligation(
                                        &emit_ctx,
                                        &cur_rc,
                                        &cur_fr,
                                        &mut obligations,
                                    );
                                    let dec = Term::BVSub(
                                        Box::new(cur_rc),
                                        Box::new(Term::bv_lit(1, 32)),
                                    );
                                    let b = mem.bind_bv_def("rc_dec", dec, 32);
                                    let z = Formula::eq(b.clone(), Term::bv_lit(0, 32));
                                    let f = if rc_action == RefcountCallKind::DecAutoFree {
                                        let ite = Term::Ite(
                                            Box::new(z.clone()),
                                            Box::new(Term::bv_lit(1, 1)),
                                            Box::new(cur_fr),
                                        );
                                        mem.bind_bv_def("fr_dec", ite, 1)
                                    } else {
                                        cur_fr
                                    };
                                    (b, f, z)
                                }
                            };
                            cur_mem.refcounts.insert(obj, next_rc.clone());
                            cur_mem.freed.insert(obj, next_fr);
                            if let Some(res_name) = result {
                                if *ret_ty == Type::Int(1) {
                                    ssa.insert(res_name.clone(), Val::Bool(hit_zero));
                                } else {
                                    let rw = int_width_opt(ret_ty).unwrap_or(32);
                                    let rterm = if rc_action == RefcountCallKind::DecReturnRemaining
                                    {
                                        coerce_bv_width(next_rc, 32, rw)
                                    } else {
                                        Term::Ite(
                                            Box::new(hit_zero),
                                            Box::new(Term::bv_lit(1, rw)),
                                            Box::new(Term::bv_lit(0, rw)),
                                        )
                                    };
                                    let b = mem.bind_bv_def(res_name, rterm, rw);
                                    ssa.insert(res_name.clone(), Val::Bv(b, rw));
                                }
                            }
                            continue;
                        }
                    }
                    if crate::concurrency::classify_sync_call(callee, args).is_some()
                        || crate::concurrency::classify_thread_spawn(callee, args).is_some()
                        || crate::concurrency::is_concurrency_noop_call(callee)
                    {
                        if let Some(res_name) = result {
                            let rw = int_width_opt(ret_ty).unwrap_or(32);
                            ssa.insert(res_name.clone(), Val::Bv(Term::bv_lit(0, rw), rw));
                        }
                        continue;
                    }
                    if let Some(res) = result {
                        if *ret_ty == Type::Ptr {
                            let child = mem.fresh_external(format!("call_{callee}_{res}"));
                            ssa.insert(
                                res.clone(),
                                Val::Ptr(PtrVal::Base {
                                    obj: child,
                                    off: Term::bv_lit(0, 64),
                                }),
                            );
                        } else if *ret_ty == Type::Int(1) {
                            let sym = mem.fresh_sym_bv(&func.name, &format!("{callee}_{res}"), 1);
                            ssa.insert(
                                res.clone(),
                                Val::Bool(Formula::eq(sym, Term::bv_lit(1, 1))),
                            );
                        } else {
                            let w = int_width_opt(ret_ty).unwrap_or(64);
                            let sym = mem.fresh_sym_bv(&func.name, &format!("{callee}_{res}"), w);
                            ssa.insert(res.clone(), Val::Bv(sym, w));
                        }
                    }
                    unmodeled_reasons.push(format!("call:@{callee}"));
                }
                Inst::BrCond {
                    cond,
                    true_label,
                    false_label,
                } => {
                    let cf = operand_to_bool_fuzz(cond, &func.name, &mut ssa, &mut mem);
                    let cf_var = mem.bind_bool_def(&format!("br_{block_index}"), cf);
                    let raw_t = simplify_conjuncts(&[active_pc.clone(), cf_var.clone()]);
                    let raw_f = simplify_conjuncts(&[active_pc.clone(), Formula::negate(cf_var)]);
                    let ec_t = mem.bind_bool_def(&format!("edge_{block_index}_t"), raw_t);
                    let ec_f = mem.bind_bool_def(&format!("edge_{block_index}_f"), raw_f);
                    edge_cond.insert((bname.clone(), true_label.clone()), ec_t);
                    edge_cond.insert((bname.clone(), false_label.clone()), ec_f);
                    edge_desc.insert(
                        (bname.clone(), true_label.clone()),
                        describe_guard(cond, false, true_label),
                    );
                    edge_desc.insert(
                        (bname.clone(), false_label.clone()),
                        describe_guard(cond, true, false_label),
                    );
                }
                Inst::BrUncond { dest } => {
                    edge_cond.insert((bname.clone(), dest.clone()), active_pc.clone());
                    edge_desc.insert(
                        (bname.clone(), dest.clone()),
                        format!("%{bname} -> %{dest}"),
                    );
                }
                Inst::Ret { .. } => {}
                Inst::Unreachable => {
                    let dbg_id = func
                        .inst_dbg
                        .get(&(bname.clone(), "unreachable".to_string()))
                        .copied();
                    let source_line = dbg_id
                        .and_then(|id| module.debug_info.get_location(id))
                        .map(|loc| loc.line)
                        .filter(|&l| l > 0);
                    obligations.push(Obligation {
                        label: obligation_label(&func.name, bname, "unreachable", "Unreachable"),
                        kind: "Unreachable".to_string(),
                        hypotheses: mem.snapshot_hypotheses(&active_pc),
                        goal: Formula::False,
                        dbg_id,
                        source_line,
                    });
                }
                Inst::Unwind => {
                    has_unwind = true;
                }
                Inst::Fence { .. } => {}
                Inst::PtrToInt { val, to, result } => {
                    let tw = int_width_opt(to).unwrap_or(64);
                    let addr64 = match val {
                        Operand::ConstNull => Term::bv_lit(0, 64),
                        Operand::Local(n) => match ssa.get(n).cloned() {
                            Some(Val::Ptr(pv)) => ptrval_to_addr(&pv),
                            Some(Val::Bv(bt, bw)) => coerce_bv_width(bt, bw, 64),
                            _ => operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem),
                        },
                        Operand::Global(g) => {
                            if let Some(&gid) = global_objs.get(g) {
                                make_addr(gid, &Term::bv_lit(0, 64))
                            } else {
                                operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem)
                            }
                        }
                        _ => operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem),
                    };
                    let out = coerce_bv_width(addr64, 64, tw);
                    let bound = mem.bind_bv_def(result, out, tw);
                    ssa.insert(result.clone(), Val::Bv(bound, tw));
                }
                Inst::Freeze { ty, val, result } => {
                    if *ty == Type::Ptr {
                        let (pv, _) =
                            operand_to_ptrval_fuzz(val, &mut ssa, &mut mem, &mut global_objs);
                        ssa.insert(result.clone(), Val::Ptr(pv));
                    } else if *ty == Type::Int(1) {
                        let bf = operand_to_bool_fuzz(val, &func.name, &mut ssa, &mut mem);
                        ssa.insert(result.clone(), Val::Bool(bf));
                    } else {
                        let w = int_width_opt(ty).unwrap_or(64);
                        let vt = operand_to_term_fuzz(val, w, &func.name, &mut ssa, &mut mem);
                        ssa.insert(result.clone(), Val::Bv(vt, w));
                    }
                }
                Inst::ExtractValue {
                    agg, index, result, ..
                } => {
                    if let Operand::Local(agg_name) = agg {
                        if let Some(Val::Tuple(fields)) = ssa.get(agg_name).cloned() {
                            if let Some(elem) = fields.get(*index).cloned() {
                                ssa.insert(result.clone(), elem);
                                continue;
                            }
                        }
                    }
                    unmodeled_reasons.push("extractvalue".to_string());
                }
                Inst::AtomicRmw {
                    op,
                    ptr,
                    ty,
                    val,
                    result,
                    ..
                } => {
                    let (pval, _) =
                        operand_to_ptrval_fuzz(ptr, &mut ssa, &mut mem, &mut global_objs);
                    let obj = pval.primary_obj();
                    let w = int_width_opt(ty).unwrap_or(32);
                    let vt = operand_to_term_fuzz(val, w, &func.name, &mut ssa, &mut mem);
                    if tracked_objs.contains(&obj)
                        && matches!(op, AtomicRmwOp::Add | AtomicRmwOp::Sub)
                    {
                        let cur_rc = cur_mem
                            .refcounts
                            .get(&obj)
                            .cloned()
                            .unwrap_or_else(|| Term::bv_lit(1, 32));
                        let cur_fr = cur_mem
                            .freed
                            .get(&obj)
                            .cloned()
                            .unwrap_or_else(|| Term::bv_lit(0, 1));
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        let emit_ctx = RefcountEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: result,
                            hypotheses: &hyps,
                            dbg_id,
                            source_line,
                        };
                        let d32 = coerce_bv_width(vt, w, 32);
                        let next = if *op == AtomicRmwOp::Sub {
                            push_refcount_underflow_obligation(
                                &emit_ctx,
                                &cur_rc,
                                &cur_fr,
                                &mut obligations,
                            );
                            Term::BVSub(Box::new(cur_rc.clone()), Box::new(d32))
                        } else {
                            push_uaf_obligation(&emit_ctx, &cur_rc, &cur_fr, &mut obligations);
                            Term::BVAdd(Box::new(cur_rc.clone()), Box::new(d32))
                        };
                        let bound = mem.bind_bv_def(result, next, 32);
                        cur_mem.refcounts.insert(obj, bound);
                        ssa.insert(result.clone(), Val::Bv(coerce_bv_width(cur_rc, 32, w), w));
                    } else {
                        let sym = mem.fresh_sym_bv(&func.name, result, w);
                        ssa.insert(result.clone(), Val::Bv(sym, w));
                    }
                }
                Inst::Unsupported { opcode } => {
                    unmodeled_reasons.push(format!("unsupported:{opcode}"));
                }
            }
        }

        if has_local_allocas || !tracked_objs.is_empty() {
            cur_mem.mem = mem.bind_term_def(
                &format!("mem_exit_{block_index}"),
                cur_mem.mem,
                Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
            );
            cur_mem.written = mem.bind_term_def(
                &format!("wr_exit_{block_index}"),
                cur_mem.written,
                Sort::array(Sort::BitVec(64), Sort::BitVec(1)),
            );
            block_mem.insert(bname.clone(), cur_mem.clone());
        }
        let exit_pc = mem.snapshot_pc_formula(&active_pc);
        let unmodeled_reason = if unmodeled_reasons.is_empty() {
            None
        } else {
            unmodeled_reasons.dedup();
            Some(unmodeled_reasons.join(", "))
        };

        lowered_blocks.push(LoweredBlock {
            name: bname.clone(),
            block_index,
            predecessors: b_preds,
            successors: b_succs,
            entry_pc: entry_pc_full,
            exit_pc,
            guard_description,
            obligations,
            has_unwind,
            unmodeled_reason,
        });
    }

    if let Ok((_tinfos, race_obs)) = crate::concurrency::generate_concurrency_obligations(
        func,
        module,
        crate::concurrency::DEFAULT_CTX_BOUND,
        crate::verify::DEFAULT_UNWIND_BOUND,
    ) {
        if !race_obs.is_empty() {
            if let Some(first_blk) = lowered_blocks.first_mut() {
                first_blk.obligations.extend(race_obs);
            }
        }
    }

    Ok(LoweredCfg {
        name: func.name.clone(),
        params,
        symbolic_vars: mem.symbolic_vars,
        tseitin_defs: mem.tseitin_defs,
        blocks: lowered_blocks,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::parser::parse_module_lenient;

    fn count_formula_nodes(f: &Formula) -> usize {
        match f {
            Formula::True | Formula::False | Formula::Var(_) => 1,
            Formula::Not(x) | Formula::Forall { body: x, .. } | Formula::Exists { body: x, .. } => {
                1 + count_formula_nodes(x)
            }
            Formula::And(xs) | Formula::Or(xs) => {
                1 + xs.iter().map(count_formula_nodes).sum::<usize>()
            }
            Formula::Implies(a, b) | Formula::Iff(a, b) => {
                1 + count_formula_nodes(a) + count_formula_nodes(b)
            }
            Formula::Eq(a, b)
            | Formula::BvULt(a, b)
            | Formula::BvULe(a, b)
            | Formula::BvUGt(a, b)
            | Formula::BvUGe(a, b)
            | Formula::BvSLt(a, b)
            | Formula::BvSLe(a, b)
            | Formula::BvSGt(a, b)
            | Formula::BvSGe(a, b) => 1 + count_term_nodes(a) + count_term_nodes(b),
        }
    }

    fn count_term_nodes(t: &Term) -> usize {
        match t {
            Term::Var(_, _)
            | Term::BoolLit(_)
            | Term::BitVecLit(_, _)
            | Term::BigBitVecLit(_, _) => 1,
            Term::BVNeg(a)
            | Term::BVNot(a)
            | Term::ZeroExtend(_, a)
            | Term::SignExtend(_, a)
            | Term::Extract(_, _, a) => 1 + count_term_nodes(a),
            Term::BVAdd(a, b)
            | Term::BVSub(a, b)
            | Term::BVMul(a, b)
            | Term::BVUDiv(a, b)
            | Term::BVSDiv(a, b)
            | Term::BVURem(a, b)
            | Term::BVSRem(a, b)
            | Term::BVAnd(a, b)
            | Term::BVOr(a, b)
            | Term::BVXor(a, b)
            | Term::BVShl(a, b)
            | Term::BVLshr(a, b)
            | Term::BVAshr(a, b)
            | Term::Select(a, b)
            | Term::BVConcat(a, b) => 1 + count_term_nodes(a) + count_term_nodes(b),
            Term::Store(a, b, c) | Term::Fma(a, b, c) => {
                1 + count_term_nodes(a) + count_term_nodes(b) + count_term_nodes(c)
            }
            Term::Ite(cond, a, b) => {
                1 + count_formula_nodes(cond) + count_term_nodes(a) + count_term_nodes(b)
            }
        }
    }

    #[test]
    fn test_bswap16_and_block_lowering() {
        let ir = r#"
define void @pkt_check(ptr %hdr, i8 %flags) {
entry:
  %0 = and i8 %flags, 1
  %1 = icmp eq i8 %0, 0
  br i1 %1, label %early_exit, label %inspect

inspect:
  %raw = load i16, ptr %hdr, align 2
  %swapped = call i16 @llvm.bswap.i16(i16 %raw)
  %bad = icmp uge i16 %swapped, 8
  br i1 %bad, label %reject, label %process

reject:
  ret void

process:
  call void @ext_sink(i16 %swapped)
  ret void

early_exit:
  ret void
}
declare i16 @llvm.bswap.i16(i16)
declare void @ext_sink(i16)
"#;
        let module = parse_module_lenient(ir).unwrap();
        let cfg = lower_function_blocks(&module.functions[0], &module).unwrap();
        assert_eq!(cfg.blocks.len(), 5);
        assert_eq!(cfg.params.len(), 1);
        assert_eq!(cfg.symbolic_vars.len(), 1);
        let process_blk = cfg.blocks.iter().find(|b| b.name == "process").unwrap();
        assert!(process_blk
            .unmodeled_reason
            .as_deref()
            .unwrap_or("")
            .contains("call:@ext_sink"));
        let early_blk = cfg.blocks.iter().find(|b| b.name == "early_exit").unwrap();
        assert!(early_blk.unmodeled_reason.is_none());
    }

    /// Anti-OOM regression invariant: 32 sequential CFG diamonds with phi nodes
    /// (which would allocate > 2^32 = 4B nodes / >16 GB under naive tree cloning!)
    /// MUST stay strictly linear (< 2,500 AST nodes) under Tseitin lowering.
    #[test]
    fn test_32_diamond_cfg_linear_ast_bound() {
        let mut ir = String::from("define i32 @deep_diamonds(i32 %x) {\nentry:\n  br label %d0\n");
        for i in 0..32 {
            let prev_v = if i == 0 {
                "%x".to_string()
            } else {
                format!("%m{}", i - 1)
            };
            let next_d = if i + 1 < 32 {
                format!("d{}", i + 1)
            } else {
                "exit".to_string()
            };
            ir.push_str(&format!(
                "d{i}:\n  %b{i} = and i32 {prev_v}, {mask}\n  %c{i} = icmp eq i32 %b{i}, 0\n  br i1 %c{i}, label %t{i}, label %f{i}\n\
                 t{i}:\n  %tv{i} = add i32 {prev_v}, 1\n  br label %j{i}\n\
                 f{i}:\n  %fv{i} = xor i32 {prev_v}, 3\n  br label %j{i}\n\
                 j{i}:\n  %m{i} = phi i32 [ %tv{i}, %t{i} ], [ %fv{i}, %f{i} ]\n  br label %{next_d}\n",
                mask = 1u32 << (i % 16)
            ));
        }
        ir.push_str("exit:\n  ret i32 %m31\n}\n");

        let module = parse_module_lenient(&ir).unwrap();
        let cfg = lower_function_blocks(&module.functions[0], &module).unwrap();
        let last_blk = cfg.blocks.last().unwrap();
        let nodes = count_formula_nodes(&last_blk.entry_pc);
        assert!(
            nodes < 2_500,
            "Tseitin linear-space bound violated: got {nodes} AST nodes on 32 diamonds"
        );
    }

    /// Anti-OOM regression invariant: 24 sequential CFG diamonds storing to local `alloca`
    /// variables MUST stay strictly linear under Tseitin memory-array binding (preventing
    /// the 2^24 `Term::Ite` memory blowup on Clang -O0 kernel functions).
    #[test]
    fn test_24_diamond_alloca_cfg_linear_ast_bound() {
        let mut ir = String::from(
            "define i32 @deep_alloca_diamonds(i32 %x) {\nentry:\n  %acc = alloca i32, align 4\n  store i32 %x, ptr %acc, align 4\n  br label %d0\n",
        );
        for i in 0..24 {
            let next_d = if i + 1 < 24 {
                format!("d{}", i + 1)
            } else {
                "exit".to_string()
            };
            ir.push_str(&format!(
                "d{i}:\n  %v{i} = load i32, ptr %acc, align 4\n  %c{i} = icmp eq i32 %v{i}, {i}\n  br i1 %c{i}, label %t{i}, label %f{i}\n\
                 t{i}:\n  %tv{i} = add i32 %v{i}, 1\n  store i32 %tv{i}, ptr %acc, align 4\n  br label %j{i}\n\
                 f{i}:\n  %fv{i} = xor i32 %v{i}, 3\n  store i32 %fv{i}, ptr %acc, align 4\n  br label %j{i}\n\
                 j{i}:\n  br label %{next_d}\n"
            ));
        }
        ir.push_str("exit:\n  %r = load i32, ptr %acc, align 4\n  ret i32 %r\n}\n");

        let module = parse_module_lenient(&ir).unwrap();
        let cfg = lower_function_blocks(&module.functions[0], &module).unwrap();
        let total_nodes: usize = cfg
            .tseitin_defs
            .iter()
            .map(|d| count_formula_nodes(&d.to_formula()))
            .sum();
        assert!(
            total_nodes < 12_000,
            "Tseitin alloca linear-space bound violated: got {total_nodes} AST nodes on 24 alloca diamonds"
        );
    }
}
