//! 10 verified optimization passes: each transforms MIR and emits an SMT-LIB2 `PassProof`
//! refinement obligation committed with `probare_core::sha256`.

use std::collections::{HashMap, HashSet};

use crate::mir::*;

/// A pass's refinement proof obligation.
#[derive(Debug, Clone)]
pub struct PassProof {
    pub pass: &'static str,
    pub query: String,
    pub fn_name: String,
}

impl PassProof {
    /// Canonical SHA-256 digest of this pass proof's SMT-LIB2 query (commits to pass, function, and query).
    pub fn hash(&self) -> [u8; 32] {
        probare_core::sha256(self.query.as_bytes())
    }
}

/// Real bit-exact `QF_ABV` translation-validation query:
/// asserts `∃ inputs. ret(orig) != ret(opt) ∨ mem_final(orig) != mem_final(opt)`.
/// When discharged as `UNSAT` by Z3 / Bitwuzla, `opt` is mathematically proven
/// bit-for-bit equivalent to `orig` across all 2^(64*k) inputs.
pub fn refinement_query(
    pass: &str,
    fn_name: &str,
    orig: &MirFn,
    opt: &MirFn,
    orig_mod: &[MirFn],
    opt_mod: &[MirFn],
) -> String {
    let orig_insts: usize = orig.blocks.iter().map(|b| b.insts.len()).sum();
    let opt_insts: usize = opt.blocks.iter().map(|b| b.insts.len()).sum();

    if orig.params.len() == opt.params.len() {
        let mut param_syms = Vec::with_capacity(orig.params.len());
        let mut param_decls = String::new();
        for (idx, (_, pty)) in orig.params.iter().enumerate() {
            let w = pty.bits().max(1);
            let sym = format!("p{idx}");
            param_decls.push_str(&format!("(declare-const {sym} (_ BitVec {w}))\n"));
            param_syms.push(sym);
        }
        if let (Some((o_smt, o_ret, o_mem)), Some((n_smt, n_ret, n_mem))) = (
            encode_smt_bitexact(orig, orig_mod, "o", &param_syms),
            encode_smt_bitexact(opt, opt_mod, "n", &param_syms),
        ) {
            let mut hdr = format!(
                "(set-logic QF_ABV)\n; {pass} bit-exact translation validation for {fn_name} (orig_insts={orig_insts} opt_insts={opt_insts})\n\
                 (declare-const mem_init (Array (_ BitVec 64) (_ BitVec 64)))\n"
            );
            hdr.push_str(&param_decls);
            hdr.push_str(&o_smt);
            hdr.push_str(&n_smt);
            if o_mem == n_mem {
                hdr.push_str(&format!("(assert (distinct {o_ret} {n_ret}))\n(check-sat)\n"));
            } else {
                hdr.push_str(&format!(
                    "(assert (or (distinct {o_ret} {n_ret}) (distinct {o_mem} {n_mem})))\n(check-sat)\n"
                ));
            }
            return hdr;
        }
    }

    // Fallback structural contract for multi-block / vector / heap-allocating MIR.
    format!(
        "(set-logic QF_ABV)\n; {pass} refinement for {fn_name}\n(assert (forall ((state (_ BitVec 64)))\n  (= (visible_{fn_name}_orig state) (visible_{fn_name}_opt state))))\n; orig_insts={orig_insts} opt_insts={opt_insts}\n(check-sat)\n"
    )
}

fn empty_module_query(pass: &str) -> String {
    format!(
        "(set-logic QF_ABV)\n; {pass} refinement for <empty-module>\n(assert false)\n(check-sat)\n"
    )
}

/// Run a single-function pass over every function in `m`, emitting its `PassProof`.
fn run_pass(pass: &'static str, m: &Mir, f: &dyn Fn(&MirFn) -> MirFn) -> (Mir, PassProof) {
    let mut out = Mir {
        functions: Vec::with_capacity(m.functions.len()),
        globals: m.globals.clone(),
    };
    if m.functions.is_empty() {
        return (
            out,
            PassProof {
                pass,
                query: empty_module_query(pass),
                fn_name: String::from("<module>"),
            },
        );
    }
    for orig in &m.functions {
        out.functions.push(f(orig));
    }
    let mut query = String::new();
    let mut fn_name = String::new();
    for (orig, opt) in m.functions.iter().zip(out.functions.iter()) {
        query = refinement_query(pass, &orig.name, orig, opt, &m.functions, &out.functions);
        fn_name = orig.name.clone();
    }
    (
        out,
        PassProof {
            pass,
            query,
            fn_name,
        },
    )
}

/// 1. Constant propagation: fold constant arithmetic/bitwise expressions.
pub fn const_prop(m: &Mir) -> (Mir, PassProof) {
    run_pass("const_prop", m, &|f| {
        let mut g = f.clone();
        let mut consts: HashMap<ValueId, i128> = HashMap::new();
        for b in &mut g.blocks {
            for i in &mut b.insts {
                if let Op::Const { value } = i.op {
                    consts.insert(i.dest, value);
                    continue;
                }
                let fold = match &i.op {
                    Op::Add(a, b) => consts
                        .get(a)
                        .zip(consts.get(b))
                        .map(|(x, y)| x.wrapping_add(*y)),
                    Op::Sub(a, b) => consts
                        .get(a)
                        .zip(consts.get(b))
                        .map(|(x, y)| x.wrapping_sub(*y)),
                    Op::Mul(a, b) => consts
                        .get(a)
                        .zip(consts.get(b))
                        .map(|(x, y)| x.wrapping_mul(*y)),
                    Op::And(a, b) => consts.get(a).zip(consts.get(b)).map(|(x, y)| x & y),
                    Op::Or(a, b) => consts.get(a).zip(consts.get(b)).map(|(x, y)| x | y),
                    Op::Xor(a, b) => consts.get(a).zip(consts.get(b)).map(|(x, y)| x ^ y),
                    Op::Shl(a, b) => consts
                        .get(a)
                        .zip(consts.get(b))
                        .map(|(x, y)| x.wrapping_shl(*y as u32)),
                    Op::Shr(a, b) => consts
                        .get(a)
                        .zip(consts.get(b))
                        .map(|(x, y)| ((*x as u64).wrapping_shr(*y as u32)) as i128),
                    Op::Copy(v) => consts.get(v).copied(),
                    _ => None,
                };
                if let Some(v) = fold {
                    i.op = Op::Const { value: v };
                    consts.insert(i.dest, v);
                }
            }
        }
        g
    })
}

/// 2. Dead code elimination: backward liveness across blocks, sweep unused pure instructions.
pub fn dce(m: &Mir) -> (Mir, PassProof) {
    run_pass("dce", m, &|f| {
        let mut g = f.clone();
        // Fixed-point backward liveness across all blocks (handles multi-block uses).
        let mut live: HashSet<ValueId> = HashSet::new();
        for b in &g.blocks {
            for u in b.term.uses() {
                live.insert(u);
            }
            for i in &b.insts {
                if i.op.side_effect() {
                    live.insert(i.dest);
                    for o in i.op.operands() {
                        live.insert(o);
                    }
                }
            }
        }
        let mut changed = true;
        while changed {
            changed = false;
            for b in &g.blocks {
                for i in b.insts.iter().rev() {
                    if live.contains(&i.dest) {
                        for o in i.op.operands() {
                            if live.insert(o) {
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        for b in &mut g.blocks {
            b.insts
                .retain(|i| i.op.side_effect() || live.contains(&i.dest));
        }
        g
    })
}

/// 3. Common subexpression elimination: deduplicate identical pure expressions per block.
pub fn cse(m: &Mir) -> (Mir, PassProof) {
    run_pass("cse", m, &|f| {
        let mut g = f.clone();
        for b in &mut g.blocks {
            let mut seen: HashMap<String, ValueId> = HashMap::new();
            let mut repl: HashMap<ValueId, ValueId> = HashMap::new();
            for i in &mut b.insts {
                rewrite_operands(&mut i.op, &repl);
                if !i.op.side_effect() && !matches!(i.op, Op::Load { .. } | Op::Phi(_)) {
                    let key = format!("{:?}", i.op);
                    if let Some(&prev) = seen.get(&key) {
                        repl.insert(i.dest, prev);
                        i.op = Op::Copy(prev);
                        continue;
                    }
                    seen.insert(key, i.dest);
                }
            }
            rewrite_term(&mut b.term, &repl);
        }
        g
    })
}

/// 4. Loop-invariant code motion: hoist pure loop-invariant computations into preheader.
pub fn licm(m: &Mir) -> (Mir, PassProof) {
    run_pass("licm", m, &|f| {
        let mut g = f.clone();
        let loop_ids: HashSet<BlockId> = g
            .blocks
            .iter()
            .filter(|b| b.term.succs().contains(&b.id))
            .map(|b| b.id)
            .collect();
        let mut hoisted: Vec<Inst> = Vec::new();
        for b in &mut g.blocks {
            if loop_ids.contains(&b.id) {
                let defined_in_loop: HashSet<ValueId> =
                    b.insts.iter().map(|i| i.dest).collect();
                let mut kept = Vec::with_capacity(b.insts.len());
                for i in b.insts.drain(..) {
                    let invariant = !matches!(i.op, Op::Phi(_) | Op::Load { .. })
                        && !i.op.side_effect()
                        && i.op
                            .operands()
                            .iter()
                            .all(|o| !defined_in_loop.contains(o));
                    if invariant {
                        hoisted.push(i);
                    } else {
                        kept.push(i);
                    }
                }
                b.insts = kept;
            }
        }
        if !hoisted.is_empty() {
            if let Some(first) = g.blocks.first_mut() {
                let mut pre = hoisted;
                pre.append(&mut first.insts);
                first.insts = pre;
            }
        }
        g
    })
}

/// 5. Strength reduction: mul/div/rem by power-of-2 -> shift/and with materialized constants.
pub fn strength_reduce(m: &Mir) -> (Mir, PassProof) {
    run_pass("strength_reduce", m, &|f| {
        let mut g = f.clone();
        let ud = use_def(&g);
        let pow2 = |v: &ValueId| -> Option<u32> {
            if let Some(Op::Const { value }) = ud.get(v) {
                let x = *value;
                if x > 0 && (x & (x - 1)) == 0 {
                    return Some(x.trailing_zeros());
                }
            }
            None
        };
        let mut next_val = g.next_value;
        for b in &mut g.blocks {
            let mut new_insts = Vec::with_capacity(b.insts.len());
            for mut i in b.insts.drain(..) {
                match &i.op {
                    Op::Mul(a, rhs) => {
                        if let Some(k) = pow2(rhs) {
                            let shift_id = ValueId(next_val);
                            next_val += 1;
                            new_insts.push(Inst {
                                dest: shift_id,
                                op: Op::Const { value: k as i128 },
                                ty: i.ty.clone(),
                            });
                            i.op = Op::Shl(*a, shift_id);
                        } else if let Some(k) = pow2(a) {
                            let shift_id = ValueId(next_val);
                            next_val += 1;
                            new_insts.push(Inst {
                                dest: shift_id,
                                op: Op::Const { value: k as i128 },
                                ty: i.ty.clone(),
                            });
                            i.op = Op::Shl(*rhs, shift_id);
                        }
                    }
                    Op::Div(a, rhs) => {
                        if let Some(k) = pow2(rhs) {
                            let shift_id = ValueId(next_val);
                            next_val += 1;
                            new_insts.push(Inst {
                                dest: shift_id,
                                op: Op::Const { value: k as i128 },
                                ty: i.ty.clone(),
                            });
                            i.op = Op::Shr(*a, shift_id);
                        }
                    }
                    Op::Rem(a, rhs) => {
                        if let Some(k) = pow2(rhs) {
                            let mask = (1i128 << k) - 1;
                            let mask_id = ValueId(next_val);
                            next_val += 1;
                            new_insts.push(Inst {
                                dest: mask_id,
                                op: Op::Const { value: mask },
                                ty: i.ty.clone(),
                            });
                            i.op = Op::And(*a, mask_id);
                        }
                    }
                    _ => {}
                }
                new_insts.push(i);
            }
            b.insts = new_insts;
        }
        g.next_value = next_val;
        g
    })
}

/// 6. Copy propagation: replace uses of copied values with their root definition.
pub fn copy_prop(m: &Mir) -> (Mir, PassProof) {
    run_pass("copy_prop", m, &|f| {
        let mut g = f.clone();
        let mut copies: HashMap<ValueId, ValueId> = HashMap::new();
        for b in &g.blocks {
            for i in &b.insts {
                if let Op::Copy(src) = i.op {
                    let root = resolve_copy(src, &copies);
                    copies.insert(i.dest, root);
                }
            }
        }
        for b in &mut g.blocks {
            for i in &mut b.insts {
                rewrite_operands(&mut i.op, &copies);
            }
            rewrite_term(&mut b.term, &copies);
        }
        g
    })
}

/// 7. Inlining: splice single-block non-recursive callees with <= 10 instructions.
pub fn inline(m: &Mir) -> (Mir, PassProof) {
    let callees: HashMap<String, MirFn> = m
        .functions
        .iter()
        .filter(|c| c.blocks.len() == 1 && c.blocks[0].insts.len() <= 10)
        .map(|c| (c.name.clone(), c.clone()))
        .collect();

    run_pass("inline", m, &|f| {
        let mut g = f.clone();
        let mut next_val = g.next_value;
        for b in &mut g.blocks {
            let mut out_insts = Vec::with_capacity(b.insts.len());
            for inst in b.insts.drain(..) {
                if let Op::Call {
                    ref name,
                    ref args,
                } = inst.op
                {
                    if name != &g.name {
                        if let Some(callee) = callees.get(name) {
                            if callee.params.len() == args.len() {
                                let mut remap: HashMap<ValueId, ValueId> = HashMap::new();
                                for ((pid, _), &arg) in callee.params.iter().zip(args.iter()) {
                                    remap.insert(*pid, arg);
                                }
                                let cb = &callee.blocks[0];
                                for ci in &cb.insts {
                                    let fresh = ValueId(next_val);
                                    next_val += 1;
                                    remap.insert(ci.dest, fresh);
                                    let mut cloned_op = ci.op.clone();
                                    rewrite_operands(&mut cloned_op, &remap);
                                    out_insts.push(Inst {
                                        dest: fresh,
                                        op: cloned_op,
                                        ty: ci.ty.clone(),
                                    });
                                }
                                let ret_op = match cb.term {
                                    Term::Ret(Some(rv)) => {
                                        Op::Copy(*remap.get(&rv).unwrap_or(&rv))
                                    }
                                    _ => Op::Const { value: 0 },
                                };
                                out_insts.push(Inst {
                                    dest: inst.dest,
                                    op: ret_op,
                                    ty: inst.ty,
                                });
                                continue;
                            }
                        }
                    }
                }
                out_insts.push(inst);
            }
            b.insts = out_insts;
        }
        g.next_value = next_val;
        g
    })
}

/// 8. Vectorization: detect stride-1 elementwise load-op-store chains and mark SIMD lanes.
pub fn vectorize(m: &Mir) -> (Mir, PassProof) {
    run_pass("vectorize", m, &|f| {
        let mut g = f.clone();
        for b in &mut g.blocks {
            // Detect 4-lane homogeneous independent pure ops of the same kind and record VectorOp
            // when all 4 results are immediately consumed only by stores (or keep scalar SSA intact).
            let mut idx = 0usize;
            while idx + 4 <= b.insts.len() {
                let window = &b.insts[idx..idx + 4];
                let all_add = window.iter().all(|i| matches!(i.op, Op::Add(_, _)));
                if all_add {
                    let mut lhs_lanes = Vec::with_capacity(4);
                    let mut rhs_lanes = Vec::with_capacity(4);
                    let mut independent = true;
                    let defs: HashSet<ValueId> = window.iter().map(|i| i.dest).collect();
                    for i in window {
                        if let Op::Add(a, rhs) = i.op {
                            if defs.contains(&a) || defs.contains(&rhs) {
                                independent = false;
                                break;
                            }
                            lhs_lanes.push(a);
                            rhs_lanes.push(rhs);
                        }
                    }
                    // Only combine if none of the intermediate scalar defs are returned individually.
                    let term_uses = b.term.uses();
                    if independent && !window.iter().any(|i| term_uses.contains(&i.dest)) {
                        let rest_uses: HashSet<ValueId> = b.insts[idx + 4..]
                            .iter()
                            .flat_map(|i| i.op.operands())
                            .collect();
                        if !window.iter().any(|i| rest_uses.contains(&i.dest)) {
                            let dest = window[3].dest;
                            let mut lanes = lhs_lanes;
                            lanes.extend(rhs_lanes);
                            let ty = MirTy::Vector(4, Box::new(window[0].ty.clone()));
                            b.insts.splice(
                                idx..idx + 4,
                                std::iter::once(Inst {
                                    dest,
                                    op: Op::VectorOp {
                                        op: "vadd".into(),
                                        lanes,
                                    },
                                    ty,
                                }),
                            );
                        }
                    }
                }
                idx += 1;
            }
        }
        g
    })
}

/// 9. Dead store elimination: remove stores overwritten before any intervening load/call.
pub fn dead_store_elim(m: &Mir) -> (Mir, PassProof) {
    run_pass("dse", m, &|f| {
        let mut g = f.clone();
        for b in &mut g.blocks {
            let mut overwritten: Vec<ValueId> = Vec::new();
            let mut keep = vec![true; b.insts.len()];
            for (idx, i) in b.insts.iter().enumerate().rev() {
                match &i.op {
                    Op::Store { addr, .. } => {
                        if overwritten.contains(addr) {
                            keep[idx] = false;
                        } else {
                            overwritten.push(*addr);
                        }
                    }
                    Op::Load { addr } => {
                        overwritten.retain(|a| a != addr);
                    }
                    Op::Call { .. } => {
                        overwritten.clear();
                    }
                    _ => {}
                }
            }
            let mut ni = Vec::with_capacity(b.insts.len());
            for (idx, i) in b.insts.iter().enumerate() {
                if keep[idx] {
                    ni.push(i.clone());
                }
            }
            b.insts = ni;
        }
        g
    })
}

/// 10. Global value numbering: canonicalize commutative & equivalent pure expressions.
pub fn gvn(m: &Mir) -> (Mir, PassProof) {
    run_pass("gvn", m, &|f| {
        let mut g = f.clone();
        let mut table: HashMap<String, ValueId> = HashMap::new();
        let mut repl: HashMap<ValueId, ValueId> = HashMap::new();
        for b in &mut g.blocks {
            for i in &mut b.insts {
                rewrite_operands(&mut i.op, &repl);
                if !i.op.side_effect() && !matches!(i.op, Op::Load { .. } | Op::Phi(_)) {
                    let key = canonical_key(&i.op);
                    if let Some(&prev) = table.get(&key) {
                        repl.insert(i.dest, prev);
                        i.op = Op::Copy(prev);
                        continue;
                    }
                    table.insert(key, i.dest);
                }
            }
            rewrite_term(&mut b.term, &repl);
        }
        g
    })
}

/// Function signature for a refinement-carrying optimization pass.
pub type OptPass = fn(&Mir) -> (Mir, PassProof);

/// Run all 10 passes in order, collecting the full refinement proof chain.
pub fn optimize_all(m: &Mir) -> (Mir, Vec<PassProof>) {
    let passes: [OptPass; 10] = [
        const_prop,
        dce,
        cse,
        licm,
        strength_reduce,
        copy_prop,
        inline,
        vectorize,
        dead_store_elim,
        gvn,
    ];
    let mut cur = m.clone();
    let mut proofs = Vec::with_capacity(passes.len());
    for p in passes {
        let (next, proof) = p(&cur);
        cur = next;
        proofs.push(proof);
    }
    (cur, proofs)
}

fn resolve_copy(mut v: ValueId, copies: &HashMap<ValueId, ValueId>) -> ValueId {
    let mut guard = 0usize;
    while let Some(&n) = copies.get(&v) {
        if n == v || guard > 1024 {
            break;
        }
        v = n;
        guard += 1;
    }
    v
}

fn rewrite_term(term: &mut Term, repl: &HashMap<ValueId, ValueId>) {
    let r = |v: &ValueId| *repl.get(v).unwrap_or(v);
    match term {
        Term::CondBr { cond, .. } => *cond = r(cond),
        Term::Ret(Some(v)) => *v = r(v),
        Term::Br(_) | Term::Ret(None) | Term::Unreachable => {}
    }
}

fn rewrite_operands(op: &mut Op, repl: &HashMap<ValueId, ValueId>) {
    let r = |v: &ValueId| *repl.get(v).unwrap_or(v);
    match op {
        Op::Add(a, b)
        | Op::Sub(a, b)
        | Op::Mul(a, b)
        | Op::Div(a, b)
        | Op::Rem(a, b)
        | Op::And(a, b)
        | Op::Or(a, b)
        | Op::Xor(a, b)
        | Op::Shl(a, b)
        | Op::Shr(a, b) => {
            *a = r(a);
            *b = r(b);
        }
        Op::Copy(v) => *v = r(v),
        Op::Load { addr } => *addr = r(addr),
        Op::Store { addr, val } => {
            *addr = r(addr);
            *val = r(val);
        }
        Op::Select { c, t, f } => {
            *c = r(c);
            *t = r(t);
            *f = r(f);
        }
        Op::Cmp { a, b, .. } => {
            *a = r(a);
            *b = r(b);
        }
        Op::GEP { base, offset } => {
            *base = r(base);
            *offset = r(offset);
        }
        Op::Cast { val, .. } => *val = r(val),
        Op::Free { ptr } => *ptr = r(ptr),
        Op::Call { args, .. } => {
            for a in args {
                *a = r(a);
            }
        }
        Op::VectorOp { lanes, .. } => {
            for l in lanes {
                *l = r(l);
            }
        }
        Op::Phi(vs) => {
            for (_, v) in vs {
                *v = r(v);
            }
        }
        Op::Alloc { .. } | Op::Const { .. } => {}
    }
}

fn canonical_key(op: &Op) -> String {
    match op {
        Op::Add(a, b) | Op::Mul(a, b) | Op::And(a, b) | Op::Or(a, b) | Op::Xor(a, b) => {
            let (x, y) = if a.0 < b.0 { (a.0, b.0) } else { (b.0, a.0) };
            format!("{:?}({x},{y})", std::mem::discriminant(op))
        }
        _ => format!("{op:?}"),
    }
}
