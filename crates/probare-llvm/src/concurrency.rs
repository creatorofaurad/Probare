//! Context-bounded concurrent data-race verification (`DataRace`, Stage 2).
//!
//! Encodes multi-thread / ISR-vs-workqueue execution up to `K_ctx` context switches
//! as sequentialized quantifier-free SMT obligations over shared memory (`QF_ABV`):
//! - Discovers concurrent threads from `pthread_create`, `k_thread_create`,
//!   `tasklet_schedule`, `k_work_submit`, `schedule_work`, or `; __probare_concurrent(...)`.
//! - Recognizes synchronization primitives (`LockAcquire`, `LockRelease`, `AtomicRmw`,
//!   `Barrier`) across POSIX pthreads, Linux kernel (`spin_lock`/`mutex_lock`/`smp_mb`),
//!   Zephyr (`k_spin_lock`/`k_mutex_lock`), XNU (`lck_mtx_lock`/`SK_LOCK`), and MsQuic
//!   (`CxPlatDispatchLockAcquire`/`CxPlatLockAcquire`), plus LLVM `atomicrmw`, `load atomic`,
//!   `store atomic`, and `fence`.
//! - Enumerates all lock-feasible schedules up to `K_ctx` context switches, threading
//!   shared `GlobalMemState` across context switches so path conditions depend on actual
//!   interleaved stores, and emits `DataRace` safety obligations verified by dual-solver
//!   consensus (`Z3` + `cvc5`) and concrete Logic-IR replay.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use probare_core::mutant;
use probare_ir::predicates::{safe_data_race, to_twos_complement};
use probare_ir::{Formula, Sort, Term};

use crate::error::LlvmResult;
use crate::ir::{
    size_and_align, AtomicRmwOp, BinOp, Block, Function, ICmpPred, Inst, Module, Operand, Type,
};
use crate::labels::obligation_label;
use crate::lower::Obligation;
use crate::unroll::{has_loop, unroll_function};

/// Default context-switch bound `K_ctx` for bounded interleaving exploration.
pub const DEFAULT_CTX_BOUND: usize = 2;

/// Maximum interleavings emitted per thread pair to bound solver fanout deterministically.
const MAX_PAIR_INTERLEAVINGS: usize = 64;

/// Basic-block identifier in a thread's CFG.
pub type BlockId = String;

/// Canonical shared variable or lock identifier.
pub type VarId = String;

/// Synchronization primitive kind recognized in LLVM IR.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SyncKind {
    /// Mutex or spinlock acquire (`pthread_mutex_lock`, `spin_lock`, `k_spin_lock`, `lck_mtx_lock`).
    LockAcquire(VarId),
    /// Mutex or spinlock release (`pthread_mutex_unlock`, `spin_unlock`, `k_spin_unlock`, `lck_mtx_unlock`).
    LockRelease(VarId),
    /// Atomic read-modify-write (`atomicrmw` or kernel atomic RMW helper).
    AtomicRmw(VarId, AtomicRmwOp),
    /// Memory barrier / fence (`fence seq_cst`, `smp_mb`, `atomic_thread_fence`).
    Barrier,
}

/// Static concurrency summary for one participating thread or interrupt handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    /// Numeric thread identifier (`1`, `2`, ...).
    pub thread_id: u32,
    /// LLVM function name executing in this thread.
    pub entry_fn: String,
    /// Topological sequence of basic blocks executed by this thread.
    pub blocks: Vec<BlockId>,
    /// Canonical names of shared variables/objects accessed by `> 1` thread.
    pub shared_vars: Vec<VarId>,
    /// Synchronization operations `(block_id, SyncKind)` in topological order.
    pub sync_ops: Vec<(BlockId, SyncKind)>,
}

/// Parsed thread-creation site inside a spawner function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnSite {
    /// Spawned entry function name (without `@`).
    pub target_fn: String,
    /// Optional shared pointer argument passed to the thread entry function.
    pub shared_arg: Option<Operand>,
    /// Optional thread handle operand (for matching `pthread_join`).
    pub handle_op: Option<Operand>,
}

/// Contiguous execution slice `[start_step..end_step)` of one thread in a schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterleavingSegment {
    /// `0` for Thread 1, `1` for Thread 2.
    pub thread_idx: usize,
    /// Inclusive start event index in the thread's shared-event list.
    pub start: usize,
    /// Exclusive end event index in the thread's shared-event list.
    pub end: usize,
}

fn canonical_callee(callee: &str) -> &str {
    callee.trim_start_matches('_')
}

fn lock_id_from_args(callee: &str, args: &[(Operand, Type)]) -> VarId {
    if let Some((op, _)) = args.first() {
        match op {
            Operand::Global(g) => format!("@{g}"),
            Operand::Local(l) => format!("%{l}"),
            _ => format!("lock:{callee}"),
        }
    } else {
        "global_sk_lock".to_string()
    }
}

/// Classifies a function call as a synchronization primitive (`LockAcquire`, `LockRelease`, `Barrier`), if recognized.
pub fn classify_sync_call(callee: &str, args: &[(Operand, Type)]) -> Option<SyncKind> {
    match canonical_callee(callee) {
        "pthread_mutex_lock"
        | "mtx_lock"
        | "spin_lock"
        | "spin_lock_irq"
        | "spin_lock_irqsave"
        | "spin_lock_bh"
        | "spin_lock_nested"
        | "raw_spin_lock"
        | "raw_spin_lock_irq"
        | "raw_spin_lock_irqsave"
        | "raw_spin_lock_bh"
        | "raw_spin_lock_nested"
        | "mutex_lock"
        | "write_lock"
        | "read_lock"
        | "k_mutex_lock"
        | "k_spin_lock"
        | "lck_mtx_lock"
        | "lck_mtx_lock_spin"
        | "lck_rw_lock_exclusive"
        | "SK_LOCK"
        | "CxPlatLockAcquire"
        | "CxPlatDispatchLockAcquire"
        | "probare_lock" => Some(SyncKind::LockAcquire(lock_id_from_args(callee, args))),

        "pthread_mutex_unlock"
        | "mtx_unlock"
        | "spin_unlock"
        | "spin_unlock_irq"
        | "spin_unlock_irqrestore"
        | "spin_unlock_bh"
        | "raw_spin_unlock"
        | "raw_spin_unlock_irq"
        | "raw_spin_unlock_irqrestore"
        | "raw_spin_unlock_bh"
        | "mutex_unlock"
        | "write_unlock"
        | "read_unlock"
        | "k_mutex_unlock"
        | "k_spin_unlock"
        | "lck_mtx_unlock"
        | "lck_rw_done"
        | "SK_UNLOCK"
        | "CxPlatLockRelease"
        | "CxPlatDispatchLockRelease"
        | "probare_unlock" => Some(SyncKind::LockRelease(lock_id_from_args(callee, args))),

        "smp_mb"
        | "smp_wmb"
        | "smp_rmb"
        | "atomic_thread_fence"
        | "k_mem_barrier"
        | "sync_synchronize"
        | "probare_barrier" => Some(SyncKind::Barrier),

        _ => None,
    }
}

/// Classifies a call instruction as a thread / ISR / workqueue spawn site, if recognized.
pub fn classify_thread_spawn(callee: &str, args: &[(Operand, Type)]) -> Option<SpawnSite> {
    match canonical_callee(callee) {
        "pthread_create" if args.len() >= 3 => {
            if let Operand::Global(target_fn) = &args[2].0 {
                return Some(SpawnSite {
                    target_fn: target_fn.clone(),
                    shared_arg: args.get(3).map(|(o, _)| o.clone()),
                    handle_op: args.first().map(|(o, _)| o.clone()),
                });
            }
            None
        }
        "k_thread_create" if args.len() >= 4 => {
            if let Operand::Global(target_fn) = &args[3].0 {
                return Some(SpawnSite {
                    target_fn: target_fn.clone(),
                    shared_arg: args.get(4).map(|(o, _)| o.clone()),
                    handle_op: args.first().map(|(o, _)| o.clone()),
                });
            }
            None
        }
        "tasklet_schedule" | "k_work_submit" | "schedule_work" | "probare_spawn" => {
            for (idx, (op, _)) in args.iter().enumerate() {
                if let Operand::Global(target_fn) = op {
                    let shared_arg = args
                        .iter()
                        .enumerate()
                        .find(|(j, _)| *j != idx)
                        .map(|(_, (o, _))| o.clone());
                    return Some(SpawnSite {
                        target_fn: target_fn.clone(),
                        shared_arg,
                        handle_op: None,
                    });
                }
            }
            None
        }
        _ => None,
    }
}

/// Returns `true` if `callee` is a thread/mutex lifecycle helper that is a no-op in single-thread lowering.
pub fn is_concurrency_noop_call(callee: &str) -> bool {
    matches!(
        canonical_callee(callee),
        "pthread_join"
            | "k_thread_join"
            | "pthread_mutex_init"
            | "pthread_mutex_destroy"
            | "lck_mtx_init"
            | "lck_mtx_destroy"
            | "k_mutex_init"
            | "CxPlatLockInitialize"
            | "CxPlatLockUninitialize"
            | "CxPlatDispatchLockInitialize"
            | "CxPlatDispatchLockUninitialize"
    )
}

/// Infers minimum guaranteed byte sizes for pointer parameters of spawned thread entrypoints
/// when all spawn sites in `module` pass a local/global buffer of statically known size.
pub fn infer_spawned_param_min_sizes(module: &Module) -> HashMap<(String, usize), u64> {
    let mut global_sizes: HashMap<String, u64> = HashMap::new();
    for (gname, gty) in &module.globals {
        if let Some(sz) = static_type_size(gty, module) {
            global_sizes.insert(gname.clone(), sz);
        }
    }

    let mut candidate_sizes: HashMap<(String, usize), Vec<u64>> = HashMap::new();
    for caller in &module.functions {
        let mut local_sizes: HashMap<String, u64> = HashMap::new();
        for b in &caller.blocks {
            for inst in &b.insts {
                match inst {
                    Inst::Alloca { ty, result } => {
                        if let Some(sz) = static_type_size(ty, module) {
                            local_sizes.insert(result.clone(), sz);
                        }
                    }
                    Inst::GetElementPtr {
                        base: Operand::Local(bn),
                        result,
                        ..
                    } => {
                        if let Some(&sz) = local_sizes.get(bn) {
                            local_sizes.insert(result.clone(), sz);
                        }
                    }
                    Inst::Call {
                        ret_ty: Type::Ptr,
                        callee,
                        args,
                        result: Some(res),
                    } => {
                        if let Some(spec) = crate::refcount::classify_alloc_call(callee) {
                            if let Some(sidx) = spec.size_arg {
                                if let Some((Operand::ConstInt(n), _)) = args.get(sidx) {
                                    if *n > 0 {
                                        local_sizes.insert(res.clone(), *n as u64);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        for b in &caller.blocks {
            for inst in &b.insts {
                if let Inst::Call { callee, args, .. } = inst {
                    if let Some(spawn) = classify_thread_spawn(callee, args) {
                        if let Some(arg_op) = &spawn.shared_arg {
                            let sz_opt = match arg_op {
                                Operand::Local(l) => local_sizes.get(l).copied(),
                                Operand::Global(g) => global_sizes.get(g).copied(),
                                _ => None,
                            };
                            if let Some(sz) = sz_opt {
                                candidate_sizes
                                    .entry((spawn.target_fn.clone(), 0))
                                    .or_default()
                                    .push(sz);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut out = HashMap::new();
    for (key, sizes) in candidate_sizes {
        if let Some(&min_sz) = sizes.iter().min() {
            if min_sz > 0 {
                out.insert(key, min_sz);
            }
        }
    }
    out
}

fn static_type_size(ty: &Type, module: &Module) -> Option<u64> {
    match ty {
        Type::Array(n, elem) => Some(n.saturating_mul(static_type_size(elem, module)?)),
        Type::Other(name) => module
            .structs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, l)| l.size),
        _ => size_and_align(ty).map(|(s, _)| s),
    }
}

/// Enumerates all bounded interleaving schedules of two threads of lengths `(n1, n2)`
/// with at most `k_ctx` context switches.
pub fn enumerate_interleavings(
    n1: usize,
    n2: usize,
    k_ctx: usize,
) -> Vec<Vec<InterleavingSegment>> {
    if n1 == 0 && n2 == 0 {
        return Vec::new();
    }
    if n1 == 0 {
        return vec![vec![InterleavingSegment {
            thread_idx: 1,
            start: 0,
            end: n2,
        }]];
    }
    if n2 == 0 {
        return vec![vec![InterleavingSegment {
            thread_idx: 0,
            start: 0,
            end: n1,
        }]];
    }

    let mut results = Vec::new();

    fn dfs(
        cur_thread: usize,
        pos: [usize; 2],
        lens: [usize; 2],
        switches_left: usize,
        current: &mut Vec<InterleavingSegment>,
        results: &mut Vec<Vec<InterleavingSegment>>,
    ) {
        if results.len() >= MAX_PAIR_INTERLEAVINGS {
            return;
        }
        let other = 1 - cur_thread;
        let rem_cur = lens[cur_thread] - pos[cur_thread];
        let rem_other = lens[other] - pos[other];

        if rem_cur == 0 && rem_other == 0 {
            results.push(current.clone());
            return;
        }
        if rem_cur == 0 {
            if switches_left > 0 {
                let mut next_pos = pos;
                next_pos[other] = lens[other];
                current.push(InterleavingSegment {
                    thread_idx: other,
                    start: pos[other],
                    end: lens[other],
                });
                results.push(current.clone());
                current.pop();
            }
            return;
        }
        if rem_other == 0 {
            current.push(InterleavingSegment {
                thread_idx: cur_thread,
                start: pos[cur_thread],
                end: lens[cur_thread],
            });
            results.push(current.clone());
            current.pop();
            return;
        }
        if switches_left == 0 {
            // Cannot finish both threads without at least one switch.
            return;
        }
        if switches_left == 1 {
            // Must finish `cur_thread` completely, then switch once to finish `other`.
            current.push(InterleavingSegment {
                thread_idx: cur_thread,
                start: pos[cur_thread],
                end: lens[cur_thread],
            });
            current.push(InterleavingSegment {
                thread_idx: other,
                start: pos[other],
                end: lens[other],
            });
            results.push(current.clone());
            current.pop();
            current.pop();
            return;
        }

        // Try preempting `cur_thread` after `step` events (`pos[cur] + 1 ..= lens[cur]`).
        for end_step in (pos[cur_thread] + 1)..=lens[cur_thread] {
            let mut next_pos = pos;
            next_pos[cur_thread] = end_step;
            current.push(InterleavingSegment {
                thread_idx: cur_thread,
                start: pos[cur_thread],
                end: end_step,
            });
            dfs(other, next_pos, lens, switches_left - 1, current, results);
            current.pop();
            if results.len() >= MAX_PAIR_INTERLEAVINGS {
                return;
            }
        }
    }

    let mut stack = Vec::new();
    dfs(0, [0, 0], [n1, n2], k_ctx.max(1), &mut stack, &mut results);
    dfs(1, [0, 0], [n1, n2], k_ctx.max(1), &mut stack, &mut results);
    results
}

#[derive(Clone, Debug)]
enum SymVal {
    Bv(Term, u32),
    Bool(Formula),
    Ptr { obj: u64, off: Term, var_id: VarId },
}

/// Symbolic shared-memory access or synchronization step inside one thread.
#[derive(Clone, Debug)]
struct ThreadEvent {
    block_id: BlockId,
    instr_label: String,
    var_id: VarId,
    obj_id: u64,
    off: Term,
    bytes: u64,
    width: u32,
    is_write: bool,
    is_atomic: bool,
    write_val: Option<Term>,
    read_sym_var: Option<String>,
    guard: Formula,
    held_locks: BTreeSet<VarId>,
    dbg_id: Option<u64>,
    source_line: Option<u32>,
}

struct ThreadSummary {
    info: ThreadInfo,
    events: Vec<ThreadEvent>,
}

fn make_shared_addr(obj: u64, off: &Term) -> Term {
    if let Term::BitVecLit(v, _) = off {
        let addr = ((obj as u128) << 32) | (*v & 0xffff_ffff);
        return Term::bv_lit(addr, 64);
    }
    let obj_bv = Term::bv_lit(obj as u128, 32);
    let off_32 = Term::Extract(31, 0, Box::new(off.clone()));
    Term::BVConcat(Box::new(obj_bv), Box::new(off_32))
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

fn load_shared_bytes(mem: &Term, obj: u64, off: &Term, bytes: u64, width: u32) -> Term {
    let mut acc: Option<Term> = None;
    for i in 0..bytes {
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_shared_addr(obj, &byte_off);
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

fn store_shared_bytes(
    mem: &Term,
    obj: u64,
    off: &Term,
    val: &Term,
    bytes: u64,
    width: u32,
) -> Term {
    let mut m = mem.clone();
    for i in 0..bytes {
        let byte = match width.cmp(&8) {
            std::cmp::Ordering::Equal => val.clone(),
            std::cmp::Ordering::Less => Term::ZeroExtend(8 - width, Box::new(val.clone())),
            std::cmp::Ordering::Greater => {
                Term::Extract((8 * i + 7) as u32, (8 * i) as u32, Box::new(val.clone()))
            }
        };
        let byte_off = bv_add64(off, &Term::bv_lit(i as u128, 64));
        let addr = make_shared_addr(obj, &byte_off);
        m = Term::Store(Box::new(m), Box::new(addr), Box::new(byte));
    }
    m
}

fn coerce_width(t: Term, from_w: u32, to_w: u32) -> Term {
    match from_w.cmp(&to_w) {
        std::cmp::Ordering::Equal => t,
        std::cmp::Ordering::Less => Term::ZeroExtend(to_w - from_w, Box::new(t)),
        std::cmp::Ordering::Greater => Term::Extract(to_w - 1, 0, Box::new(t)),
    }
}

fn eval_op_bv(op: &Operand, w: u32, ssa: &HashMap<String, SymVal>, prefix: &str) -> Term {
    match op {
        Operand::Local(n) => match ssa.get(n) {
            Some(SymVal::Bv(t, tw)) => coerce_width(t.clone(), *tw, w),
            Some(SymVal::Bool(f)) => {
                let b1 = Term::Ite(
                    Box::new(f.clone()),
                    Box::new(Term::bv_lit(1, 1)),
                    Box::new(Term::bv_lit(0, 1)),
                );
                coerce_width(b1, 1, w)
            }
            Some(SymVal::Ptr { obj, off, .. }) => coerce_width(make_shared_addr(*obj, off), 64, w),
            None => Term::var(format!("{prefix}.{n}"), Sort::BitVec(w)),
        },
        Operand::ConstInt(v) => Term::bv_lit(to_twos_complement(*v, w), w),
        Operand::ConstBool(b) => Term::bv_lit(u128::from(*b), w),
        Operand::ConstNull => Term::bv_lit(0, w),
        _ => Term::bv_lit(0, w),
    }
}

fn eval_op_bool(op: &Operand, ssa: &HashMap<String, SymVal>, prefix: &str) -> Formula {
    match op {
        Operand::Local(n) => match ssa.get(n) {
            Some(SymVal::Bool(f)) => f.clone(),
            Some(SymVal::Bv(t, tw)) => {
                Formula::negate(Formula::eq(t.clone(), Term::bv_lit(0, *tw)))
            }
            _ => Formula::eq(
                Term::var(format!("{prefix}.{n}"), Sort::BitVec(1)),
                Term::bv_lit(1, 1),
            ),
        },
        Operand::ConstBool(b) => {
            if *b {
                Formula::True
            } else {
                Formula::False
            }
        }
        Operand::ConstInt(v) => {
            if *v != 0 {
                Formula::True
            } else {
                Formula::False
            }
        }
        _ => Formula::False,
    }
}

fn topo_blocks(func: &Function) -> Vec<&Block> {
    let block_map: HashMap<&str, &Block> =
        func.blocks.iter().map(|b| (b.name.as_str(), b)).collect();
    let mut indeg: BTreeMap<&str, usize> =
        func.blocks.iter().map(|b| (b.name.as_str(), 0)).collect();
    let mut succs: HashMap<&str, Vec<&str>> = HashMap::new();

    for b in &func.blocks {
        let mut ts = Vec::new();
        if let Some(last) = b.insts.last() {
            match last {
                Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    if block_map.contains_key(true_label.as_str()) {
                        ts.push(true_label.as_str());
                    }
                    if block_map.contains_key(false_label.as_str()) {
                        ts.push(false_label.as_str());
                    }
                }
                Inst::BrUncond { dest } => {
                    if block_map.contains_key(dest.as_str()) {
                        ts.push(dest.as_str());
                    }
                }
                _ => {}
            }
        }
        for &t in &ts {
            if let Some(d) = indeg.get_mut(t) {
                *d += 1;
            }
        }
        succs.insert(b.name.as_str(), ts);
    }

    let mut q: Vec<&str> = indeg
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(&n, _)| n)
        .collect();
    let mut out = Vec::new();
    while let Some(cur) = q.first().copied() {
        q.remove(0);
        if let Some(&blk) = block_map.get(cur) {
            out.push(blk);
        }
        if let Some(ts) = succs.get(cur) {
            for &t in ts {
                if let Some(d) = indeg.get_mut(t) {
                    *d -= 1;
                    if *d == 0 {
                        q.push(t);
                    }
                }
            }
        }
    }
    if out.is_empty() {
        func.blocks.iter().collect()
    } else {
        out
    }
}

/// Summarizes one thread's symbolic execution, shared-memory accesses, and locksets.
fn summarize_thread(
    thread_id: u32,
    raw_func: &Function,
    module: &Module,
    global_objs: &HashMap<String, u64>,
    shared_param_obj: Option<(u64, VarId)>,
    k_unroll: u64,
) -> ThreadSummary {
    let unrolled_owned = if has_loop(raw_func) {
        unroll_function(raw_func, k_unroll).ok()
    } else {
        None
    };
    let func = unrolled_owned.as_ref().unwrap_or(raw_func);
    let prefix = format!("thr{thread_id}.{}", func.name);

    let mut ssa: HashMap<String, SymVal> = HashMap::new();
    let mut lock_alias: HashMap<String, VarId> = HashMap::new();

    for (idx, (pname, pty)) in func.params.iter().enumerate() {
        if *pty == Type::Ptr {
            if idx == 0 {
                if let Some((sh_obj, ref sh_var)) = shared_param_obj {
                    ssa.insert(
                        pname.clone(),
                        SymVal::Ptr {
                            obj: sh_obj,
                            off: Term::bv_lit(0, 64),
                            var_id: sh_var.clone(),
                        },
                    );
                    lock_alias.insert(format!("%{pname}"), sh_var.clone());
                    continue;
                }
            }
            ssa.insert(
                pname.clone(),
                SymVal::Bv(Term::var(format!("{prefix}.{pname}"), Sort::BitVec(64)), 64),
            );
        } else if let Some(w) = pty.bit_width() {
            ssa.insert(
                pname.clone(),
                SymVal::Bv(Term::var(format!("{prefix}.{pname}"), Sort::BitVec(w)), w),
            );
        }
    }

    let mut local_next_obj = 10_000u64 + u64::from(thread_id) * 1_000;
    let blocks = topo_blocks(func);
    let entry_name = blocks.first().map(|b| b.name.as_str()).unwrap_or("");

    let mut edge_cond: HashMap<(String, String), Formula> = HashMap::new();
    let mut edge_locks: HashMap<(String, String), BTreeSet<VarId>> = HashMap::new();
    let mut preds_map: HashMap<String, Vec<String>> = HashMap::new();
    for b in &blocks {
        if let Some(last) = b.insts.last() {
            match last {
                Inst::BrCond {
                    true_label,
                    false_label,
                    ..
                } => {
                    preds_map
                        .entry(true_label.clone())
                        .or_default()
                        .push(b.name.clone());
                    preds_map
                        .entry(false_label.clone())
                        .or_default()
                        .push(b.name.clone());
                }
                Inst::BrUncond { dest } => {
                    preds_map
                        .entry(dest.clone())
                        .or_default()
                        .push(b.name.clone());
                }
                _ => {}
            }
        }
    }

    let mut events = Vec::new();
    let mut sync_ops = Vec::new();
    let mut shared_seen = BTreeSet::new();
    let mut read_counter = 0usize;

    for blk in &blocks {
        let bname = &blk.name;
        let (mut pc, mut held_locks) = if bname == entry_name {
            (Formula::True, BTreeSet::new())
        } else {
            let ps = preds_map.get(bname).cloned().unwrap_or_default();
            let mut disj = Vec::new();
            let mut lock_intersect: Option<BTreeSet<VarId>> = None;
            for p in &ps {
                if let Some(ec) = edge_cond.get(&(p.clone(), bname.clone())) {
                    disj.push(ec.clone());
                }
                if let Some(plocks) = edge_locks.get(&(p.clone(), bname.clone())) {
                    lock_intersect = Some(match lock_intersect {
                        None => plocks.clone(),
                        Some(acc) => acc.intersection(plocks).cloned().collect(),
                    });
                }
            }
            (
                if disj.is_empty() {
                    Formula::False
                } else {
                    Formula::or(disj)
                },
                lock_intersect.unwrap_or_default(),
            )
        };

        for inst in &blk.insts {
            if let Inst::Phi {
                ty,
                incoming,
                result,
            } = inst
            {
                let w = ty.bit_width().unwrap_or(64);
                let mut acc: Option<Term> = None;
                for (val, from_b) in incoming.iter().rev() {
                    let ec = edge_cond
                        .get(&(from_b.clone(), bname.clone()))
                        .cloned()
                        .unwrap_or(Formula::False);
                    let vt = eval_op_bv(val, w, &ssa, &prefix);
                    acc = Some(match acc {
                        None => vt,
                        Some(rest) => Term::Ite(Box::new(ec), Box::new(vt), Box::new(rest)),
                    });
                }
                if let Some(t) = acc {
                    ssa.insert(result.clone(), SymVal::Bv(t, w));
                }
            }
        }

        let resolve_ptr =
            |op: &Operand, ssa_map: &HashMap<String, SymVal>| -> Option<(u64, Term, VarId, bool)> {
                match op {
                    Operand::Global(g) => global_objs
                        .get(g)
                        .map(|&id| (id, Term::bv_lit(0, 64), format!("@{g}"), true)),
                    Operand::Local(l) => match ssa_map.get(l) {
                        Some(SymVal::Ptr { obj, off, var_id }) => {
                            let is_shared = *obj < 10_000;
                            Some((*obj, off.clone(), var_id.clone(), is_shared))
                        }
                        _ => None,
                    },
                    _ => None,
                }
            };

        for inst in &blk.insts {
            match inst {
                Inst::Phi { .. } => {}
                Inst::Assume { cond } => {
                    pc = Formula::and(vec![pc, eval_op_bool(cond, &ssa, &prefix)]);
                }
                Inst::Alloca { result, .. } => {
                    let id = local_next_obj;
                    local_next_obj += 1;
                    ssa.insert(
                        result.clone(),
                        SymVal::Ptr {
                            obj: id,
                            off: Term::bv_lit(0, 64),
                            var_id: format!("%{result}"),
                        },
                    );
                }
                Inst::GetElementPtr {
                    ty,
                    base,
                    indices,
                    result,
                    ..
                } => {
                    if let Some((obj, base_off, base_var, _)) = resolve_ptr(base, &ssa) {
                        let mut delta = Term::bv_lit(0, 64);
                        let mut iter = indices.iter();
                        if let Some((i0, i0ty)) = iter.next() {
                            let i0w = i0ty.bit_width().unwrap_or(64);
                            let i0t = coerce_width(eval_op_bv(i0, i0w, &ssa, &prefix), i0w, 64);
                            let tsz = static_type_size(ty, module).unwrap_or(4);
                            delta = bv_add64(
                                &delta,
                                &Term::BVMul(
                                    Box::new(i0t),
                                    Box::new(Term::bv_lit(tsz as u128, 64)),
                                ),
                            );
                        }
                        let mut cur_ty = ty.clone();
                        for (idx_op, idx_ty) in iter {
                            match &cur_ty {
                                Type::Array(_, elem) => {
                                    let iw = idx_ty.bit_width().unwrap_or(64);
                                    let it =
                                        coerce_width(eval_op_bv(idx_op, iw, &ssa, &prefix), iw, 64);
                                    let esz = static_type_size(elem, module).unwrap_or(4);
                                    delta = bv_add64(
                                        &delta,
                                        &Term::BVMul(
                                            Box::new(it),
                                            Box::new(Term::bv_lit(esz as u128, 64)),
                                        ),
                                    );
                                    cur_ty = (**elem).clone();
                                }
                                Type::Other(sname) => {
                                    if let Operand::ConstInt(fi) = idx_op {
                                        if *fi >= 0 {
                                            if let Some((_, layout)) =
                                                module.structs.iter().find(|(n, _)| n == sname)
                                            {
                                                if let Some((fty, foff)) =
                                                    layout.fields.get(*fi as usize)
                                                {
                                                    delta = bv_add64(
                                                        &delta,
                                                        &Term::bv_lit(*foff as u128, 64),
                                                    );
                                                    lock_alias.insert(
                                                        format!("%{result}"),
                                                        format!("{base_var}.f{fi}"),
                                                    );
                                                    cur_ty = fty.clone();
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        ssa.insert(
                            result.clone(),
                            SymVal::Ptr {
                                obj,
                                off: bv_add64(&base_off, &delta),
                                var_id: base_var,
                            },
                        );
                    }
                }
                Inst::BinOp {
                    op,
                    ty,
                    lhs,
                    rhs,
                    result,
                    ..
                } => {
                    let w = ty.bit_width().unwrap_or(32);
                    let lt = eval_op_bv(lhs, w, &ssa, &prefix);
                    let rt = eval_op_bv(rhs, w, &ssa, &prefix);
                    let res = match op {
                        BinOp::Add | BinOp::UAddSat => Term::BVAdd(Box::new(lt), Box::new(rt)),
                        BinOp::Sub | BinOp::USubSat => Term::BVSub(Box::new(lt), Box::new(rt)),
                        BinOp::Mul => Term::BVMul(Box::new(lt), Box::new(rt)),
                        BinOp::And => Term::BVAnd(Box::new(lt), Box::new(rt)),
                        BinOp::Or => Term::BVOr(Box::new(lt), Box::new(rt)),
                        BinOp::Xor => Term::BVXor(Box::new(lt), Box::new(rt)),
                        BinOp::Shl => Term::BVShl(Box::new(lt), Box::new(rt)),
                        BinOp::LShr => Term::BVLshr(Box::new(lt), Box::new(rt)),
                        BinOp::AShr => Term::BVAshr(Box::new(lt), Box::new(rt)),
                        _ => lt,
                    };
                    ssa.insert(result.clone(), SymVal::Bv(res, w));
                }
                Inst::ICmp {
                    pred,
                    ty,
                    lhs,
                    rhs,
                    result,
                } => {
                    let w = ty.bit_width().unwrap_or(32);
                    let lt = eval_op_bv(lhs, w, &ssa, &prefix);
                    let rt = eval_op_bv(rhs, w, &ssa, &prefix);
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
                    ssa.insert(result.clone(), SymVal::Bool(f));
                }
                Inst::Select {
                    ty,
                    cond,
                    t,
                    f,
                    result,
                } => {
                    let w = ty.bit_width().unwrap_or(32);
                    let cf = eval_op_bool(cond, &ssa, &prefix);
                    let tv = eval_op_bv(t, w, &ssa, &prefix);
                    let fv = eval_op_bv(f, w, &ssa, &prefix);
                    ssa.insert(
                        result.clone(),
                        SymVal::Bv(Term::Ite(Box::new(cf), Box::new(tv), Box::new(fv)), w),
                    );
                }
                Inst::Trunc {
                    from,
                    to,
                    val,
                    result,
                }
                | Inst::ZExt {
                    from,
                    to,
                    val,
                    result,
                } => {
                    let fw = from.bit_width().unwrap_or(32);
                    let tw = to.bit_width().unwrap_or(32);
                    let vt = eval_op_bv(val, fw, &ssa, &prefix);
                    ssa.insert(result.clone(), SymVal::Bv(coerce_width(vt, fw, tw), tw));
                }
                Inst::SExt {
                    from,
                    to,
                    val,
                    result,
                } => {
                    let fw = from.bit_width().unwrap_or(32);
                    let tw = to.bit_width().unwrap_or(64);
                    let vt = eval_op_bv(val, fw, &ssa, &prefix);
                    let out = if tw > fw {
                        Term::SignExtend(tw - fw, Box::new(vt))
                    } else {
                        coerce_width(vt, fw, tw)
                    };
                    ssa.insert(result.clone(), SymVal::Bv(out, tw));
                }
                Inst::Load {
                    atomic,
                    ty,
                    ptr,
                    result,
                    ..
                } => {
                    let w = ty.bit_width().unwrap_or(64);
                    let bytes = w.div_ceil(8) as u64;
                    let rsym = format!("{prefix}.rd{read_counter}.{result}");
                    read_counter += 1;
                    ssa.insert(
                        result.clone(),
                        SymVal::Bv(Term::var(rsym.clone(), Sort::BitVec(w)), w),
                    );
                    if let Some((obj, off, var_id, true)) = resolve_ptr(ptr, &ssa) {
                        shared_seen.insert(var_id.clone());
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|l| l.line)
                            .filter(|&l| l > 0);
                        events.push(ThreadEvent {
                            block_id: bname.clone(),
                            instr_label: result.clone(),
                            var_id,
                            obj_id: obj,
                            off,
                            bytes,
                            width: w,
                            is_write: false,
                            is_atomic: *atomic,
                            write_val: None,
                            read_sym_var: Some(rsym),
                            guard: pc.clone(),
                            held_locks: held_locks.clone(),
                            dbg_id,
                            source_line,
                        });
                    }
                }
                Inst::Store {
                    atomic,
                    ty,
                    val,
                    ptr,
                    ..
                } => {
                    let w = ty.bit_width().unwrap_or(64);
                    let bytes = w.div_ceil(8) as u64;
                    let vt = eval_op_bv(val, w, &ssa, &prefix);
                    if let Some((obj, off, var_id, true)) = resolve_ptr(ptr, &ssa) {
                        shared_seen.insert(var_id.clone());
                        let dbg_id = func
                            .inst_dbg
                            .get(&(bname.clone(), "store".to_string()))
                            .copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|l| l.line)
                            .filter(|&l| l > 0);
                        events.push(ThreadEvent {
                            block_id: bname.clone(),
                            instr_label: "store".to_string(),
                            var_id,
                            obj_id: obj,
                            off,
                            bytes,
                            width: w,
                            is_write: true,
                            is_atomic: *atomic,
                            write_val: Some(vt),
                            read_sym_var: None,
                            guard: pc.clone(),
                            held_locks: held_locks.clone(),
                            dbg_id,
                            source_line,
                        });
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
                    let w = ty.bit_width().unwrap_or(32);
                    let bytes = w.div_ceil(8) as u64;
                    let vt = eval_op_bv(val, w, &ssa, &prefix);
                    let rsym = format!("{prefix}.rmw{read_counter}.{result}");
                    read_counter += 1;
                    let old_term = Term::var(rsym.clone(), Sort::BitVec(w));
                    ssa.insert(result.clone(), SymVal::Bv(old_term.clone(), w));
                    let new_term = match op {
                        AtomicRmwOp::Add => Term::BVAdd(Box::new(old_term), Box::new(vt)),
                        AtomicRmwOp::Sub => Term::BVSub(Box::new(old_term), Box::new(vt)),
                        AtomicRmwOp::Xchg => vt,
                        AtomicRmwOp::And => Term::BVAnd(Box::new(old_term), Box::new(vt)),
                        AtomicRmwOp::Or => Term::BVOr(Box::new(old_term), Box::new(vt)),
                        AtomicRmwOp::Xor => Term::BVXor(Box::new(old_term), Box::new(vt)),
                    };
                    if let Some((obj, off, var_id, true)) = resolve_ptr(ptr, &ssa) {
                        shared_seen.insert(var_id.clone());
                        sync_ops.push((bname.clone(), SyncKind::AtomicRmw(var_id.clone(), *op)));
                        let dbg_id = func.inst_dbg.get(&(bname.clone(), result.clone())).copied();
                        let source_line = dbg_id
                            .and_then(|id| module.debug_info.get_location(id))
                            .map(|l| l.line)
                            .filter(|&l| l > 0);
                        events.push(ThreadEvent {
                            block_id: bname.clone(),
                            instr_label: result.clone(),
                            var_id,
                            obj_id: obj,
                            off,
                            bytes,
                            width: w,
                            is_write: true,
                            is_atomic: true,
                            write_val: Some(new_term),
                            read_sym_var: Some(rsym),
                            guard: pc.clone(),
                            held_locks: held_locks.clone(),
                            dbg_id,
                            source_line,
                        });
                    }
                }
                Inst::Fence { .. } => {
                    sync_ops.push((bname.clone(), SyncKind::Barrier));
                }
                Inst::Call {
                    ret_ty,
                    callee,
                    args,
                    result,
                } => {
                    if let Some(sk) = classify_sync_call(callee, args) {
                        let resolved_sk = match sk {
                            SyncKind::LockAcquire(raw_l) => {
                                let canon = lock_alias.get(&raw_l).cloned().unwrap_or(raw_l);
                                held_locks.insert(canon.clone());
                                SyncKind::LockAcquire(canon)
                            }
                            SyncKind::LockRelease(raw_l) => {
                                let canon = lock_alias.get(&raw_l).cloned().unwrap_or(raw_l);
                                held_locks.remove(&canon);
                                SyncKind::LockRelease(canon)
                            }
                            other => other,
                        };
                        sync_ops.push((bname.clone(), resolved_sk));
                        if let Some(res) = result {
                            if let Some(w) = ret_ty.bit_width() {
                                ssa.insert(res.clone(), SymVal::Bv(Term::bv_lit(0, w), w));
                            }
                        }
                    } else if let Some(res) = result {
                        if let Some(w) = ret_ty.bit_width() {
                            ssa.insert(
                                res.clone(),
                                SymVal::Bv(
                                    Term::var(format!("{prefix}.call.{res}"), Sort::BitVec(w)),
                                    w,
                                ),
                            );
                        }
                    }
                }
                Inst::BrCond {
                    cond,
                    true_label,
                    false_label,
                } => {
                    let cf = eval_op_bool(cond, &ssa, &prefix);
                    edge_cond.insert(
                        (bname.clone(), true_label.clone()),
                        Formula::and(vec![pc.clone(), cf.clone()]),
                    );
                    edge_cond.insert(
                        (bname.clone(), false_label.clone()),
                        Formula::and(vec![pc.clone(), Formula::negate(cf)]),
                    );
                    edge_locks.insert((bname.clone(), true_label.clone()), held_locks.clone());
                    edge_locks.insert((bname.clone(), false_label.clone()), held_locks.clone());
                }
                Inst::BrUncond { dest } => {
                    edge_cond.insert((bname.clone(), dest.clone()), pc.clone());
                    edge_locks.insert((bname.clone(), dest.clone()), held_locks.clone());
                }
                _ => {}
            }
        }
    }

    ThreadSummary {
        info: ThreadInfo {
            thread_id,
            entry_fn: func.name.clone(),
            blocks: blocks.iter().map(|b| b.name.clone()).collect(),
            shared_vars: shared_seen.into_iter().collect(),
            sync_ops,
        },
        events,
    }
}

/// Checks whether a candidate interleaving schedule violates mutex mutual exclusion
/// (switching away from a thread while it holds a lock that the next segment acquires).
fn schedule_is_lock_feasible(
    sched: &[InterleavingSegment],
    t0: &[ThreadEvent],
    t1: &[ThreadEvent],
) -> bool {
    let threads = [t0, t1];
    let mut active_locks: [BTreeSet<VarId>; 2] = [BTreeSet::new(), BTreeSet::new()];
    for seg in sched {
        let other = 1 - seg.thread_idx;
        let evs = threads[seg.thread_idx];
        for ev in &evs[seg.start..seg.end] {
            if !ev.held_locks.is_disjoint(&active_locks[other]) {
                return false;
            }
        }
        if seg.end >= evs.len() {
            active_locks[seg.thread_idx].clear();
        } else if let Some(last_ev) = evs.get(seg.end.saturating_sub(1)) {
            active_locks[seg.thread_idx].clone_from(&last_ev.held_locks);
        }
    }
    true
}

/// Emits sequentialized `DataRace` obligations across all context-bounded interleavings
/// (`<= k_ctx` context switches) for concurrent threads spawned or declared by `func`.
pub fn generate_concurrency_obligations(
    func: &Function,
    module: &Module,
    k_ctx: usize,
    k_unroll: u64,
) -> LlvmResult<(Vec<ThreadInfo>, Vec<Obligation>)> {
    // Collect concurrent thread pairs FIRST before inspecting module globals:
    // non-concurrent kernel functions have thousands of globals in `module.globals`,
    // and building unused `Term::Store` chains over all of them wastes minutes per function.
    // (A) Spawned threads inside `func` (`pthread_create`, `k_thread_create`, `tasklet_schedule`, `k_work_submit`).
    // (B) Explicit peer annotations `; __probare_concurrent(peer_fn)` on `func`.
    let mut spawned: Vec<SpawnSite> = Vec::new();
    for b in &func.blocks {
        for inst in &b.insts {
            if let Inst::Call { callee, args, .. } = inst {
                if let Some(sp) = classify_thread_spawn(callee, args) {
                    spawned.push(sp);
                }
            }
        }
    }

    let mut raw_pairs: Vec<(Function, Function, Option<Operand>, Option<Operand>)> = Vec::new();
    for i in 0..spawned.len() {
        for j in (i + 1)..spawned.len() {
            let Some(f1) = module
                .functions
                .iter()
                .find(|f| f.name == spawned[i].target_fn)
            else {
                continue;
            };
            let Some(f2) = module
                .functions
                .iter()
                .find(|f| f.name == spawned[j].target_fn)
            else {
                continue;
            };
            raw_pairs.push((
                f1.clone(),
                f2.clone(),
                spawned[i].shared_arg.clone(),
                spawned[j].shared_arg.clone(),
            ));
        }
    }

    for peer_name in &func.concurrent_peers {
        if let Some(peer_fn) = module.functions.iter().find(|f| &f.name == peer_name) {
            raw_pairs.push((func.clone(), peer_fn.clone(), None, None));
        }
    }

    if raw_pairs.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    let mut ref_globals: HashSet<String> = HashSet::new();
    let collect_fn_globals = |f: &Function, out: &mut HashSet<String>| {
        for b in &f.blocks {
            for inst in &b.insts {
                let mut note = |op: &Operand| match op {
                    Operand::Global(g) => {
                        out.insert(g.clone());
                    }
                    Operand::GlobalOffset(base, _) => {
                        out.insert(base.clone());
                    }
                    _ => {}
                };
                match inst {
                    Inst::Load { ptr, .. } => note(ptr),
                    Inst::Store { val, ptr, .. } | Inst::AtomicRmw { val, ptr, .. } => {
                        note(val);
                        note(ptr);
                    }
                    Inst::GetElementPtr { base, indices, .. } => {
                        note(base);
                        for (idx_op, _) in indices {
                            note(idx_op);
                        }
                    }
                    Inst::Call { args, .. } | Inst::IndirectCall { args, .. } => {
                        for (a, _) in args {
                            note(a);
                        }
                    }
                    _ => {}
                }
            }
        }
    };
    for (f1, f2, sa1, sa2) in &raw_pairs {
        collect_fn_globals(f1, &mut ref_globals);
        collect_fn_globals(f2, &mut ref_globals);
        for op in [sa1, sa2].into_iter().flatten() {
            if let Operand::Global(g) | Operand::GlobalOffset(g, _) = op {
                ref_globals.insert(g.clone());
            }
        }
    }

    let mut global_objs: HashMap<String, u64> = HashMap::new();
    let mut initial_mem = Term::var(
        "conc.shared.mem.0",
        Sort::array(Sort::BitVec(64), Sort::BitVec(8)),
    );
    for (idx, (gname, gty)) in module.globals.iter().enumerate() {
        let oid = (idx as u64) + 1;
        global_objs.insert(gname.clone(), oid);
        if !ref_globals.contains(gname.as_str()) {
            continue;
        }
        if let Some(sz) = static_type_size(gty, module) {
            if sz <= 128 {
                let zero = Term::bv_lit(0, 8);
                for b in 0..sz {
                    initial_mem = store_shared_bytes(
                        &initial_mem,
                        oid,
                        &Term::bv_lit(b as u128, 64),
                        &zero,
                        1,
                        8,
                    );
                }
            }
        }
    }

    type ConcurrentPair = (Function, Function, Option<(u64, VarId)>);
    let mut pairs: Vec<ConcurrentPair> = Vec::with_capacity(raw_pairs.len());
    let mut shared_arg_next_id = 500u64;
    let mut arg_obj_map: HashMap<String, (u64, VarId)> = HashMap::new();

    for (f1, f2, sa1, sa2) in raw_pairs {
        let shared_param = match (sa1, sa2) {
            (Some(Operand::Local(a)), Some(Operand::Local(b))) if a == b => {
                let entry = arg_obj_map.entry(a.clone()).or_insert_with(|| {
                    let id = shared_arg_next_id;
                    shared_arg_next_id += 1;
                    (id, format!("shared_arg:%{a}"))
                });
                Some(entry.clone())
            }
            (Some(Operand::Global(a)), Some(Operand::Global(b))) if a == b => {
                global_objs.get(&a).map(|&id| (id, format!("@{a}")))
            }
            _ => None,
        };
        pairs.push((f1, f2, shared_param));
    }

    let mut all_infos: Vec<ThreadInfo> = Vec::new();
    let mut obligations: Vec<Obligation> = Vec::new();
    let mut emitted_dedup: HashSet<(String, String, Formula)> = HashSet::new();

    for (pair_idx, (f1, f2, shared_param)) in pairs.into_iter().enumerate() {
        let mut s1 = summarize_thread(
            (pair_idx * 2 + 1) as u32,
            &f1,
            module,
            &global_objs,
            shared_param.clone(),
            k_unroll,
        );
        let mut s2 = summarize_thread(
            (pair_idx * 2 + 2) as u32,
            &f2,
            module,
            &global_objs,
            shared_param,
            k_unroll,
        );

        let set1: HashSet<VarId> = s1.info.shared_vars.iter().cloned().collect();
        let set2: HashSet<VarId> = s2.info.shared_vars.iter().cloned().collect();
        let truly_shared: Vec<VarId> = set1.intersection(&set2).cloned().collect();
        s1.info.shared_vars.clone_from(&truly_shared);
        s2.info.shared_vars.clone_from(&truly_shared);

        all_infos.push(s1.info.clone());
        all_infos.push(s2.info.clone());

        if truly_shared.is_empty() || s1.events.is_empty() || s2.events.is_empty() {
            continue;
        }

        let schedules = enumerate_interleavings(s1.events.len(), s2.events.len(), k_ctx);
        for (sched_idx, sched) in schedules.iter().enumerate() {
            if !schedule_is_lock_feasible(sched, &s1.events, &s2.events) {
                continue;
            }

            // Thread `initial_mem` sequentially through the schedule segments so reads in
            // later segments observe writes performed before a context switch!
            let mut cur_mem = initial_mem.clone();
            let mut read_bindings: Vec<Formula> = Vec::new();
            let threads = [&s1.events, &s2.events];

            for seg in sched {
                let evs = threads[seg.thread_idx];
                for ev in &evs[seg.start..seg.end] {
                    if let Some(ref rvar) = ev.read_sym_var {
                        let loaded =
                            load_shared_bytes(&cur_mem, ev.obj_id, &ev.off, ev.bytes, ev.width);
                        read_bindings.push(Formula::eq(
                            Term::var(rvar.clone(), Sort::BitVec(ev.width)),
                            loaded,
                        ));
                    }
                    if let Some(ref wval) = ev.write_val {
                        let updated = store_shared_bytes(
                            &cur_mem, ev.obj_id, &ev.off, wval, ev.bytes, ev.width,
                        );
                        cur_mem = if ev.guard == Formula::True {
                            updated
                        } else {
                            Term::Ite(
                                Box::new(ev.guard.clone()),
                                Box::new(updated),
                                Box::new(cur_mem),
                            )
                        };
                    }
                }
            }

            // Emit DataRace safety obligation for every potentially conflicting pair (e1 in T1, e2 in T2).
            for (i1, e1) in s1.events.iter().enumerate() {
                for (i2, e2) in s2.events.iter().enumerate() {
                    if e1.obj_id != e2.obj_id {
                        continue;
                    }
                    if !e1.is_write && !e2.is_write {
                        continue;
                    }
                    let common_lock = if mutant!("M129", true, false) {
                        false
                    } else {
                        !e1.held_locks.is_disjoint(&e2.held_locks)
                    };
                    let both_atomic = e1.is_atomic && e2.is_atomic;
                    let synchronized = if common_lock || both_atomic {
                        Formula::True
                    } else {
                        Formula::False
                    };

                    let addr1 = make_shared_addr(e1.obj_id, &e1.off);
                    let addr2 = make_shared_addr(e2.obj_id, &e2.off);
                    let size1 = Term::bv_lit(e1.bytes as u128, 64);
                    let size2 = Term::bv_lit(e2.bytes as u128, 64);
                    let goal =
                        safe_data_race(addr1, size1, addr2, size2, Formula::True, synchronized);

                    let mut hyps = read_bindings.clone();
                    if e1.guard != Formula::True {
                        hyps.push(e1.guard.clone());
                    }
                    if e2.guard != Formula::True {
                        hyps.push(e2.guard.clone());
                    }

                    let instr_tag = format!(
                        "ctx{sched_idx}_{}_{}_{}_{}_vs_{}_{}_{}_{}",
                        e1.var_id,
                        f1.name,
                        e1.block_id,
                        e1.instr_label,
                        e2.var_id,
                        f2.name,
                        e2.block_id,
                        e2.instr_label
                    );
                    let dedup_key = (
                        format!("{}:{}:{}:{}", f1.name, i1, f2.name, i2),
                        format!("{hyps:?}"),
                        goal.clone(),
                    );
                    if !emitted_dedup.insert(dedup_key) {
                        continue;
                    }

                    if mutant!("M128", false, true) {
                        obligations.push(Obligation {
                            label: obligation_label(
                                &func.name,
                                "concurrency",
                                &instr_tag,
                                "DataRace",
                            ),
                            kind: "DataRace".to_string(),
                            hypotheses: hyps,
                            goal,
                            dbg_id: e1.dbg_id.or(e2.dbg_id),
                            source_line: e1.source_line.or(e2.source_line),
                        });
                    }
                }
            }
        }
    }

    Ok((all_infos, obligations))
}
