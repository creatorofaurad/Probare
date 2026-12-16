//! Backward dataflow analysis and SMT obligations for integer overflow feeding
//! allocation sizes, memory copy lengths, and pointer-arithmetic indices.

use std::collections::{BTreeMap, HashMap, HashSet};

use probare_ir::c_path::{c_add_nuw, c_mul_nuw, c_sub_nuw};
use probare_ir::{Formula, Term};

use crate::ir::{BinOp, Function, Inst, Operand, Type};
use crate::refcount::classify_alloc_call;

/// Reason an arithmetic expression is checked for unsigned overflow (`SizeOverflow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeSinkKind {
    /// Feeds a heap/slab allocation size or element count (`kmalloc`, `kcalloc`, etc.).
    AllocSize,
    /// Feeds a memory transfer, copy, fill, or buffer-length operation (`memcpy`, `copy_from_user`, etc.).
    CopyLength,
    /// Feeds a `getelementptr` index dereferenced in the function.
    GepIndex,
}

fn canonical_fn_name(callee: &str) -> &str {
    let mut s = callee.trim_start_matches('_');
    for suf in ["_noprof", "_node", "_inline"] {
        if let Some(trimmed) = s.strip_suffix(suf) {
            s = trimmed.trim_start_matches('_');
        }
    }
    s
}

/// Returns argument indices whose integer values act as byte sizes or counts for `callee`.
fn sink_size_arg_indices(
    callee: &str,
    args: &[(Operand, Type)],
) -> Option<(SizeSinkKind, Vec<usize>)> {
    if let Some(spec) = classify_alloc_call(callee) {
        let mut idxs = Vec::new();
        if let Some(s) = spec.size_arg {
            if s < args.len() {
                idxs.push(s);
            }
        }
        if let Some(c) = spec.count_arg {
            if c < args.len() {
                idxs.push(c);
            }
        }
        if !idxs.is_empty() {
            return Some((SizeSinkKind::AllocSize, idxs));
        }
    }

    let c = canonical_fn_name(callee);
    if c.starts_with("llvm.memcpy.")
        || c.starts_with("llvm.memmove.")
        || c.starts_with("llvm.memset.")
    {
        return (args.len() >= 3).then(|| (SizeSinkKind::CopyLength, vec![2]));
    }

    match c {
        "memcpy" | "memmove" | "memset" | "bcopy" | "copy_from_user" | "copy_to_user"
        | "raw_copy_from_user" | "raw_copy_to_user" | "memcpy_from_msg" | "memcpy_to_msg"
        | "strncpy" | "strncpy_from_user" | "strlcpy" | "strscpy" => {
            (args.len() >= 3).then(|| (SizeSinkKind::CopyLength, vec![2]))
        }
        "copy_from_sockptr" => (args.len() >= 3).then(|| (SizeSinkKind::CopyLength, vec![2])),
        "memdup_user" | "memdup_user_nul" | "vmemdup_user" => {
            (args.len() >= 2).then(|| (SizeSinkKind::AllocSize, vec![1]))
        }
        "skb_put" | "skb_push" | "skb_pull" | "pskb_may_pull" => {
            (args.len() >= 2).then(|| (SizeSinkKind::CopyLength, vec![1]))
        }
        "sock_kmalloc" | "sock_alloc_send_skb" => {
            (args.len() >= 2).then(|| (SizeSinkKind::AllocSize, vec![1]))
        }
        _ => None,
    }
}

/// Computes both the arithmetic `BinOp`s (`SizeOverflow` obligations) and the set of all SSA/parameter
/// variable names flowing into size/length/index sinks.
pub fn analyze_size_flow(func: &Function) -> (BTreeMap<String, SizeSinkKind>, HashSet<String>) {
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();
    let mut binops: HashMap<String, BinOp> = HashMap::new();
    let mut non_ashr_users: HashSet<String> = HashSet::new();
    let mut has_ashr_user: HashSet<String> = HashSet::new();
    let mut worklist: Vec<(String, SizeSinkKind)> = Vec::new();

    let push_op = |op: &Operand, vec: &mut Vec<String>| {
        if let Operand::Local(name) = op {
            vec.push(name.clone());
        }
    };
    let mark_non_ashr = |op: &Operand, set: &mut HashSet<String>| {
        if let Operand::Local(name) = op {
            set.insert(name.clone());
        }
    };

    for blk in &func.blocks {
        for inst in &blk.insts {
            match inst {
                Inst::BinOp {
                    op,
                    lhs,
                    rhs,
                    result,
                    ..
                } => {
                    let mut v = Vec::new();
                    push_op(lhs, &mut v);
                    push_op(rhs, &mut v);
                    deps.insert(result.clone(), v);
                    if *op == BinOp::AShr {
                        if let Operand::Local(ln) = lhs {
                            has_ashr_user.insert(ln.clone());
                        }
                        mark_non_ashr(rhs, &mut non_ashr_users);
                    } else {
                        mark_non_ashr(lhs, &mut non_ashr_users);
                        mark_non_ashr(rhs, &mut non_ashr_users);
                    }
                    if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Shl) {
                        binops.insert(result.clone(), *op);
                    }
                }
                Inst::Trunc { val, result, .. }
                | Inst::ZExt { val, result, .. }
                | Inst::SExt { val, result, .. }
                | Inst::Freeze { val, result, .. } => {
                    let mut v = Vec::new();
                    push_op(val, &mut v);
                    deps.insert(result.clone(), v);
                    mark_non_ashr(val, &mut non_ashr_users);
                }
                Inst::Select { t, f, result, .. } => {
                    let mut v = Vec::new();
                    push_op(t, &mut v);
                    push_op(f, &mut v);
                    deps.insert(result.clone(), v);
                    mark_non_ashr(t, &mut non_ashr_users);
                    mark_non_ashr(f, &mut non_ashr_users);
                }
                Inst::Phi {
                    incoming, result, ..
                } => {
                    let mut v = Vec::new();
                    for (op, _) in incoming {
                        push_op(op, &mut v);
                        mark_non_ashr(op, &mut non_ashr_users);
                    }
                    deps.insert(result.clone(), v);
                }
                Inst::Call { callee, args, .. } => {
                    for (a, _) in args {
                        mark_non_ashr(a, &mut non_ashr_users);
                    }
                    if let Some((kind, idxs)) = sink_size_arg_indices(callee, args) {
                        for idx in idxs {
                            if let Some((Operand::Local(n), _)) = args.get(idx) {
                                worklist.push((n.clone(), kind));
                            }
                        }
                    }
                }
                Inst::GetElementPtr { indices, .. } => {
                    for (op, _) in indices {
                        mark_non_ashr(op, &mut non_ashr_users);
                    }
                }
                _ => {}
            }
        }
    }

    let mut out: BTreeMap<String, SizeSinkKind> = BTreeMap::new();
    let mut visited: HashSet<String> = HashSet::new();
    while let Some((cur, kind)) = worklist.pop() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        if let Some(&op) = binops.get(&cur) {
            // Skip `shl %x, 32` whose sole consumer is `ashr` (LLVM 32->64 sext idiom).
            let is_sext_shl =
                op == BinOp::Shl && has_ashr_user.contains(&cur) && !non_ashr_users.contains(&cur);
            if !is_sext_shl {
                out.entry(cur.clone()).or_insert(kind);
            }
        }
        if let Some(inputs) = deps.get(&cur) {
            for inp in inputs {
                if !visited.contains(inp) {
                    worklist.push((inp.clone(), kind));
                }
            }
        }
    }
    (out, visited)
}

/// Computes the backward slice from allocation size arguments and copy length arguments
/// back to `BinOp` (`Add`/`Sub`/`Mul`/`Shl`) local definitions.
pub fn analyze_size_overflow_ops(func: &Function) -> BTreeMap<String, SizeSinkKind> {
    analyze_size_flow(func).0
}

fn small_negative_imm(t: &Term, w: u32) -> Option<u128> {
    let Term::BitVecLit(c, bw) = t else {
        return None;
    };
    if *bw != w || !(8..=64).contains(&w) {
        return None;
    }
    let mask = if w == 64 {
        u64::MAX as u128
    } else {
        (1u128 << w) - 1
    };
    let sign_bit = 1u128 << (w - 1);
    if (*c & sign_bit) == 0 {
        return None;
    }
    let neg_k = ((!*c).wrapping_add(1)) & mask;
    (1..=1_048_576).contains(&neg_k).then_some(neg_k)
}

/// Builds a `SizeOverflow` SMT safety goal (true = safe / no unsigned overflow or underflow)
/// for an arithmetic instruction feeding a size/length parameter.
pub fn size_overflow_formula(op: BinOp, a: Term, b: Term, w: u32) -> Option<Formula> {
    if w == 0 || w > 64 {
        return None;
    }
    match op {
        BinOp::Add => {
            if let Some(k) = small_negative_imm(&b, w) {
                Some(c_sub_nuw(a, Term::bv_lit(k, w), w))
            } else if let Some(k) = small_negative_imm(&a, w) {
                Some(c_sub_nuw(b, Term::bv_lit(k, w), w))
            } else {
                Some(c_add_nuw(a, b, w))
            }
        }
        BinOp::Sub => Some(c_sub_nuw(a, b, w)),
        BinOp::Mul => Some(c_mul_nuw(a, b, w)),
        BinOp::Shl => {
            let in_range =
                Formula::BvULt(Box::new(b.clone()), Box::new(Term::bv_lit(w as u128, w)));
            let shifted = Term::BVShl(
                Box::new(Term::ZeroExtend(w, Box::new(a))),
                Box::new(Term::ZeroExtend(w, Box::new(b))),
            );
            let upper_zero = Formula::eq(
                Term::Extract(2 * w - 1, w, Box::new(shifted)),
                Term::bv_lit(0, w),
            );
            Some(Formula::and(vec![in_range, upper_zero]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_module;

    #[test]
    fn tracks_add_and_mul_into_kmalloc_and_memcpy() {
        let ir = r#"
define ptr @copy_with_hdr(i32 %user_len, ptr %src) {
entry:
  %tot = add i32 %user_len, 16
  %z = zext i32 %tot to i64
  %p = call ptr @kmalloc(i64 %z)
  %cpysz = zext i32 %user_len to i64
  call void @llvm.memcpy.p0.p0.i64(ptr %p, ptr %src, i64 %cpysz, i1 false)
  ret ptr %p
}
"#;
        let m = parse_module(ir).expect("parse");
        let ops = analyze_size_overflow_ops(&m.functions[0]);
        assert_eq!(ops.get("tot"), Some(&SizeSinkKind::AllocSize));
    }

    #[test]
    fn skips_gep_sext_shl_and_treats_neg_add_as_sub_underflow() {
        let ir = r#"
define void @rpl_idx(ptr %buf, ptr %src, i64 %n, i64 %seg, i32 %n32) {
entry:
  %sub = sub i64 %n, %seg
  %sext = shl i64 %sub, 32
  %off = ashr exact i64 %sext, 28
  %p = getelementptr i8, ptr %buf, i64 %off
  %len = add i32 %n32, -8
  %z = zext i32 %len to i64
  call void @llvm.memcpy.p0.p0.i64(ptr %p, ptr %src, i64 %z, i1 false)
  ret void
}
"#;
        let m = parse_module(ir).expect("parse");
        let ops = analyze_size_overflow_ops(&m.functions[0]);
        assert!(!ops.contains_key("sext"));
        assert!(!ops.contains_key("sub"));
        assert_eq!(ops.get("len"), Some(&SizeSinkKind::CopyLength));
        let n32 = Term::var("n", probare_ir::Sort::BitVec(32));
        let goal =
            size_overflow_formula(BinOp::Add, n32.clone(), Term::bv_lit(0xffff_fff8, 32), 32)
                .unwrap();
        assert_eq!(
            goal,
            Formula::BvUGe(Box::new(n32), Box::new(Term::bv_lit(8, 32)))
        );
    }
}
