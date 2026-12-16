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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
use crate::lower::{Obligation, ParamInfo};
use crate::refcount::{
    classify_alloc_call, classify_free_call, classify_refcount_call, infer_slab_object_size,
    push_free_liveness_obligation, push_refcount_underflow_obligation, push_uaf_obligation,
    AllocSpec, RefcountCallKind, RefcountEmitCtx,
};
use crate::size_overflow::{analyze_size_flow, size_overflow_formula};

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
    /// Returns the defined Tseitin variable name.
    pub fn var_name(&self) -> &str {
        match self {
            TseitinDef::BoolDef { var, .. }
            | TseitinDef::BvDef { var, .. }
            | TseitinDef::TermDef { var, .. } => var.as_str(),
        }
    }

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

/// Backward cone-of-influence slicer over linear-space [`LoweredCfg`] Tseitin definitions.
///
/// Materializes only the transitive Tseitin definitions and side constraints reachable from an
/// individual obligation's `hypotheses` and `goal`, preventing $\Theta(K \cdot M)$ RAM blowup
/// and multi-megabyte SMT scripts on large unrolled functions.
pub struct TseitinSlicer<'a> {
    defs: &'a [TseitinDef],
    side_constraints: &'a [Formula],
    def_rhs_vars: Vec<Vec<String>>,
    side_vars: Vec<Vec<String>>,
    def_by_var: HashMap<&'a str, usize>,
    side_by_var: HashMap<String, Vec<usize>>,
    const_sides: Vec<usize>,
}

impl<'a> TseitinSlicer<'a> {
    /// Builds a lookup index over topological `defs` and non-definitional `side_constraints`.
    pub fn new(defs: &'a [TseitinDef], side_constraints: &'a [Formula]) -> Self {
        let mut def_by_var = HashMap::with_capacity(defs.len());
        let mut def_rhs_vars = Vec::with_capacity(defs.len());
        for (idx, def) in defs.iter().enumerate() {
            def_by_var.insert(def.var_name(), idx);
            let mut vars = HashSet::new();
            match def {
                TseitinDef::BoolDef { rhs, .. } => rhs.free_vars(&mut vars),
                TseitinDef::BvDef { rhs, .. } | TseitinDef::TermDef { rhs, .. } => {
                    rhs.free_vars(&mut vars)
                }
            }
            def_rhs_vars.push(vars.into_iter().collect());
        }

        let mut side_vars = Vec::with_capacity(side_constraints.len());
        let mut side_by_var: HashMap<String, Vec<usize>> = HashMap::new();
        let mut const_sides = Vec::new();
        for (idx, sf) in side_constraints.iter().enumerate() {
            let mut vars = HashSet::new();
            sf.free_vars(&mut vars);
            let vlist: Vec<String> = vars.into_iter().collect();
            if vlist.is_empty() {
                const_sides.push(idx);
            } else {
                for v in &vlist {
                    side_by_var.entry(v.clone()).or_default().push(idx);
                }
            }
            side_vars.push(vlist);
        }

        Self {
            defs,
            side_constraints,
            def_rhs_vars,
            side_vars,
            def_by_var,
            side_by_var,
            const_sides,
        }
    }

    /// Number of Tseitin definitions in the lowered CFG.
    pub fn def_count(&self) -> usize {
        self.defs.len()
    }

    fn is_cfg_control_var(var: &str) -> bool {
        var.starts_with("__tbool.blk_")
            || var.starts_with("__tbool.edge_")
            || var.starts_with("__tbool.assume_")
            || var.starts_with("__tbool.req_")
    }

    fn is_mem_chain_var(var: &str) -> bool {
        var.starts_with("__tterm.mem")
            || var.starts_with("__tterm.wr")
            || var.starts_with("__tterm.rc")
            || var.starts_with("__tterm.fr")
    }

    fn materialize_from_masks(
        &self,
        ob: &Obligation,
        needed_defs: &[bool],
        needed_sides: &[bool],
    ) -> Obligation {
        let def_cnt = needed_defs.iter().filter(|&&b| b).count();
        let side_cnt = needed_sides.iter().filter(|&&b| b).count();
        let mut hyps = Vec::with_capacity(def_cnt + side_cnt + ob.hypotheses.len());
        for (i, def) in self.defs.iter().enumerate() {
            if needed_defs[i] {
                hyps.push(def.to_formula());
            }
        }
        for (j, sf) in self.side_constraints.iter().enumerate() {
            if needed_sides[j] {
                hyps.push(sf.clone());
            }
        }
        hyps.extend(ob.hypotheses.iter().cloned());

        Obligation {
            label: ob.label.clone(),
            kind: ob.kind.clone(),
            hypotheses: hyps,
            goal: ob.goal.clone(),
            dbg_id: ob.dbg_id,
            source_line: ob.source_line,
        }
    }

    /// Clones `ob` with a sound bounded dual-queue BFS local slice: prioritizes pure data/value
    /// definitions (`data_queue`) up to `max_defs` while capping CFG control-flow chains
    /// (`cfg_queue`) at `max_cfg_hops` and `<= 24` CFG defs (and memory chains at `<= 16` defs).
    /// Because every omitted definition or side constraint strictly weakens the hypothesis set
    /// ($\Gamma_{\text{local}} \subseteq \Gamma_{\text{full}}$), any dual-solver UNSAT on this
    /// slice is mathematically valid for the full obligation.
    pub fn materialize_local_prefix(
        &self,
        ob: &Obligation,
        max_cfg_hops: usize,
        max_defs: usize,
    ) -> Obligation {
        let mut needed_defs = vec![false; self.defs.len()];
        let mut needed_sides = vec![false; self.side_constraints.len()];
        let mut visited: HashSet<String> = HashSet::new();
        let mut goal_vars: HashSet<String> = HashSet::new();
        ob.goal.free_vars(&mut goal_vars);
        let mut hyp_vars: HashSet<String> = HashSet::new();
        for h in &ob.hypotheses {
            h.free_vars(&mut hyp_vars);
        }

        let mut data_queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        let mut cfg_queue: std::collections::VecDeque<(String, usize)> =
            std::collections::VecDeque::new();
        for v in goal_vars.into_iter().chain(hyp_vars.into_iter()) {
            if visited.insert(v.clone()) {
                if Self::is_cfg_control_var(&v) {
                    cfg_queue.push_back((v, 0));
                } else {
                    data_queue.push_back(v);
                }
            }
        }

        let mut expanded_defs = 0usize;
        let mut expanded_cfg = 0usize;
        let mut expanded_mem = 0usize;
        let mut expanded_sides = 0usize;

        while expanded_defs < max_defs {
            let next = if let Some(v) = data_queue.pop_front() {
                Some((v, 0usize, false))
            } else if let Some((v, hops)) = cfg_queue.pop_front() {
                Some((v, hops, true))
            } else {
                None
            };
            let Some((var, cfg_hops, is_cfg)) = next else {
                break;
            };
            if let Some(&didx) = self.def_by_var.get(var.as_str()) {
                let is_mem = Self::is_mem_chain_var(var.as_str());
                if is_cfg && (cfg_hops > max_cfg_hops || expanded_cfg >= 24) {
                    continue;
                }
                if is_mem && expanded_mem >= 16 {
                    continue;
                }
                if !needed_defs[didx] {
                    needed_defs[didx] = true;
                    expanded_defs += 1;
                    if is_cfg {
                        expanded_cfg += 1;
                    }
                    if is_mem {
                        expanded_mem += 1;
                    }
                    for rv in &self.def_rhs_vars[didx] {
                        if visited.insert(rv.clone()) {
                            if Self::is_cfg_control_var(rv.as_str()) {
                                cfg_queue.push_back((rv.clone(), cfg_hops + 1));
                            } else {
                                data_queue.push_back(rv.clone());
                            }
                        }
                    }
                }
            }
            if !is_cfg && !Self::is_mem_chain_var(var.as_str()) && expanded_sides < 32 {
                if let Some(sidxs) = self.side_by_var.get(var.as_str()) {
                    for &sidx in sidxs {
                        if expanded_sides >= 32 {
                            break;
                        }
                        if !needed_sides[sidx] {
                            needed_sides[sidx] = true;
                            expanded_sides += 1;
                            for sv in &self.side_vars[sidx] {
                                if !Self::is_cfg_control_var(sv.as_str())
                                    && visited.insert(sv.clone())
                                {
                                    data_queue.push_back(sv.clone());
                                }
                            }
                        }
                    }
                }
            }
        }

        self.materialize_from_masks(ob, &needed_defs, &needed_sides)
    }

    /// Clones `ob` with only the backward cone-of-influence slice of Tseitin definitions and
    /// side constraints reachable from `ob.hypotheses` and `ob.goal`.
    pub fn materialize_obligation(&self, ob: &Obligation) -> Obligation {
        let mut needed_defs = vec![false; self.defs.len()];
        let mut needed_sides = vec![false; self.side_constraints.len()];
        let mut visited: HashSet<String> = HashSet::new();
        ob.goal.free_vars(&mut visited);
        for h in &ob.hypotheses {
            h.free_vars(&mut visited);
        }
        let mut queue: Vec<String> = visited.iter().cloned().collect();

        for &sidx in &self.const_sides {
            needed_sides[sidx] = true;
        }

        while let Some(var) = queue.pop() {
            if let Some(&didx) = self.def_by_var.get(var.as_str()) {
                if !needed_defs[didx] {
                    needed_defs[didx] = true;
                    for rv in &self.def_rhs_vars[didx] {
                        if visited.insert(rv.clone()) {
                            queue.push(rv.clone());
                        }
                    }
                }
            }
            if let Some(sidxs) = self.side_by_var.get(var.as_str()) {
                for &sidx in sidxs {
                    if !needed_sides[sidx] {
                        needed_sides[sidx] = true;
                        for sv in &self.side_vars[sidx] {
                            if visited.insert(sv.clone()) {
                                queue.push(sv.clone());
                            }
                        }
                    }
                }
            }
        }

        self.materialize_from_masks(ob, &needed_defs, &needed_sides)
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
    /// Non-definitional constraints (parameter ABI assumptions, `!range`, symbolic allocation
    /// bounds) accumulated once across the function rather than cloned per obligation.
    pub side_constraints: Vec<Formula>,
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
    AliasedUnknown {
        tag: String,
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
            PtrVal::AliasedUnknown { tag } => PtrVal::AliasedUnknown { tag: tag.clone() },
        }
    }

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

    fn primary_obj(&self) -> u64 {
        match self {
            PtrVal::Base { obj, .. } => *obj,
            PtrVal::Union { true_ptr, .. } => true_ptr.primary_obj(),
            PtrVal::AliasedUnknown { .. } => u64::MAX,
        }
    }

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

    fn union_depth(&self) -> usize {
        match self {
            PtrVal::Union {
                true_ptr,
                false_ptr,
                ..
            } => 1 + true_ptr.union_depth().max(false_ptr.union_depth()),
            _ => 0,
        }
    }
}

/// Linearizes pointer `Phi`/`Select` joins (`\Theta(1)` per merge for matching object IDs,
/// depth-bounded at `<= 6` for distinct objects) so nested unrolled loops never hit `2^D`
/// exponential `PtrVal::Union` heap blowup.
fn merge_ptr_union(
    cond: Formula,
    true_ptr: PtrVal,
    false_ptr: PtrVal,
    mem: &mut FuzzMemCtx,
    tracked_objs: &HashSet<u64>,
) -> PtrVal {
    if true_ptr == false_ptr {
        return false_ptr;
    }
    if cond == Formula::True {
        return true_ptr;
    }
    if cond == Formula::False {
        return false_ptr;
    }
    if let (PtrVal::Base { obj: a, off: oa }, PtrVal::Base { obj: b, off: ob }) =
        (&true_ptr, &false_ptr)
    {
        if a == b {
            let joined_off = if oa == ob {
                oa.clone()
            } else {
                let ite = Term::Ite(Box::new(cond), Box::new(oa.clone()), Box::new(ob.clone()));
                mem.bind_bv_def("ptr_phi_off", ite, 64)
            };
            return PtrVal::Base {
                obj: *a,
                off: joined_off,
            };
        }
    }
    let next_depth = 1 + true_ptr.union_depth().max(false_ptr.union_depth());
    if next_depth <= 6 {
        return PtrVal::Union {
            cond: Box::new(cond),
            true_ptr: Box::new(true_ptr),
            false_ptr: Box::new(false_ptr),
        };
    }
    fn all_plain_external(pv: &PtrVal, mem: &FuzzMemCtx, tracked_objs: &HashSet<u64>) -> bool {
        match pv {
            PtrVal::Base { obj, .. } => {
                !tracked_objs.contains(obj)
                    && mem
                        .objects
                        .get(obj)
                        .is_some_and(|o| o.is_external && o.sym_size.is_none())
            }
            PtrVal::Union {
                true_ptr,
                false_ptr,
                ..
            } => {
                all_plain_external(true_ptr, mem, tracked_objs)
                    && all_plain_external(false_ptr, mem, tracked_objs)
            }
            PtrVal::AliasedUnknown { .. } => false,
        }
    }
    if all_plain_external(&true_ptr, mem, tracked_objs)
        && all_plain_external(&false_ptr, mem, tracked_objs)
    {
        let obj = mem.fresh_external("ptr_merge".to_string());
        PtrVal::Base {
            obj,
            off: Term::bv_lit(0, 64),
        }
    } else {
        let id = mem.next_tseitin_id;
        mem.next_tseitin_id += 1;
        PtrVal::AliasedUnknown {
            tag: format!("ptr_merge_{id}"),
        }
    }
}

fn eval_ptr_liveness(
    pval: &PtrVal,
    cur_mem: &GlobalMemState,
    mem: &mut FuzzMemCtx,
) -> (Term, Term) {
    match pval {
        PtrVal::Base { obj, .. } => {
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
            (rc, fr)
        }
        PtrVal::Union {
            cond,
            true_ptr,
            false_ptr,
        } => {
            let (trc, tfr) = eval_ptr_liveness(true_ptr, cur_mem, mem);
            let (frc, ffr) = eval_ptr_liveness(false_ptr, cur_mem, mem);
            let rc = if trc == frc {
                trc
            } else {
                let ite = Term::Ite(Box::new((**cond).clone()), Box::new(trc), Box::new(frc));
                mem.bind_bv_def("u_rc", ite, 32)
            };
            let fr = if tfr == ffr {
                tfr
            } else {
                let ite = Term::Ite(Box::new((**cond).clone()), Box::new(tfr), Box::new(ffr));
                mem.bind_bv_def("u_fr", ite, 1)
            };
            (rc, fr)
        }
        PtrVal::AliasedUnknown { .. } => (Term::bv_lit(1, 32), Term::bv_lit(0, 1)),
    }
}

fn collect_ptr_obj_conds(
    pval: &PtrVal,
    path: Formula,
    mem: &mut FuzzMemCtx,
    out: &mut BTreeMap<u64, Formula>,
) {
    match pval {
        PtrVal::Base { obj, .. } => {
            if *obj == u64::MAX {
                return;
            }
            let next = match out.get(obj) {
                None => path,
                Some(prev) if *prev == Formula::True || path == Formula::True => Formula::True,
                Some(prev) => {
                    let comb = Formula::or(vec![prev.clone(), path]);
                    mem.bind_bool_def("ptr_leaf", comb)
                }
            };
            out.insert(*obj, next);
        }
        PtrVal::Union {
            cond,
            true_ptr,
            false_ptr,
        } => {
            let t_raw = simplify_conjuncts(&[path.clone(), (**cond).clone()]);
            let t_path = mem.bind_bool_def("ptr_t", t_raw);
            let f_raw = simplify_conjuncts(&[path, Formula::negate((**cond).clone())]);
            let f_path = mem.bind_bool_def("ptr_f", f_raw);
            collect_ptr_obj_conds(true_ptr, t_path, mem, out);
            collect_ptr_obj_conds(false_ptr, f_path, mem, out);
        }
        PtrVal::AliasedUnknown { .. } => {}
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Val {
    Bv(Term, u32),
    Bool(Formula),
    Ptr(PtrVal),
    Tuple(Vec<Val>),
}

const SENTINEL_NULL_OBJ: u64 = 1u64 << 30;
const SENTINEL_INT_OBJ: u64 = (1u64 << 30) + 1;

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

#[derive(Clone, Debug)]
struct ObjInfo {
    size: u64,
    sym_size: Option<Term>,
    is_external: bool,
    is_zero_init: bool,
    tag: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GlobalMemState {
    mem: Term,
    written: Term,
    refcounts: BTreeMap<u64, Term>,
    freed: BTreeMap<u64, Term>,
    alloc_state: AllocatorState,
    aliased_objs: BTreeSet<u64>,
    bulk_init: BTreeMap<u64, Formula>,
    ext_modified_locals: BTreeSet<u64>,
    local_stores_since_ext: BTreeMap<u64, BTreeSet<i128>>,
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
    bv_bounds: HashMap<String, probare_ir::BitBounds>,
    side_constraints: Vec<Formula>,
    tseitin_formulas: Vec<Formula>,
    compact: bool,
    next_tseitin_id: usize,
}

impl FuzzMemCtx {
    fn new(compact: bool) -> Self {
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
                aliased_objs: BTreeSet::new(),
                bulk_init: BTreeMap::new(),
                ext_modified_locals: BTreeSet::new(),
                local_stores_since_ext: BTreeMap::new(),
            },
            ext_generation: HashMap::new(),
            ext_read_memo: HashMap::new(),
            symbolic_vars: Vec::new(),
            seen_sym_names: HashSet::new(),
            tseitin_defs: Vec::new(),
            bv_bounds: HashMap::new(),
            side_constraints: Vec::new(),
            tseitin_formulas: Vec::new(),
            compact,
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

    fn push_side_constraint(&mut self, f: Formula) {
        if !self.compact {
            self.tseitin_formulas.push(f.clone());
        }
        self.side_constraints.push(f);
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
        if !self.compact {
            self.tseitin_formulas.push(def.to_formula());
        }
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
        let bounds = probare_ir::infer_term_bit_bounds(&rhs, width, &|name| {
            self.bv_bounds.get(name).copied()
        });
        if bounds.u_bits < width || bounds.s_bits < width {
            self.bv_bounds.insert(var.clone(), bounds);
        }
        let def = TseitinDef::BvDef {
            var: var.clone(),
            width,
            rhs,
        };
        if !self.compact {
            self.tseitin_formulas.push(def.to_formula());
        }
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
        if !self.compact {
            self.tseitin_formulas.push(def.to_formula());
        }
        self.tseitin_defs.push(def);
        Term::var(var, sort)
    }

    fn snapshot_hypotheses(&self, active_pc: &Formula) -> Vec<Formula> {
        if self.compact {
            if *active_pc == Formula::True {
                return Vec::new();
            }
            return vec![active_pc.clone()];
        }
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
        if self.compact {
            return active_pc.clone();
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
                sym_size: None,
                is_external: false,
                is_zero_init: false,
                tag,
            },
        );
        id
    }

    fn fresh_sym_local(&mut self, sym_size: Term, is_zero_init: bool, tag: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjInfo {
                size: 0,
                sym_size: Some(sym_size),
                is_external: false,
                is_zero_init,
                tag,
            },
        );
        id
    }

    fn fresh_external_sized(&mut self, size: u64, sym_size: Option<Term>, tag: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(
            id,
            ObjInfo {
                size,
                sym_size,
                is_external: true,
                is_zero_init: false,
                tag,
            },
        );
        self.ext_generation.insert(id, 0);
        id
    }

    fn fresh_external(&mut self, tag: String) -> u64 {
        self.fresh_external_sized(0x1_0000, None, tag)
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

fn addrs_disjoint(a: &Term, b: &Term) -> bool {
    match (decompose_addr(a), decompose_addr(b)) {
        (Some((oa, off_a)), Some((ob, off_b))) => {
            oa != ob || matches!((off_a, off_b), (Some(x), Some(y)) if x != y)
        }
        _ => matches!((a, b), (Term::BitVecLit(sa, 64), Term::BitVecLit(ta, 64)) if sa != ta),
    }
}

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
                    (Term::BitVecLit(sa, 64), Term::BitVecLit(ta, 64)) if sa == ta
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

fn oob_goal_for_info(off: &Term, info: Option<&ObjInfo>, bytes: u64) -> Formula {
    let Some(info) = info else {
        return oob_goal(off, 8, bytes);
    };
    if let Some(ref sym_sz) = info.sym_size {
        let access_sz = Term::bv_lit(bytes as u128, 64);
        let fits_len = Formula::BvULe(Box::new(access_sz.clone()), Box::new(sym_sz.clone()));
        let max_off = Term::BVSub(Box::new(sym_sz.clone()), Box::new(access_sz));
        let off_ok = Formula::BvULe(Box::new(off.clone()), Box::new(max_off));
        Formula::and(vec![fits_len, off_ok])
    } else {
        oob_goal(off, info.size, bytes)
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
        Operand::ConstPtrInt(v) => Term::bv_lit(to_twos_complement(*v, width), width),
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
        Operand::ConstNull => (
            PtrVal::Base {
                obj: SENTINEL_NULL_OBJ,
                off: Term::bv_lit(0, 64),
            },
            true,
        ),
        Operand::ConstPtrInt(v) => (
            PtrVal::Base {
                obj: SENTINEL_INT_OBJ,
                off: Term::bv_lit((*v as u64) as u128, 64),
            },
            true,
        ),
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
        Operand::GlobalOffset(gname, goff) => {
            let id = *global_objs
                .entry(gname.clone())
                .or_insert_with(|| mem.fresh_external(format!("global_{gname}")));
            (
                PtrVal::Base {
                    obj: id,
                    off: Term::bv_lit((*goff as u64) as u128, 64),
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
    lower_function_blocks_with_config(func, module, &func.assumptions)
}

/// Lowers an (already loop-unrolled) [`Function`] with merged verification [`FunctionAssumptions`].
pub fn lower_function_blocks_with_config(
    func: &Function,
    module: &Module,
    assumptions: &FunctionAssumptions,
) -> LlvmResult<LoweredCfg> {
    lower_function_blocks_impl(func, module, assumptions, false)
}

/// Lowers an (already loop-unrolled) [`Function`] into compact per-block obligations paired
/// with [`TseitinSlicer`] (zero quadratic AST cloning across blocks or obligations).
pub fn lower_function_blocks_compact(
    func: &Function,
    module: &Module,
    assumptions: &FunctionAssumptions,
) -> LlvmResult<LoweredCfg> {
    lower_function_blocks_impl(func, module, assumptions, true)
}

fn lower_function_blocks_impl(
    func: &Function,
    module: &Module,
    assumptions: &FunctionAssumptions,
    compact: bool,
) -> LlvmResult<LoweredCfg> {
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

    let mut mem = FuzzMemCtx::new(compact);
    let mut ssa: HashMap<String, Val> = HashMap::new();
    let mut global_objs: HashMap<String, u64> = HashMap::new();
    let mut params: Vec<ParamInfo> = Vec::new();

    let (size_ops, size_vars) = analyze_size_flow(func);
    for (pidx, (pname, pty)) in func.params.iter().enumerate() {
        match pty {
            Type::Int(w) if (1..=1026).contains(w) => {
                let qname = format!("{}.{}", func.name, pname);
                let p_term = Term::var(qname.clone(), Sort::BitVec(*w));
                for f in int_assumption_formulas(&p_term, *w, pname, pidx, assumptions) {
                    mem.push_side_constraint(f);
                }
                if size_vars.contains(pname) && !is_size_like_name(pname) {
                    if let Some(cf) = cap_symbolic_size_formula(&p_term, *w, assumptions.max_size) {
                        mem.push_side_constraint(cf);
                    }
                }
                ssa.insert(pname.clone(), Val::Bv(p_term, *w));
                params.push(ParamInfo {
                    name: qname,
                    sort: Sort::BitVec(*w),
                });
            }
            Type::Ptr => {
                let mut obj_sym_sz = None;
                if let Some(pa) = assumptions.merged_for_param(pname, pidx) {
                    if pa.min_bytes.is_some() || pa.max_bytes.is_some() || pa.non_null {
                        let sz_name = format!("{}.{pname}.size", func.name);
                        let sz_term = Term::var(sz_name.clone(), Sort::BitVec(64));
                        for f in ptr_size_assumption_formulas(&sz_term, pname, pidx, assumptions) {
                            mem.push_side_constraint(f);
                        }
                        params.push(ParamInfo {
                            name: sz_name,
                            sort: Sort::BitVec(64),
                        });
                        obj_sym_sz = Some(sz_term);
                    }
                }
                let fixed_sz = assumptions
                    .merged_for_param(pname, pidx)
                    .and_then(|a| a.min_bytes)
                    .unwrap_or(0x1_0000);
                let obj = mem.fresh_external_sized(fixed_sz, obj_sym_sz, format!("param_{pname}"));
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
    let mut ptr_prov: HashMap<String, PtrVal> = HashMap::new();
    for sid in [SENTINEL_NULL_OBJ, SENTINEL_INT_OBJ] {
        mem.objects.insert(
            sid,
            ObjInfo {
                size: 0,
                sym_size: None,
                is_external: false,
                is_zero_init: false,
                tag: "sentinel".to_string(),
            },
        );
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
                        let id = match (spec.size_arg, spec.count_arg) {
                            (Some(sidx), Some(cidx)) => match (args.get(cidx), args.get(sidx)) {
                                (
                                    Some((Operand::ConstInt(cnt), _)),
                                    Some((Operand::ConstInt(sz), _)),
                                ) if *cnt > 0 && *sz > 0 => {
                                    let rid = mem.fresh_local(
                                        (*cnt as u64).saturating_mul(*sz as u64),
                                        format!("heap_{res}"),
                                    );
                                    if spec.zero_init {
                                        if let Some(o) = mem.objects.get_mut(&rid) {
                                            o.is_zero_init = true;
                                        }
                                    }
                                    rid
                                }
                                _ => {
                                    let sym = Term::var(
                                        format!("{}.{res}.alloc_size", func.name),
                                        Sort::BitVec(64),
                                    );
                                    mem.fresh_sym_local(sym, spec.zero_init, format!("heap_{res}"))
                                }
                            },
                            (Some(sidx), None) => match args.get(sidx) {
                                Some((Operand::ConstInt(n), _)) if *n > 0 => {
                                    let rid = mem.fresh_local(*n as u64, format!("heap_{res}"));
                                    if spec.zero_init {
                                        if let Some(o) = mem.objects.get_mut(&rid) {
                                            o.is_zero_init = true;
                                        }
                                    }
                                    rid
                                }
                                Some(_) => {
                                    let sym = Term::var(
                                        format!("{}.{res}.alloc_size", func.name),
                                        Sort::BitVec(64),
                                    );
                                    mem.fresh_sym_local(sym, spec.zero_init, format!("heap_{res}"))
                                }
                                None => {
                                    let sz = infer_slab_object_size(func, module, res).max(8);
                                    mem.fresh_local(sz, format!("heap_{res}"))
                                }
                            },
                            (None, _) => {
                                let sz = infer_slab_object_size(func, module, res).max(8);
                                let rid = mem.fresh_local(sz, format!("heap_{res}"));
                                if spec.zero_init {
                                    if let Some(o) = mem.objects.get_mut(&rid) {
                                        o.is_zero_init = true;
                                    }
                                }
                                rid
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
    let has_indirect_calls = func.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, Inst::IndirectCall { .. }))
    });
    let has_local_allocas = !alloca_obj.is_empty() || !alloc_calls.is_empty() || has_indirect_calls;
    let mut ptr_slot_store: HashMap<u64, PtrVal> = HashMap::new();
    let mut escaped_objs: BTreeSet<u64> = mem
        .objects
        .iter()
        .filter(|(_, o)| o.is_external)
        .map(|(&id, _)| id)
        .collect();
    for &(oid, _) in alloc_calls.values() {
        escaped_objs.insert(oid);
    }

    let block_map: HashMap<String, &Block> =
        func.blocks.iter().map(|b| (b.name.clone(), b)).collect();
    // Stores 1-node Tseitin edge variables (`Formula::True` / `Formula::False` / `Formula::Var`)
    let mut edge_cond: HashMap<(String, String), Formula> = HashMap::new();
    let mut edge_desc: HashMap<(String, String), String> = HashMap::new();
    let mut block_mem: HashMap<String, GlobalMemState> = HashMap::new();
    let select_guarded = crate::lower::collect_select_guarded_binops(func);
    type DeferredPoisonMap = HashMap<String, Vec<(String, Formula, Option<u64>, Option<u32>)>>;
    let mut deferred_poison: DeferredPoisonMap = HashMap::new();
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
            let mut aliased_joined: BTreeSet<u64> = BTreeSet::new();
            let mut bulk_keys: BTreeSet<u64> = BTreeSet::new();
            let mut ext_mod_joined: BTreeSet<u64> = BTreeSet::new();
            for p in &b_preds {
                let ec = edge_cond
                    .get(&(p.clone(), bname.clone()))
                    .cloned()
                    .unwrap_or(Formula::False);
                let pred_m = block_mem
                    .get(p)
                    .cloned()
                    .unwrap_or_else(|| mem.initial_mem.clone());
                aliased_joined.extend(pred_m.aliased_objs.iter().copied());
                bulk_keys.extend(pred_m.bulk_init.keys().copied());
                ext_mod_joined.extend(pred_m.ext_modified_locals.iter().copied());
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
                        for (ci, c) in j.free_list.iter_mut().enumerate() {
                            c.addr = mem.bind_bv_def(
                                &format!("chk_addr_{block_index}_{ci}"),
                                std::mem::replace(&mut c.addr, Term::bv_lit(0, 64)),
                                64,
                            );
                            c.size = mem.bind_bv_def(
                                &format!("chk_sz_{block_index}_{ci}"),
                                std::mem::replace(&mut c.size, Term::bv_lit(0, 32)),
                                32,
                            );
                            c.next_free = mem.bind_bv_def(
                                &format!("chk_nf_{block_index}_{ci}"),
                                std::mem::replace(&mut c.next_free, Term::bv_lit(0, 64)),
                                64,
                            );
                            c.prev_free = mem.bind_bv_def(
                                &format!("chk_pf_{block_index}_{ci}"),
                                std::mem::replace(&mut c.prev_free, Term::bv_lit(0, 64)),
                                64,
                            );
                            c.is_free = mem.bind_bv_def(
                                &format!("chk_fr_{block_index}_{ci}"),
                                std::mem::replace(&mut c.is_free, Term::bv_lit(0, 1)),
                                1,
                            );
                        }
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
            let mut bulk_joined: BTreeMap<u64, Formula> = BTreeMap::new();
            for oid in bulk_keys {
                let all_true = !b_preds.is_empty()
                    && b_preds.iter().all(|p| {
                        block_mem
                            .get(p)
                            .and_then(|pm| pm.bulk_init.get(&oid))
                            .is_some_and(|f| *f == Formula::True)
                    });
                if all_true {
                    bulk_joined.insert(oid, Formula::True);
                } else {
                    let mut disj = Vec::new();
                    for p in &b_preds {
                        let ec = edge_cond
                            .get(&(p.clone(), bname.clone()))
                            .cloned()
                            .unwrap_or(Formula::False);
                        if let Some(pf) = block_mem.get(p).and_then(|pm| pm.bulk_init.get(&oid)) {
                            if *pf != Formula::False {
                                disj.push(simplify_conjuncts(&[ec, pf.clone()]));
                            }
                        }
                    }
                    if !disj.is_empty() {
                        let raw = simplify_disjuncts(&disj);
                        let bdef = mem.bind_bool_def(&format!("binit_{oid}_{block_index}"), raw);
                        bulk_joined.insert(oid, bdef);
                    }
                }
            }
            let mut local_stores_joined: BTreeMap<u64, BTreeSet<i128>> = BTreeMap::new();
            for &oid in &ext_mod_joined {
                if b_preds.is_empty() {
                    continue;
                }
                let mut iter = b_preds.iter().map(|p| {
                    block_mem
                        .get(p)
                        .filter(|pm| pm.ext_modified_locals.contains(&oid))
                        .and_then(|pm| pm.local_stores_since_ext.get(&oid))
                });
                if let Some(Some(first_set)) = iter.next() {
                    let mut inter = first_set.clone();
                    let mut ok = true;
                    for item in iter {
                        match item {
                            Some(s) => inter.retain(|v| s.contains(v)),
                            None => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && !inter.is_empty() {
                        local_stores_joined.insert(oid, inter);
                    }
                }
            }
            cur_mem = GlobalMemState {
                mem: mem_term.unwrap_or_else(|| mem.initial_mem.mem.clone()),
                written: wr_term.unwrap_or_else(|| mem.initial_mem.written.clone()),
                refcounts: rc_joined,
                freed: fr_joined,
                alloc_state: alloc_joined.unwrap_or_else(|| mem.initial_mem.alloc_state.clone()),
                aliased_objs: aliased_joined,
                bulk_init: bulk_joined,
                ext_modified_locals: ext_mod_joined,
                local_stores_since_ext: local_stores_joined,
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
                            Some(rest) => merge_ptr_union(ec, pv, rest, &mut mem, &tracked_objs),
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
                    let defer_this = select_guarded.contains(result);
                    let mut add_ob = |kind: &str, goal: Formula| {
                        if defer_this {
                            deferred_poison.entry(result.clone()).or_default().push((
                                kind.to_string(),
                                goal,
                                dbg_id,
                                source_line,
                            ));
                        } else {
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, result, kind),
                                kind: kind.to_string(),
                                hypotheses: hyps.clone(),
                                goal,
                                dbg_id,
                                source_line,
                            });
                        }
                    };
                    let is_neg_zero =
                        matches!(op, BinOp::Sub) && *nsw && matches!(lhs, Operand::ConstInt(0));
                    match op {
                        BinOp::Add => {
                            if *nsw {
                                add_ob("AddNsw", probare_ir::c_add_nsw(lt.clone(), rt.clone(), w));
                            }
                            if *nuw {
                                add_ob("AddNuw", probare_ir::c_add_nuw(lt.clone(), rt.clone(), w));
                            }
                        }
                        BinOp::Sub => {
                            if is_neg_zero {
                                add_ob("NegMin", probare_ir::c_neg(rt.clone(), w));
                            } else if *nsw {
                                add_ob("SubNsw", probare_ir::c_sub_nsw(lt.clone(), rt.clone(), w));
                            }
                            if *nuw {
                                add_ob("SubNuw", probare_ir::c_sub_nuw(lt.clone(), rt.clone(), w));
                            }
                        }
                        BinOp::Mul => {
                            if *nsw {
                                let goal = probare_ir::c_mul_nsw_with_bounds(
                                    lt.clone(),
                                    rt.clone(),
                                    w,
                                    &|name| mem.bv_bounds.get(name).copied(),
                                );
                                add_ob("MulNsw", goal);
                            }
                            if *nuw {
                                let goal = probare_ir::c_mul_nuw_with_bounds(
                                    lt.clone(),
                                    rt.clone(),
                                    w,
                                    &|name| mem.bv_bounds.get(name).copied(),
                                );
                                add_ob("MulNuw", goal);
                            }
                        }
                        BinOp::SDiv => {
                            add_ob("DivZero", probare_ir::c_sdiv(lt.clone(), rt.clone(), w))
                        }
                        BinOp::SRem => {
                            add_ob("DivZero", probare_ir::c_srem(lt.clone(), rt.clone(), w))
                        }
                        BinOp::UDiv => {
                            add_ob("DivZero", probare_ir::c_udiv(lt.clone(), rt.clone(), w))
                        }
                        BinOp::URem => {
                            add_ob("DivZero", probare_ir::c_urem(lt.clone(), rt.clone(), w))
                        }
                        BinOp::Shl => {
                            add_ob("ShiftRange", probare_ir::c_shl(lt.clone(), rt.clone(), w))
                        }
                        BinOp::LShr => {
                            add_ob("ShiftRange", probare_ir::c_lshr(lt.clone(), rt.clone(), w))
                        }
                        BinOp::AShr => {
                            add_ob("ShiftRange", probare_ir::c_ashr(lt.clone(), rt.clone(), w))
                        }
                        _ => {}
                    }
                    if size_ops.contains_key(result) {
                        if let Some(ovf_goal) =
                            size_overflow_formula(*op, lt.clone(), rt.clone(), w)
                        {
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, result, "SizeOverflow"),
                                kind: "SizeOverflow".to_string(),
                                hypotheses: hyps.clone(),
                                goal: ovf_goal,
                                dbg_id,
                                source_line,
                            });
                        }
                    }
                    let prov_side = match (lhs, rhs) {
                        (Operand::Local(ln), r) if ptr_prov.contains_key(ln) => {
                            Some((ptr_prov[ln].clone(), r))
                        }
                        (l, Operand::Local(rn))
                            if matches!(op, BinOp::Add) && ptr_prov.contains_key(rn) =>
                        {
                            Some((ptr_prov[rn].clone(), l))
                        }
                        _ => None,
                    };
                    if let Some((pv, other_op)) = prov_side {
                        match op {
                            BinOp::Add => {
                                let dt = operand_to_term_fuzz(
                                    other_op, 64, &func.name, &mut ssa, &mut mem,
                                );
                                ptr_prov.insert(result.clone(), pv.add_offset(&dt));
                            }
                            BinOp::Sub => {
                                let dt = operand_to_term_fuzz(
                                    other_op, 64, &func.name, &mut ssa, &mut mem,
                                );
                                ptr_prov.insert(result.clone(), pv.sub_offset(&dt));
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
                    let hyps_sel = mem.snapshot_hypotheses(&active_pc);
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
                                        hypotheses: hyps_sel.clone(),
                                        goal: Formula::implies(lane_cond.clone(), goal.clone()),
                                        dbg_id: *od,
                                        source_line: *ol,
                                    });
                                }
                            }
                        }
                    };
                    flush_lane(t, cf.clone(), "t");
                    flush_lane(f, Formula::negate(cf.clone()), "f");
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
                            Val::Ptr(merge_ptr_union(cf, tp, fp, &mut mem, &tracked_objs)),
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
                    if *inbounds && base_pval.is_aliased(&cur_mem.aliased_objs) {
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        obligations.push(Obligation {
                            label: obligation_label(
                                &func.name,
                                bname,
                                result,
                                "IndirectCallAliasUnknown",
                            ),
                            kind: "IndirectCallAliasUnknown".to_string(),
                            hypotheses: hyps,
                            goal: Formula::False,
                            dbg_id,
                            source_line,
                        });
                    } else if *inbounds && is_local {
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
                    if pval.is_aliased(&cur_mem.aliased_objs) {
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        obligations.push(Obligation {
                            label: obligation_label(
                                &func.name,
                                bname,
                                result,
                                "IndirectCallAliasUnknown",
                            ),
                            kind: "IndirectCallAliasUnknown".to_string(),
                            hypotheses: hyps,
                            goal: Formula::False,
                            dbg_id,
                            source_line,
                        });
                        if *ty == Type::Ptr {
                            ssa.insert(
                                result.clone(),
                                Val::Ptr(PtrVal::AliasedUnknown {
                                    tag: format!("{}.{result}.aliased_ptr", func.name),
                                }),
                            );
                        } else if *ty == Type::Int(1) {
                            let sym = mem.fresh_sym_bv(&func.name, result, 1);
                            ssa.insert(
                                result.clone(),
                                Val::Bool(Formula::eq(sym, Term::bv_lit(1, 1))),
                            );
                        } else {
                            let w = int_width_opt(ty).unwrap_or(64);
                            let sym = mem.fresh_sym_bv(&func.name, result, w);
                            ssa.insert(result.clone(), Val::Bv(sym, w));
                        }
                        unmodeled_reasons.push("indirect_call_alias_load".to_string());
                        continue;
                    }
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
                            PtrVal::Union { .. } | PtrVal::AliasedUnknown { .. } => {
                                Term::bv_lit(0, 64)
                            }
                        };
                        let sym = mem.read_external(&func.name, obj, &off_term, result, w);
                        if size_ops.contains_key(result) || is_size_like_name(result) {
                            if let Some(cf) =
                                cap_symbolic_size_formula(&sym, w, assumptions.max_size)
                            {
                                mem.push_side_constraint(cf);
                            }
                        }
                        ssa.insert(result.clone(), Val::Bv(sym, w));
                        unmodeled_reasons.push(format!("external_load:{result}"));
                    } else if let PtrVal::Base { obj, off } = &pval {
                        let info_opt = mem.objects.get(obj).cloned();
                        let is_zero = info_opt.as_ref().is_some_and(|i| i.is_zero_init);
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
                            goal: oob_goal_for_info(off, info_opt.as_ref(), bytes),
                            dbg_id,
                            source_line,
                        });
                        let binit = cur_mem
                            .bulk_init
                            .get(obj)
                            .cloned()
                            .unwrap_or(Formula::False);
                        if !is_zero && binit != Formula::True {
                            let raw_uninit = uninit_goal(&cur_mem.written, *obj, off, bytes);
                            let goal = if binit == Formula::False {
                                raw_uninit
                            } else {
                                Formula::or(vec![binit, raw_uninit])
                            };
                            obligations.push(Obligation {
                                label: obligation_label(&func.name, bname, result, "Uninit"),
                                kind: "Uninit".to_string(),
                                hypotheses: hyps,
                                goal,
                                dbg_id,
                                source_line,
                            });
                        }
                        let locally_written = !cur_mem.ext_modified_locals.contains(obj)
                            || matches!(off, Term::BitVecLit(c, 64) if (0..bytes as i128).all(|k| {
                                cur_mem
                                    .local_stores_since_ext
                                    .get(obj)
                                    .is_some_and(|s| s.contains(&(*c as i128 + k)))
                            }));
                        let bound = if locally_written {
                            let loaded = load_bytes(&cur_mem.mem, *obj, off, bytes, w);
                            mem.bind_bv_def(result, loaded, w)
                        } else {
                            mem.read_external(&func.name, *obj, off, result, w)
                        };
                        if let Some(&(lo, hi)) =
                            func.inst_ranges.get(&(bname.clone(), result.clone()))
                        {
                            if let Some(rf) =
                                crate::assumptions::half_open_range_formula(&bound, w, lo, hi)
                            {
                                mem.push_side_constraint(rf);
                            }
                        }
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
                    if *ty == Type::Ptr {
                        let (val_pv, _) =
                            operand_to_ptrval_fuzz(val, &mut ssa, &mut mem, &mut global_objs);
                        val_pv.collect_objs(&mut escaped_objs);
                    }
                    if pval.is_aliased(&cur_mem.aliased_objs) {
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func
                            .inst_dbg
                            .get(&(bname.clone(), "store".to_string()))
                            .copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        obligations.push(Obligation {
                            label: obligation_label(
                                &func.name,
                                bname,
                                "store",
                                "IndirectCallAliasUnknown",
                            ),
                            kind: "IndirectCallAliasUnknown".to_string(),
                            hypotheses: hyps,
                            goal: Formula::False,
                            dbg_id,
                            source_line,
                        });
                        let havoc_id = mem.next_tseitin_id;
                        mem.next_tseitin_id += 1;
                        cur_mem.mem = Term::var(
                            format!("{}.aliased_store_mem.{havoc_id}", func.name),
                            Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                        );
                        ptr_slot_store.clear();
                        for g in mem.ext_generation.values_mut() {
                            *g += 1;
                        }
                        mem.ext_read_memo.clear();
                        unmodeled_reasons.push("indirect_call_alias_store".to_string());
                        continue;
                    }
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
                        let info_opt = mem.objects.get(obj).cloned();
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
                            goal: oob_goal_for_info(off, info_opt.as_ref(), bytes),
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
                        if cur_mem.ext_modified_locals.contains(obj) {
                            if let Term::BitVecLit(c, 64) = off {
                                let entry = cur_mem.local_stores_since_ext.entry(*obj).or_default();
                                for k in 0..bytes as i128 {
                                    entry.insert(*c as i128 + k);
                                }
                            } else {
                                cur_mem.ext_modified_locals.remove(obj);
                                cur_mem.local_stores_since_ext.remove(obj);
                            }
                        }
                    } else {
                        unmodeled_reasons.push("union_store".to_string());
                    }
                }
                Inst::IndirectCall {
                    ret_ty,
                    callee: _,
                    args,
                    result,
                } => {
                    for (arg_op, arg_ty) in args {
                        if *arg_ty == Type::Ptr {
                            let (pv, _) = operand_to_ptrval_fuzz(
                                arg_op,
                                &mut ssa,
                                &mut mem,
                                &mut global_objs,
                            );
                            let mut local_escaped = BTreeSet::new();
                            pv.collect_objs(&mut local_escaped);
                            for oid in &local_escaped {
                                if mem.objects.get(oid).is_some_and(|o| !o.is_external) {
                                    cur_mem.bulk_init.insert(*oid, Formula::True);
                                    ptr_slot_store.remove(oid);
                                }
                            }
                            escaped_objs.extend(local_escaped);
                        }
                    }
                    for (&oid, oinfo) in &mem.objects {
                        if oinfo.is_external {
                            escaped_objs.insert(oid);
                        }
                    }
                    cur_mem.aliased_objs.extend(escaped_objs.iter().copied());
                    let havoc_id = mem.next_tseitin_id;
                    mem.next_tseitin_id += 1;
                    cur_mem.mem = Term::var(
                        format!("{}.indirect_mem.{havoc_id}", func.name),
                        Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                    );
                    ptr_slot_store.clear();
                    for g in mem.ext_generation.values_mut() {
                        *g += 1;
                    }
                    mem.ext_read_memo.clear();
                    for &oid in &tracked_objs {
                        cur_mem.refcounts.insert(
                            oid,
                            mem.fresh_sym_bv(
                                &func.name,
                                &format!("indirect_rc_{havoc_id}_{oid}"),
                                32,
                            ),
                        );
                        cur_mem.freed.insert(
                            oid,
                            mem.fresh_sym_bv(
                                &func.name,
                                &format!("indirect_fr_{havoc_id}_{oid}"),
                                1,
                            ),
                        );
                    }
                    if let Some(res) = result {
                        if *ret_ty == Type::Ptr {
                            ssa.insert(
                                res.clone(),
                                Val::Ptr(PtrVal::AliasedUnknown {
                                    tag: format!("{}.indirect_ret_ptr.{havoc_id}", func.name),
                                }),
                            );
                        } else if *ret_ty == Type::Int(1) {
                            let sym = mem.fresh_sym_bv(
                                &func.name,
                                &format!("indirect_{havoc_id}_{res}"),
                                1,
                            );
                            ssa.insert(
                                res.clone(),
                                Val::Bool(Formula::eq(sym, Term::bv_lit(1, 1))),
                            );
                        } else if let Type::Struct(fields) = ret_ty {
                            let vals = fields
                                .iter()
                                .enumerate()
                                .map(|(fi, fty)| match fty {
                                    Type::Ptr => Val::Ptr(PtrVal::AliasedUnknown {
                                        tag: format!(
                                            "{}.indirect_ret_ptr.{havoc_id}.{fi}",
                                            func.name
                                        ),
                                    }),
                                    Type::Int(1) => {
                                        let s = mem.fresh_sym_bv(
                                            &func.name,
                                            &format!("indirect_{havoc_id}_{res}_{fi}"),
                                            1,
                                        );
                                        Val::Bool(Formula::eq(s, Term::bv_lit(1, 1)))
                                    }
                                    _ => {
                                        let fw = int_width_opt(fty).unwrap_or(64);
                                        let s = mem.fresh_sym_bv(
                                            &func.name,
                                            &format!("indirect_{havoc_id}_{res}_{fi}"),
                                            fw,
                                        );
                                        Val::Bv(s, fw)
                                    }
                                })
                                .collect();
                            ssa.insert(res.clone(), Val::Tuple(vals));
                        } else {
                            let w = int_width_opt(ret_ty).unwrap_or(64);
                            let sym = mem.fresh_sym_bv(
                                &func.name,
                                &format!("indirect_{havoc_id}_{res}"),
                                w,
                            );
                            ssa.insert(res.clone(), Val::Bv(sym, w));
                        }
                    }
                    unmodeled_reasons.push("indirect_call".to_string());
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
                    if callee == "__probare_nondet_bool" {
                        if let Some(res_name) = result {
                            let bf = operand_to_bool_fuzz(
                                &Operand::Local(format!("__nondet_{res_name}")),
                                &func.name,
                                &mut ssa,
                                &mut mem,
                            );
                            ssa.insert(res_name.clone(), Val::Bool(bf));
                        }
                        continue;
                    }
                    if callee == "__probare_callbr_asm" {
                        if let Some(res_name) = result {
                            let rval = match ret_ty {
                                Type::Ptr => {
                                    let obj = mem.fresh_external(format!("callbr_{res_name}"));
                                    Val::Ptr(PtrVal::Base {
                                        obj,
                                        off: Term::bv_lit(0, 64),
                                    })
                                }
                                Type::Struct(fields) => {
                                    let vals = fields
                                        .iter()
                                        .enumerate()
                                        .map(|(fi, fty)| {
                                            let fw = int_width_opt(fty).unwrap_or(64);
                                            let sym = mem.fresh_sym_bv(
                                                &func.name,
                                                &format!("{res_name}_f{fi}"),
                                                fw,
                                            );
                                            Val::Bv(sym, fw)
                                        })
                                        .collect();
                                    Val::Tuple(vals)
                                }
                                _ => {
                                    let w = int_width_opt(ret_ty).unwrap_or(64);
                                    let sym = mem.fresh_sym_bv(&func.name, res_name, w);
                                    Val::Bv(sym, w)
                                }
                            };
                            ssa.insert(res_name.clone(), rval);
                        }
                        continue;
                    }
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
                            let a = operand_to_term_fuzz(&args[0].0, w, &func.name, &mut ssa, &mut mem);
                            let b = operand_to_term_fuzz(&args[1].0, w, &func.name, &mut ssa, &mut mem);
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
                                        Formula::negate(probare_ir::c_mul_nuw_with_bounds(
                                            a,
                                            b,
                                            w,
                                            &|name| mem.bv_bounds.get(name).copied(),
                                        )),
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
                                        Formula::negate(probare_ir::c_mul_nsw_with_bounds(
                                            a,
                                            b,
                                            w,
                                            &|name| mem.bv_bounds.get(name).copied(),
                                        )),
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
                    if let (Some(res), Some((arg0, aty0))) = (result, args.first()) {
                        if let Some(w) = int_width_opt(aty0) {
                            let xt = operand_to_term_fuzz(arg0, w, &func.name, &mut ssa, &mut mem);
                            let flag_opt = args
                                .get(1)
                                .and_then(|(op, _)| crate::lower::eval_const_i1_flag(op));
                            if let Some((val_term, ob_opt)) =
                                crate::lower::eval_pure_bv_intrinsic(callee, xt, w, flag_opt)
                            {
                                if let Some((kind, goal)) = ob_opt {
                                    let dbg_id =
                                        func.inst_dbg.get(&(bname.clone(), res.clone())).copied();
                                    let source_line = dbg_id
                                        .and_then(|id| module.debug_info.get_location(id))
                                        .map(|loc| loc.line)
                                        .filter(|&l| l > 0);
                                    obligations.push(Obligation {
                                        label: obligation_label(&func.name, bname, res, kind),
                                        kind: kind.to_string(),
                                        hypotheses: mem.snapshot_hypotheses(&active_pc),
                                        goal,
                                        dbg_id,
                                        source_line,
                                    });
                                }
                                let rw = int_width_opt(ret_ty).unwrap_or(w);
                                let coerced = coerce_bv_width(val_term, w, rw);
                                let bound = mem.bind_bv_def(res, coerced, rw);
                                ssa.insert(res.clone(), Val::Bv(bound, rw));
                                continue;
                            }
                        }
                    }
                    if (callee.starts_with("llvm.fshl.i") || callee.starts_with("llvm.fshr.i"))
                        && args.len() == 3
                    {
                        if let Some(res) = result {
                            let w = int_width_opt(&args[0].1).unwrap_or(32);
                            let a = operand_to_term_fuzz(&args[0].0, w, &func.name, &mut ssa, &mut mem);
                            let b = operand_to_term_fuzz(&args[1].0, w, &func.name, &mut ssa, &mut mem);
                            let c = operand_to_term_fuzz(&args[2].0, w, &func.name, &mut ssa, &mut mem);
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
                            let sym_opt = mem.objects.get(&obj_id).and_then(|o| o.sym_size.clone());
                            let fixed_sz = mem.objects.get(&obj_id).map(|o| o.size).unwrap_or(16);
                            let sz_term = if let Some(sym_t) = sym_opt {
                                if let (Some(sidx), Some(cidx)) = (spec.size_arg, spec.count_arg) {
                                    if let (Some((cnt_op, cnt_ty)), Some((sz_op, sz_ty))) =
                                        (args.get(cidx), args.get(sidx))
                                    {
                                        let cw = int_width_opt(cnt_ty).unwrap_or(64);
                                        let sw = int_width_opt(sz_ty).unwrap_or(64);
                                        let cnt64 = coerce_bv_width(
                                            operand_to_term_fuzz(
                                                cnt_op, cw, &func.name, &mut ssa, &mut mem,
                                            ),
                                            cw,
                                            64,
                                        );
                                        let sz64 = coerce_bv_width(
                                            operand_to_term_fuzz(
                                                sz_op, sw, &func.name, &mut ssa, &mut mem,
                                            ),
                                            sw,
                                            64,
                                        );
                                        let hyps = mem.snapshot_hypotheses(&active_pc);
                                        let dbg_id = func
                                            .inst_dbg
                                            .get(&(bname.clone(), res_name.clone()))
                                            .copied();
                                        let source_line = dbg_id
                                            .and_then(|id| module.debug_info.get_location(id))
                                            .map(|loc| loc.line)
                                            .filter(|&l| l > 0);
                                        obligations.push(Obligation {
                                            label: obligation_label(
                                                &func.name,
                                                bname,
                                                res_name,
                                                "SizeOverflow",
                                            ),
                                            kind: "SizeOverflow".to_string(),
                                            hypotheses: hyps,
                                            goal: probare_ir::c_mul_nuw(
                                                cnt64.clone(),
                                                sz64.clone(),
                                                64,
                                            ),
                                            dbg_id,
                                            source_line,
                                        });
                                        let prod = Term::BVMul(Box::new(cnt64), Box::new(sz64));
                                        mem.push_side_constraint(Formula::eq(sym_t.clone(), prod));
                                    }
                                } else if let Some((sz_op, sz_ty)) =
                                    spec.size_arg.and_then(|i| args.get(i))
                                {
                                    let sw = int_width_opt(sz_ty).unwrap_or(64);
                                    let sz64 = coerce_bv_width(
                                        operand_to_term_fuzz(
                                            sz_op, sw, &func.name, &mut ssa, &mut mem,
                                        ),
                                        sw,
                                        64,
                                    );
                                    mem.push_side_constraint(Formula::eq(sym_t.clone(), sz64));
                                }
                                sym_t
                            } else {
                                Term::bv_lit(fixed_sz as u128, 64)
                            };
                            let _ = record_heap_alloc(
                                &mut cur_mem.alloc_state,
                                obj_id,
                                &sz_term,
                                &Formula::True,
                            );
                            if spec.zero_init && fixed_sz > 0 && fixed_sz <= 256 {
                                let zb = Term::bv_lit(0, 8);
                                for i in 0..fixed_sz {
                                    let off = Term::bv_lit(i as u128, 64);
                                    cur_mem.mem =
                                        store_bytes(&cur_mem.mem, obj_id, &off, &zb, 1, 8);
                                    cur_mem.written =
                                        store_written(&cur_mem.written, obj_id, &off, 1);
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
                        let (_, fr) = eval_ptr_liveness(&pval, &cur_mem, &mut mem);
                        let mut leaf_conds = BTreeMap::new();
                        collect_ptr_obj_conds(&pval, Formula::True, &mut mem, &mut leaf_conds);
                        for &obj in leaf_conds.keys() {
                            tracked_objs.insert(obj);
                        }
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
                        let emit_ctx = RefcountEmitCtx {
                            func_name: &func.name,
                            block_name: bname,
                            instr_label: &call_key,
                            hypotheses: &hyps,
                            dbg_id,
                            source_line,
                        };
                        push_free_liveness_obligation(&emit_ctx, &fr, &mut obligations);
                        for (obj, cond) in leaf_conds {
                            if cond == Formula::True {
                                cur_mem.freed.insert(obj, Term::bv_lit(1, 1));
                                cur_mem.refcounts.insert(obj, Term::bv_lit(0, 32));
                                record_heap_free(&mut cur_mem.alloc_state, obj, &Formula::True);
                            } else {
                                let old_fr = cur_mem
                                    .freed
                                    .get(&obj)
                                    .cloned()
                                    .unwrap_or_else(|| Term::bv_lit(0, 1));
                                let old_rc = cur_mem
                                    .refcounts
                                    .get(&obj)
                                    .cloned()
                                    .unwrap_or_else(|| Term::bv_lit(1, 32));
                                let new_fr = Term::Ite(
                                    Box::new(cond.clone()),
                                    Box::new(Term::bv_lit(1, 1)),
                                    Box::new(old_fr),
                                );
                                let b_fr = mem.bind_bv_def("free_fr", new_fr, 1);
                                let new_rc = Term::Ite(
                                    Box::new(cond.clone()),
                                    Box::new(Term::bv_lit(0, 32)),
                                    Box::new(old_rc),
                                );
                                let b_rc = mem.bind_bv_def("free_rc", new_rc, 32);
                                cur_mem.freed.insert(obj, b_fr);
                                cur_mem.refcounts.insert(obj, b_rc);
                                record_heap_free(&mut cur_mem.alloc_state, obj, &cond);
                            }
                        }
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
                            let (cur_rc, cur_fr) = eval_ptr_liveness(&pval, &cur_mem, &mut mem);
                            let mut leaf_conds = BTreeMap::new();
                            collect_ptr_obj_conds(&pval, Formula::True, &mut mem, &mut leaf_conds);
                            for &obj in leaf_conds.keys() {
                                tracked_objs.insert(obj);
                            }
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
                            for (obj, cond) in leaf_conds {
                                if cond == Formula::True {
                                    cur_mem.refcounts.insert(obj, next_rc.clone());
                                    cur_mem.freed.insert(obj, next_fr.clone());
                                } else {
                                    let old_rc = cur_mem
                                        .refcounts
                                        .get(&obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(1, 32));
                                    let old_fr = cur_mem
                                        .freed
                                        .get(&obj)
                                        .cloned()
                                        .unwrap_or_else(|| Term::bv_lit(0, 1));
                                    let ite_rc = Term::Ite(
                                        Box::new(cond.clone()),
                                        Box::new(next_rc.clone()),
                                        Box::new(old_rc),
                                    );
                                    let ite_fr = Term::Ite(
                                        Box::new(cond),
                                        Box::new(next_fr.clone()),
                                        Box::new(old_fr),
                                    );
                                    cur_mem
                                        .refcounts
                                        .insert(obj, mem.bind_bv_def("rc_u", ite_rc, 32));
                                    cur_mem
                                        .freed
                                        .insert(obj, mem.bind_bv_def("fr_u", ite_fr, 1));
                                }
                            }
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
                    if (callee.starts_with("llvm.memset.")
                        || callee.starts_with("llvm.memcpy.")
                        || callee.starts_with("llvm.memmove."))
                        && args.len() >= 3
                    {
                        let (dst_pv, _) = operand_to_ptrval_fuzz(
                            &args[0].0,
                            &mut ssa,
                            &mut mem,
                            &mut global_objs,
                        );
                        if let PtrVal::Base { obj, off } = &dst_pv {
                            let is_local = mem.objects.get(obj).is_some_and(|o| !o.is_external);
                            if is_local {
                                if let Operand::ConstInt(len_c) = args[2].0 {
                                    if len_c >= 0 {
                                        let dbg_id = func
                                            .inst_dbg
                                            .get(&(bname.clone(), format!("call:{callee}")))
                                            .copied();
                                        let source_line = dbg_id
                                            .and_then(|id| module.debug_info.get_location(id))
                                            .map(|loc| loc.line)
                                            .filter(|&l| l > 0);
                                        let info_opt = mem.objects.get(obj).cloned();
                                        obligations.push(Obligation {
                                            label: obligation_label(
                                                &func.name,
                                                bname,
                                                &format!("call:{callee}"),
                                                "Oob",
                                            ),
                                            kind: "Oob".to_string(),
                                            hypotheses: mem.snapshot_hypotheses(&active_pc),
                                            goal: oob_goal_for_info(
                                                off,
                                                info_opt.as_ref(),
                                                len_c as u64,
                                            ),
                                            dbg_id,
                                            source_line,
                                        });
                                    }
                                }
                                cur_mem.bulk_init.insert(*obj, Formula::True);
                                cur_mem.ext_modified_locals.remove(obj);
                                cur_mem.local_stores_since_ext.remove(obj);
                                ptr_slot_store.remove(obj);
                            }
                        }
                        if (callee.starts_with("llvm.memcpy.")
                            || callee.starts_with("llvm.memmove."))
                            && args.len() >= 3
                        {
                            let (src_pv, _) = operand_to_ptrval_fuzz(
                                &args[1].0,
                                &mut ssa,
                                &mut mem,
                                &mut global_objs,
                            );
                            if let PtrVal::Base { obj, off } = &src_pv {
                                let is_local = mem.objects.get(obj).is_some_and(|o| !o.is_external);
                                if is_local {
                                    if let Operand::ConstInt(len_c) = args[2].0 {
                                        if len_c >= 0 {
                                            let info_opt = mem.objects.get(obj).cloned();
                                            obligations.push(Obligation {
                                                label: obligation_label(
                                                    &func.name,
                                                    bname,
                                                    &format!("call:{callee}.src"),
                                                    "Oob",
                                                ),
                                                kind: "Oob".to_string(),
                                                hypotheses: mem.snapshot_hypotheses(&active_pc),
                                                goal: oob_goal_for_info(
                                                    off,
                                                    info_opt.as_ref(),
                                                    len_c as u64,
                                                ),
                                                dbg_id: None,
                                                source_line: None,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        unmodeled_reasons.push(format!("call:@{callee}"));
                        continue;
                    }
                    for (arg_op, arg_ty) in args {
                        if *arg_ty == Type::Ptr {
                            let (pv, _) = operand_to_ptrval_fuzz(
                                arg_op,
                                &mut ssa,
                                &mut mem,
                                &mut global_objs,
                            );
                            let mut touched = BTreeSet::new();
                            pv.collect_objs(&mut touched);
                            for oid in touched {
                                if mem.objects.get(&oid).is_some_and(|o| !o.is_external) {
                                    cur_mem.bulk_init.insert(oid, Formula::True);
                                    cur_mem.ext_modified_locals.insert(oid);
                                    cur_mem.local_stores_since_ext.remove(&oid);
                                    mem.bump_external_gen(oid);
                                    ptr_slot_store.remove(&oid);
                                }
                            }
                        }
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
                            let off = Term::bv_lit((*v as u64) as u128, 64);
                            source_pv = Some(PtrVal::Base {
                                obj: SENTINEL_INT_OBJ,
                                off: off.clone(),
                            });
                            off
                        }
                        Operand::Local(n) => match ssa.get(n).cloned() {
                            Some(Val::Ptr(pv)) => {
                                source_pv = Some(pv.clone());
                                ptrval_to_addr(&pv)
                            }
                            Some(Val::Bv(bt, bw)) => coerce_bv_width(bt, bw, 64),
                            _ => operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem),
                        },
                        Operand::Global(g) => {
                            if let Some(&gid) = global_objs.get(g) {
                                let pv = PtrVal::Base {
                                    obj: gid,
                                    off: Term::bv_lit(0, 64),
                                };
                                source_pv = Some(pv.clone());
                                ptrval_to_addr(&pv)
                            } else {
                                operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem)
                            }
                        }
                        Operand::GlobalOffset(g, goff) => {
                            let gid = *global_objs
                                .entry(g.clone())
                                .or_insert_with(|| mem.fresh_external(format!("global_{g}")));
                            let pv = PtrVal::Base {
                                obj: gid,
                                off: Term::bv_lit((*goff as u64) as u128, 64),
                            };
                            source_pv = Some(pv.clone());
                            ptrval_to_addr(&pv)
                        }
                        _ => operand_to_term_fuzz(val, 64, &func.name, &mut ssa, &mut mem),
                    };
                    if let Some(pv) = source_pv {
                        ptr_prov.insert(result.clone(), pv);
                    }
                    let out = coerce_bv_width(addr64, 64, tw);
                    let bound = mem.bind_bv_def(result, out, tw);
                    ssa.insert(result.clone(), Val::Bv(bound, tw));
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
                        Operand::Local(n) => {
                            if let Some(orig) = ptr_prov.get(n) {
                                orig.clone()
                            } else if let Some(Val::Ptr(p)) = ssa.get(n) {
                                p.clone()
                            } else {
                                let (p, _) = operand_to_ptrval_fuzz(
                                    val,
                                    &mut ssa,
                                    &mut mem,
                                    &mut global_objs,
                                );
                                p
                            }
                        }
                        _ => {
                            let (p, _) =
                                operand_to_ptrval_fuzz(val, &mut ssa, &mut mem, &mut global_objs);
                            p
                        }
                    };
                    ssa.insert(result.clone(), Val::Ptr(pv));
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
                    agg,
                    index,
                    result,
                    ..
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
                    let w = int_width_opt(ty).unwrap_or(32);
                    if pval.is_aliased(&cur_mem.aliased_objs) {
                        let hyps = mem.snapshot_hypotheses(&active_pc);
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|loc| loc.line)
                            .filter(|&l| l > 0);
                        obligations.push(Obligation {
                            label: obligation_label(
                                &func.name,
                                bname,
                                result,
                                "IndirectCallAliasUnknown",
                            ),
                            kind: "IndirectCallAliasUnknown".to_string(),
                            hypotheses: hyps,
                            goal: Formula::False,
                            dbg_id,
                            source_line,
                        });
                        let havoc_id = mem.next_tseitin_id;
                        mem.next_tseitin_id += 1;
                        cur_mem.mem = Term::var(
                            format!("{}.aliased_rmw_mem.{havoc_id}", func.name),
                            Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
                        );
                        let sym = mem.fresh_sym_bv(&func.name, result, w);
                        ssa.insert(result.clone(), Val::Bv(sym, w));
                        continue;
                    }
                    let obj = pval.primary_obj();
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
        side_constraints: mem.side_constraints,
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
