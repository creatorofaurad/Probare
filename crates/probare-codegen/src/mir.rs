//! Mid-level IR: SSA, three-address, explicit memory, SMT-LIB2 encoder, and concrete evaluator.

use std::collections::HashMap;

/// SSA value identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueId(pub u32);

/// Basic block identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

/// MIR types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirTy {
    I8,
    I16,
    I32,
    I64,
    I128,
    F32,
    F64,
    Ptr,
    Vector(u32, Box<MirTy>),
    Struct(Vec<MirTy>),
}

impl MirTy {
    /// Bit width of this MIR type.
    pub fn bits(&self) -> u32 {
        match self {
            MirTy::I8 => 8,
            MirTy::I16 => 16,
            MirTy::I32 => 32,
            MirTy::I64 | MirTy::F64 | MirTy::Ptr => 64,
            MirTy::I128 => 128,
            MirTy::F32 => 32,
            MirTy::Vector(n, t) => n.saturating_mul(t.bits()),
            MirTy::Struct(fs) => fs.iter().map(|f| f.bits()).sum(),
        }
    }
}

/// SSA MIR operations (24 variants).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Load { addr: ValueId },
    Store { addr: ValueId, val: ValueId },
    Add(ValueId, ValueId),
    Sub(ValueId, ValueId),
    Mul(ValueId, ValueId),
    Div(ValueId, ValueId),
    Rem(ValueId, ValueId),
    And(ValueId, ValueId),
    Or(ValueId, ValueId),
    Xor(ValueId, ValueId),
    Shl(ValueId, ValueId),
    Shr(ValueId, ValueId),
    Cmp { pred: String, a: ValueId, b: ValueId },
    Select { c: ValueId, t: ValueId, f: ValueId },
    Phi(Vec<(BlockId, ValueId)>),
    Call { name: String, args: Vec<ValueId> },
    Alloc { size: u64 },
    Free { ptr: ValueId },
    GEP { base: ValueId, offset: ValueId },
    Cast { val: ValueId, to: MirTy },
    VectorOp { op: String, lanes: Vec<ValueId> },
    Const { value: i128 },
    Copy(ValueId),
}

impl Op {
    /// Returns `true` if this operation has observable memory or control side effects
    /// and therefore must never be removed by DCE/CSE/LICM/GVN.
    pub fn side_effect(&self) -> bool {
        matches!(
            self,
            Op::Store { .. } | Op::Free { .. } | Op::Call { .. } | Op::Alloc { .. }
        )
    }

    /// Returns all SSA values consumed by this operation (for liveness and use-def).
    pub fn operands(&self) -> Vec<ValueId> {
        match self {
            Op::Load { addr } => vec![*addr],
            Op::Store { addr, val } => vec![*addr, *val],
            Op::Add(a, b)
            | Op::Sub(a, b)
            | Op::Mul(a, b)
            | Op::Div(a, b)
            | Op::Rem(a, b)
            | Op::And(a, b)
            | Op::Or(a, b)
            | Op::Xor(a, b)
            | Op::Shl(a, b)
            | Op::Shr(a, b) => vec![*a, *b],
            Op::Cmp { a, b, .. } => vec![*a, *b],
            Op::Select { c, t, f } => vec![*c, *t, *f],
            Op::Phi(vs) => vs.iter().map(|(_, v)| *v).collect(),
            Op::Call { args, .. } => args.clone(),
            Op::Alloc { .. } | Op::Const { .. } => vec![],
            Op::Free { ptr } => vec![*ptr],
            Op::GEP { base, offset } => vec![*base, *offset],
            Op::Cast { val, .. } => vec![*val],
            Op::VectorOp { lanes, .. } => lanes.clone(),
            Op::Copy(v) => vec![*v],
        }
    }
}

/// An SSA instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inst {
    pub dest: ValueId,
    pub op: Op,
    pub ty: MirTy,
}

/// Basic block terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    Br(BlockId),
    CondBr { cond: ValueId, t: BlockId, f: BlockId },
    Ret(Option<ValueId>),
    Unreachable,
}

impl Term {
    /// Successor basic blocks.
    pub fn succs(&self) -> Vec<BlockId> {
        match self {
            Term::Br(b) => vec![*b],
            Term::CondBr { t, f, .. } => vec![*t, *f],
            Term::Ret(_) | Term::Unreachable => vec![],
        }
    }

    /// SSA values read by this terminator.
    pub fn uses(&self) -> Vec<ValueId> {
        match self {
            Term::CondBr { cond, .. } => vec![*cond],
            Term::Ret(Some(v)) => vec![*v],
            _ => vec![],
        }
    }
}

/// A basic block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub id: BlockId,
    pub insts: Vec<Inst>,
    pub term: Term,
}

/// A MIR function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirFn {
    pub name: String,
    pub params: Vec<(ValueId, MirTy)>,
    pub blocks: Vec<Block>,
    pub next_value: u32,
}

impl MirFn {
    /// Allocates a fresh unique SSA `ValueId`.
    pub fn fresh(&mut self) -> ValueId {
        let v = self.next_value;
        self.next_value += 1;
        ValueId(v)
    }
}

/// A MIR module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mir {
    pub functions: Vec<MirFn>,
    pub globals: Vec<(String, MirTy)>,
}

/// MIR -> SMT-LIB2 `QF_ABV` encoding (per function, SSA values as bitvector constants).
pub fn encode_smt(f: &MirFn) -> String {
    let mut s = String::from("(set-logic QF_ABV)\n");
    for (pid, pty) in &f.params {
        let w = pty.bits().max(1);
        s.push_str(&format!("(declare-const v{} (_ BitVec {w}))\n", pid.0));
    }
    for b in &f.blocks {
        for i in &b.insts {
            if matches!(i.op, Op::Phi(_)) {
                continue;
            }
            let w = i.ty.bits().max(1);
            let d = i.dest.0;
            let expr = match &i.op {
                Op::Const { value } => {
                    let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                    let v = (*value as u64) & mask;
                    format!("(_ bv{v} {w})")
                }
                Op::Add(a, b) => format!("(bvadd v{} v{})", a.0, b.0),
                Op::Sub(a, b) => format!("(bvsub v{} v{})", a.0, b.0),
                Op::Mul(a, b) => format!("(bvmul v{} v{})", a.0, b.0),
                Op::Div(a, b) => format!("(bvudiv v{} v{})", a.0, b.0),
                Op::Rem(a, b) => format!("(bvurem v{} v{})", a.0, b.0),
                Op::And(a, b) => format!("(bvand v{} v{})", a.0, b.0),
                Op::Or(a, b) => format!("(bvor v{} v{})", a.0, b.0),
                Op::Xor(a, b) => format!("(bvxor v{} v{})", a.0, b.0),
                Op::Shl(a, b) => format!("(bvshl v{} v{})", a.0, b.0),
                Op::Shr(a, b) => format!("(bvlshr v{} v{})", a.0, b.0),
                Op::Load { addr } => format!("(select mem v{})", addr.0),
                Op::Copy(v) => format!("v{}", v.0),
                Op::GEP { base, offset } => format!("(bvadd v{} v{})", base.0, offset.0),
                Op::Select { c, t, f } => {
                    format!("(ite (distinct v{} (_ bv0 {w})) v{} v{})", c.0, t.0, f.0)
                }
                _ => format!("(uninterpreted_op{d})"),
            };
            s.push_str(&format!(
                "(declare-const v{d} (_ BitVec {w}))\n(assert (= v{d} {expr}))\n"
            ));
        }
    }
    s
}

/// Encodes a single-block MIR function into bit-exact `QF_ABV` SMT-LIB2 declarations and
/// assertions under `prefix`, binding parameters to `param_syms` and threading memory from
/// `mem_init`. Returns `Some((smt_assertions, ret_expr, final_mem_sym))` when every op in
/// the function is bit-exact in `QF_ABV`.
pub fn encode_smt_bitexact(
    f: &MirFn,
    module_fns: &[MirFn],
    prefix: &str,
    param_syms: &[String],
) -> Option<(String, String, String)> {
    encode_smt_bitexact_with_mem(f, module_fns, prefix, param_syms, "mem_init")
}

fn encode_smt_bitexact_with_mem(
    f: &MirFn,
    module_fns: &[MirFn],
    prefix: &str,
    param_syms: &[String],
    init_mem: &str,
) -> Option<(String, String, String)> {
    if f.blocks.len() != 1 {
        return None;
    }
    let mut s = String::new();
    let mut widths: HashMap<ValueId, u32> = HashMap::new();
    for ((pid, pty), psym) in f.params.iter().zip(param_syms.iter()) {
        let w = pty.bits().max(1);
        widths.insert(*pid, w);
        s.push_str(&format!(
            "(define-fun {prefix}_v{} () (_ BitVec {w}) {psym})\n",
            pid.0
        ));
    }

    let mut cur_mem = init_mem.to_string();
    let mut mem_step = 0usize;
    let b = &f.blocks[0];

    for (idx, inst) in b.insts.iter().enumerate() {
        let w = inst.ty.bits().max(1);
        widths.insert(inst.dest, w);
        let d = inst.dest.0;
        let sym = |v: ValueId| format!("{prefix}_v{}", v.0);
        let expr = match &inst.op {
            Op::Const { value } => {
                let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                let v = (*value as u64) & mask;
                format!("(_ bv{v} {w})")
            }
            Op::Copy(v) => sym(*v),
            Op::Add(a, rhs) => format!("(bvadd {} {})", sym(*a), sym(*rhs)),
            Op::Sub(a, rhs) => format!("(bvsub {} {})", sym(*a), sym(*rhs)),
            Op::Mul(a, rhs) => format!("(bvmul {} {})", sym(*a), sym(*rhs)),
            Op::Div(a, rhs) => format!("(bvudiv {} {})", sym(*a), sym(*rhs)),
            Op::Rem(a, rhs) => format!("(bvurem {} {})", sym(*a), sym(*rhs)),
            Op::And(a, rhs) => format!("(bvand {} {})", sym(*a), sym(*rhs)),
            Op::Or(a, rhs) => format!("(bvor {} {})", sym(*a), sym(*rhs)),
            Op::Xor(a, rhs) => format!("(bvxor {} {})", sym(*a), sym(*rhs)),
            Op::Shl(a, rhs) => format!("(bvshl {} {})", sym(*a), sym(*rhs)),
            Op::Shr(a, rhs) => format!("(bvlshr {} {})", sym(*a), sym(*rhs)),
            Op::GEP { base, offset } => format!("(bvadd {} {})", sym(*base), sym(*offset)),
            Op::Load { addr } => format!("(select {cur_mem} {})", sym(*addr)),
            Op::Store { addr, val } => {
                mem_step += 1;
                let next_mem = format!("{prefix}_mem_{mem_step}");
                s.push_str(&format!(
                    "(define-fun {next_mem} () (Array (_ BitVec 64) (_ BitVec 64)) (store {cur_mem} {} {}))\n",
                    sym(*addr),
                    sym(*val)
                ));
                cur_mem = next_mem;
                sym(*val)
            }
            Op::Select { c, t, f } => {
                let cw = widths.get(c).copied().unwrap_or(w);
                format!(
                    "(ite (distinct {} (_ bv0 {cw})) {} {})",
                    sym(*c),
                    sym(*t),
                    sym(*f)
                )
            }
            Op::Cmp { pred, a, b } => {
                let cmp = match pred.as_str() {
                    "eq" => format!("(= {} {})", sym(*a), sym(*b)),
                    "ne" => format!("(distinct {} {})", sym(*a), sym(*b)),
                    "slt" | "lt" => format!("(bvslt {} {})", sym(*a), sym(*b)),
                    "sle" | "le" => format!("(bvsle {} {})", sym(*a), sym(*b)),
                    "sgt" | "gt" => format!("(bvsgt {} {})", sym(*a), sym(*b)),
                    "sge" | "ge" => format!("(bvsge {} {})", sym(*a), sym(*b)),
                    "ult" => format!("(bvult {} {})", sym(*a), sym(*b)),
                    _ => return None,
                };
                format!("(ite {cmp} (_ bv1 {w}) (_ bv0 {w}))")
            }
            Op::Call { name, args } => {
                let callee = module_fns.iter().find(|cf| cf.name == *name)?;
                if callee.name == f.name || callee.params.len() != args.len() {
                    return None;
                }
                let call_args: Vec<String> = args.iter().map(|a| sym(*a)).collect();
                let sub_prefix = format!("{prefix}_call{idx}");
                let (sub_smt, sub_ret, sub_mem) = encode_smt_bitexact_with_mem(
                    callee,
                    module_fns,
                    &sub_prefix,
                    &call_args,
                    &cur_mem,
                )?;
                s.push_str(&sub_smt);
                cur_mem = sub_mem;
                sub_ret
            }
            _ => return None,
        };
        s.push_str(&format!(
            "(define-fun {prefix}_v{d} () (_ BitVec {w}) {expr})\n"
        ));
    }

    let ret_expr = match b.term {
        Term::Ret(Some(v)) => format!("{prefix}_v{}", v.0),
        Term::Ret(None) => "(_ bv0 64)".to_string(),
        _ => return None,
    };
    Some((s, ret_expr, cur_mem))
}

/// Use-def map: SSA value -> defining operation.
pub fn use_def(f: &MirFn) -> HashMap<ValueId, Op> {
    let mut m = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            m.insert(i.dest, i.op.clone());
        }
    }
    m
}

/// Concrete interpreter for a MIR function (used to validate optimization equivalence).
pub fn eval_mir_fn(m: &Mir, fn_name: &str, args: &[i64]) -> Option<i64> {
    let f = m.functions.iter().find(|f| f.name == fn_name)?;
    let mut env: HashMap<ValueId, i64> = HashMap::new();
    for ((pid, _), &val) in f.params.iter().zip(args.iter()) {
        env.insert(*pid, val);
    }
    let mut mem: HashMap<i64, i64> = HashMap::new();
    let mut next_alloc: i64 = 0x1_0000;
    let block_map: HashMap<BlockId, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(idx, b)| (b.id, idx))
        .collect();
    if f.blocks.is_empty() {
        return Some(0);
    }
    let mut cur_idx = 0usize;
    let mut prev_block = f.blocks[0].id;
    let mut steps = 0usize;

    while steps < 10_000 {
        steps += 1;
        let b = &f.blocks[cur_idx];
        for inst in &b.insts {
            let get = |v: ValueId, e: &HashMap<ValueId, i64>| e.get(&v).copied().unwrap_or(0);
            let val = match &inst.op {
                Op::Const { value } => *value as i64,
                Op::Copy(v) => get(*v, &env),
                Op::Add(a, b) => get(*a, &env).wrapping_add(get(*b, &env)),
                Op::Sub(a, b) => get(*a, &env).wrapping_sub(get(*b, &env)),
                Op::Mul(a, b) => get(*a, &env).wrapping_mul(get(*b, &env)),
                Op::Div(a, b) => {
                    let denom = get(*b, &env);
                    if denom == 0 {
                        0
                    } else {
                        ((get(*a, &env) as u64) / (denom as u64)) as i64
                    }
                }
                Op::Rem(a, b) => {
                    let denom = get(*b, &env);
                    if denom == 0 {
                        0
                    } else {
                        ((get(*a, &env) as u64) % (denom as u64)) as i64
                    }
                }
                Op::And(a, b) => get(*a, &env) & get(*b, &env),
                Op::Or(a, b) => get(*a, &env) | get(*b, &env),
                Op::Xor(a, b) => get(*a, &env) ^ get(*b, &env),
                Op::Shl(a, b) => get(*a, &env).wrapping_shl(get(*b, &env) as u32),
                Op::Shr(a, b) => ((get(*a, &env) as u64).wrapping_shr(get(*b, &env) as u32)) as i64,
                Op::Cmp { pred, a, b } => {
                    let av = get(*a, &env);
                    let bv = get(*b, &env);
                    let cond = match pred.as_str() {
                        "eq" => av == bv,
                        "ne" => av != bv,
                        "slt" | "lt" => av < bv,
                        "sle" | "le" => av <= bv,
                        "sgt" | "gt" => av > bv,
                        "sge" | "ge" => av >= bv,
                        "ult" => (av as u64) < (bv as u64),
                        _ => false,
                    };
                    i64::from(cond)
                }
                Op::Select { c, t, f } => {
                    if get(*c, &env) != 0 {
                        get(*t, &env)
                    } else {
                        get(*f, &env)
                    }
                }
                Op::Phi(entries) => entries
                    .iter()
                    .find(|(bid, _)| *bid == prev_block)
                    .or_else(|| entries.first())
                    .map(|(_, v)| get(*v, &env))
                    .unwrap_or(0),
                Op::Alloc { size } => {
                    let ptr = next_alloc;
                    next_alloc += ((*size as i64).max(8) + 7) & !7;
                    ptr
                }
                Op::Free { .. } => 0,
                Op::GEP { base, offset } => get(*base, &env).wrapping_add(get(*offset, &env)),
                Op::Load { addr } => mem.get(&get(*addr, &env)).copied().unwrap_or(0),
                Op::Store { addr, val } => {
                    let v = get(*val, &env);
                    mem.insert(get(*addr, &env), v);
                    v
                }
                Op::Cast { val, to } => {
                    let v = get(*val, &env);
                    match to {
                        MirTy::I8 => (v as i8) as i64,
                        MirTy::I16 => (v as i16) as i64,
                        MirTy::I32 => (v as i32) as i64,
                        _ => v,
                    }
                }
                Op::Call { name, args } => {
                    let eval_args: Vec<i64> = args.iter().map(|a| get(*a, &env)).collect();
                    eval_mir_fn(m, name, &eval_args).unwrap_or(0)
                }
                Op::VectorOp { lanes, .. } => lanes
                    .iter()
                    .fold(0i64, |acc, v| acc.wrapping_add(get(*v, &env))),
            };
            env.insert(inst.dest, val);
        }
        prev_block = b.id;
        match b.term {
            Term::Ret(Some(v)) => return Some(env.get(&v).copied().unwrap_or(0)),
            Term::Ret(None) => return Some(0),
            Term::Br(target) => cur_idx = *block_map.get(&target)?,
            Term::CondBr { cond, t, f } => {
                let target = if env.get(&cond).copied().unwrap_or(0) != 0 {
                    t
                } else {
                    f
                };
                cur_idx = *block_map.get(&target)?;
            }
            Term::Unreachable => return None,
        }
    }
    None
}
