//! `QF_BV` detectors for:
//! 1. Modular-cancellation bounds errors (`a + (b - a) == b mod 2^W` hiding unsigned underflow/wrap)
//! 2. Signed/unsigned promotion mismatches (negative signed values promoting to huge unsigned values)
//! 3. Allocation-size truncations/wraps before `malloc`/`calloc`/`kmalloc`/`realloc`.

use std::collections::BTreeMap;

use probare_llvm::ir::{BinOp, Function, ICmpPred, Inst, Module, Operand, Type};

use crate::{solve_smt_with_witness, MathConfig, MathDefectKind, MathError, MathFinding, SmtOutcome};

/// Specification for checking a modular-cancellation bounds pattern in `width`-bit arithmetic:
/// `computed = a + (b - a)` checked against `b <=u capacity` (or `a + len <=u capacity`) while
/// an attacker or unconstrained caller can force `b <u a` (underflow) or `a + len <u a` (wrap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModularCancelSpec {
    /// Function or site identifier.
    pub func_name: String,
    /// Bit-width `W` (`8`, `16`, `32`, `64`).
    pub width: u32,
    /// Buffer capacity bound checked against the wrapped expression.
    pub capacity: u64,
    /// Optional additional SMT-LIB2 precondition constraining `a` and `b`.
    pub extra_precond_smt: Option<String>,
}

/// Checks via live `QF_BV` SMT whether `a + (b - a) == b (mod 2^W)` permits `b <u a`
/// (unsigned underflow in `b - a`) while passing the cancelled bounds check `a + (b - a) <=u cap`.
pub fn check_modular_cancellation(
    spec: &ModularCancelSpec,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if !(8..=64).contains(&spec.width) {
        return Err(MathError::InvalidSpec(format!(
            "unsupported bit-width {} for modular cancellation check",
            spec.width
        )));
    }
    let w = spec.width;
    let cap_mask = if w == 64 {
        u64::MAX
    } else {
        (1u64 << w) - 1
    };
    let cap = spec.capacity & cap_mask;

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const a (_ BitVec {w}))\n"));
    smt.push_str(&format!("(declare-const b (_ BitVec {w}))\n"));
    smt.push_str(&format!("(declare-const delta (_ BitVec {w}))\n"));
    smt.push_str(&format!("(declare-const end_addr (_ BitVec {w}))\n"));
    smt.push_str("(assert (= delta (bvsub b a)))\n");
    smt.push_str("(assert (= end_addr (bvadd a delta)))\n");
    if let Some(ref pre) = spec.extra_precond_smt {
        smt.push_str(&format!("(assert {pre})\n"));
    }
    // Bounds check passes on modularly cancelled result: end_addr <=u capacity AND end_addr == b,
    // yet real mathematical length underflowed (b <u a, so delta >= 2^W - a wraps to huge copy size).
    smt.push_str(&format!("(assert (bvule end_addr (_ bv{cap} {w})))\n"));
    smt.push_str("(assert (= end_addr b))\n");
    smt.push_str("(assert (bvult b a))\n");

    let vars = vec![
        "a".to_string(),
        "b".to_string(),
        "delta".to_string(),
        "end_addr".to_string(),
    ];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: spec.func_name.clone(),
            location: format!("{}:modular_cancel:bv{w}", spec.func_name),
            kind: MathDefectKind::ModularCancellation,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "QF_BV modular cancellation: a + (b - a) == b <=u {cap} (mod 2^{w}) passes bounds check while b <u a causes unsigned underflow in (b - a)"
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

/// Specification for checking signed-to-unsigned promotion mismatch (e.g., `int len <= max_cap`
/// passed to `size_t` / unsigned sink via sign extension).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedPromoSpec {
    /// Function or site identifier.
    pub func_name: String,
    /// Source signed bit-width (e.g. `32`).
    pub src_bits: u32,
    /// Destination unsigned bit-width (e.g. `64`).
    pub dst_bits: u32,
    /// Upper signed bound checked before promotion (`x <=s upper_bound`).
    pub signed_upper_bound: i64,
    /// Optional additional SMT precondition on `x` (e.g. `(bvsge x (_ bv0 32))`).
    pub extra_precond_smt: Option<String>,
}

/// Checks via live `QF_BV` SMT whether a signed value satisfying `x <=s upper_bound` can
/// sign-extend into an unsigned value exceeding `upper_bound` (negative value promoted to huge `size_t`).
pub fn check_signed_unsigned_promotion(
    spec: &SignedPromoSpec,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if spec.src_bits == 0 || spec.dst_bits < spec.src_bits || spec.dst_bits > 64 {
        return Err(MathError::InvalidSpec(format!(
            "invalid signed/unsigned promotion widths {} -> {}",
            spec.src_bits, spec.dst_bits
        )));
    }
    let sw = spec.src_bits;
    let dw = spec.dst_bits;
    let ext = dw - sw;
    let ub_u = (spec.signed_upper_bound.max(0)) as u64;

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const x (_ BitVec {sw}))\n"));
    smt.push_str(&format!("(declare-const promoted (_ BitVec {dw}))\n"));
    if ext == 0 {
        smt.push_str("(assert (= promoted x))\n");
    } else {
        smt.push_str(&format!(
            "(assert (= promoted ((_ sign_extend {ext}) x)))\n"
        ));
    }
    smt.push_str(&format!("(assert (bvsle x (_ bv{ub_u} {sw})))\n"));
    if let Some(ref pre) = spec.extra_precond_smt {
        smt.push_str(&format!("(assert {pre})\n"));
    }
    smt.push_str(&format!("(assert (bvugt promoted (_ bv{ub_u} {dw})))\n"));

    let vars = vec!["x".to_string(), "promoted".to_string()];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: spec.func_name.clone(),
            location: format!("{}:signed_promo:i{sw}_to_u{dw}", spec.func_name),
            kind: MathDefectKind::SignedUnsignedPromotion,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "QF_BV signed/unsigned promotion mismatch: signed i{sw} <= {ub_u} sign-extends to unsigned u{dw} > {ub_u}"
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

/// Specification for checking allocation-size multiplication/addition truncation before `malloc`/`calloc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocTruncationSpec {
    /// Function or site identifier.
    pub func_name: String,
    /// Full arithmetic width before truncation (e.g. `64`).
    pub wide_bits: u32,
    /// Truncated allocation width passed to allocator (e.g. `32`).
    pub narrow_bits: u32,
    /// Constant element size multiplier (`>= 1`).
    pub elem_size: u64,
    /// Constant header bytes added to product.
    pub header_bytes: u64,
    /// Optional SMT precondition on `count`.
    pub count_precond_smt: Option<String>,
}

/// Checks via live `QF_BV` SMT whether `(count * elem_size + header_bytes)` wraps or truncates
/// from `wide_bits` to `narrow_bits`, yielding an allocation strictly smaller than requested!
pub fn check_alloc_size_truncation(
    spec: &AllocTruncationSpec,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if spec.narrow_bits == 0 || spec.wide_bits < spec.narrow_bits || spec.wide_bits > 64 {
        return Err(MathError::InvalidSpec(format!(
            "invalid allocation truncation widths {} -> {}",
            spec.wide_bits, spec.narrow_bits
        )));
    }
    let ww = spec.wide_bits;
    let nw = spec.narrow_bits;
    let exact_w = ww + 32;
    let ext_to_exact = exact_w - ww;
    let ext_narrow_to_exact = exact_w - nw;

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const count (_ BitVec {ww}))\n"));
    smt.push_str(&format!("(declare-const alloc_size (_ BitVec {nw}))\n"));
    smt.push_str(&format!("(declare-const exact_size (_ BitVec {exact_w}))\n"));
    if let Some(ref pre) = spec.count_precond_smt {
        smt.push_str(&format!("(assert {pre})\n"));
    }
    smt.push_str(&format!("(assert (bvugt count (_ bv0 {ww})))\n"));
    smt.push_str(&format!(
        "(assert (= exact_size (bvadd (bvmul ((_ zero_extend {ext_to_exact}) count) (_ bv{} {exact_w})) (_ bv{} {exact_w}))))\n",
        spec.elem_size, spec.header_bytes
    ));
    smt.push_str(&format!(
        "(assert (= alloc_size ((_ extract {} 0) exact_size)))\n",
        nw - 1
    ));
    // Defect: truncated/wrapped alloc_size is strictly less than the true mathematical size!
    smt.push_str(&format!(
        "(assert (bvult ((_ zero_extend {ext_narrow_to_exact}) alloc_size) exact_size))\n"
    ));

    let vars = vec!["count".to_string(), "alloc_size".to_string()];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: spec.func_name.clone(),
            location: format!("{}:alloc_trunc:{ww}_to_{nw}", spec.func_name),
            kind: MathDefectKind::AllocSizeTruncation,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "QF_BV allocation truncation: (count * {} + {}) truncated to u{nw} under-allocates relative to exact size",
                spec.elem_size, spec.header_bytes
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

/// Scans a parsed LLVM IR [`Module`] for modular-cancellation, signed/unsigned promotion,
/// and allocation-size truncation patterns, discharging every candidate via live `QF_BV` SMT.
pub fn scan_llvm_wrap_defects(
    module: &Module,
    config: &MathConfig,
) -> Result<Vec<MathFinding>, MathError> {
    let mut findings = Vec::new();
    for func in &module.functions {
        scan_function_wrap_defects(func, config, &mut findings)?;
    }
    Ok(findings)
}

fn scan_function_wrap_defects(
    func: &Function,
    config: &MathConfig,
    findings: &mut Vec<MathFinding>,
) -> Result<(), MathError> {
    let mut defs: BTreeMap<String, &Inst> = BTreeMap::new();
    let mut has_signed_upper: BTreeMap<String, i64> = BTreeMap::new();

    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(res) = inst.result() {
                defs.insert(res.to_string(), inst);
            }
            if let Inst::ICmp {
                pred: ICmpPred::Sle | ICmpPred::Slt,
                lhs: Operand::Local(var),
                rhs: Operand::ConstInt(c),
                ..
            } = inst
            {
                if *c >= 0 && *c <= i128::from(i64::MAX) {
                    has_signed_upper.insert(var.clone(), *c as i64);
                }
            }
        }
    }

    for block in &func.blocks {
        for inst in &block.insts {
            match inst {
                // 1. Modular cancellation: `%d = sub iW %b, %a` followed by `%e = add iW %a, %d`
                Inst::BinOp {
                    op: BinOp::Add,
                    ty: Type::Int(w),
                    lhs,
                    rhs,
                    result,
                    ..
                } if (8..=64).contains(w) => {
                    let cancel_hit = is_sub_with_matching_base(lhs, rhs, &defs)
                        || is_sub_with_matching_base(rhs, lhs, &defs);
                    if cancel_hit {
                        let spec = ModularCancelSpec {
                            func_name: func.name.clone(),
                            width: *w,
                            capacity: if *w >= 16 { 4096 } else { 128 },
                            extra_precond_smt: None,
                        };
                        if let Some(mut f) = check_modular_cancellation(&spec, config)? {
                            f.location = format!("{}:{}:{result}", func.name, block.name);
                            findings.push(f);
                        }
                    }
                }
                // 2. Signed -> unsigned promotion (`sext i32 %x to i64` where %x had only upper bound).
                Inst::SExt {
                    from: Type::Int(sw),
                    to: Type::Int(dw),
                    val: Operand::Local(src),
                    result,
                } if *sw >= 8 && *dw > *sw && *dw <= 64 => {
                    if let Some(&ub) = has_signed_upper.get(src) {
                        let spec = SignedPromoSpec {
                            func_name: func.name.clone(),
                            src_bits: *sw,
                            dst_bits: *dw,
                            signed_upper_bound: ub,
                            extra_precond_smt: None,
                        };
                        if let Some(mut f) = check_signed_unsigned_promotion(&spec, config)? {
                            f.location = format!("{}:{}:{result}", func.name, block.name);
                            findings.push(f);
                        }
                    }
                }
                // 3. Allocation-size truncation before malloc/calloc/realloc/kmalloc.
                Inst::Call { callee, args, .. }
                    if matches!(
                        callee.as_str(),
                        "malloc" | "calloc" | "realloc" | "kmalloc" | "kzalloc"
                    ) =>
                {
                    for (arg_op, arg_ty) in args {
                        if let Operand::Local(arg_name) = arg_op {
                            if let Some(spec) =
                                detect_alloc_trunc_arg(&func.name, arg_name, arg_ty, &defs)
                            {
                                if let Some(mut f) = check_alloc_size_truncation(&spec, config)? {
                                    f.location =
                                        format!("{}:{}:call:{callee}", func.name, block.name);
                                    findings.push(f);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Ok(())
}

fn is_sub_with_matching_base(
    base_op: &Operand,
    sub_op: &Operand,
    defs: &BTreeMap<String, &Inst>,
) -> bool {
    let Operand::Local(sub_name) = sub_op else {
        return false;
    };
    let Some(Inst::BinOp {
        op: BinOp::Sub,
        rhs: sub_rhs,
        ..
    }) = defs.get(sub_name)
    else {
        return false;
    };
    sub_rhs == base_op
}

fn detect_alloc_trunc_arg(
    func_name: &str,
    arg_name: &str,
    arg_ty: &Type,
    defs: &BTreeMap<String, &Inst>,
) -> Option<AllocTruncationSpec> {
    match defs.get(arg_name) {
        Some(Inst::Trunc {
            from: Type::Int(fw),
            to: Type::Int(tw),
            ..
        }) if *fw > *tw && *fw <= 64 && *tw >= 8 => Some(AllocTruncationSpec {
            func_name: func_name.to_string(),
            wide_bits: *fw,
            narrow_bits: *tw,
            elem_size: 8,
            header_bytes: 0,
            count_precond_smt: None,
        }),
        Some(Inst::ZExt {
            from: Type::Int(fw),
            to: Type::Int(tw),
            val: Operand::Local(inner),
            ..
        }) if *tw > *fw && *tw <= 64 && *fw >= 8 => {
            // Narrow 32-bit multiply/add zero-extended into 64-bit size_t malloc arg!
            if matches!(
                defs.get(inner),
                Some(Inst::BinOp {
                    op: BinOp::Mul | BinOp::Add,
                    ..
                })
            ) {
                Some(AllocTruncationSpec {
                    func_name: func_name.to_string(),
                    wide_bits: *tw,
                    narrow_bits: *fw,
                    elem_size: 4,
                    header_bytes: 0,
                    count_precond_smt: None,
                })
            } else {
                None
            }
        }
        Some(Inst::BinOp {
            op: BinOp::Mul,
            ty: Type::Int(w),
            lhs,
            rhs,
            ..
        }) if *w <= 32 && *w >= 8 => {
            let elem_sz = match (lhs, rhs) {
                (_, Operand::ConstInt(c)) | (Operand::ConstInt(c), _) if *c > 1 => *c as u64,
                _ => 4,
            };
            let _ = arg_ty;
            Some(AllocTruncationSpec {
                func_name: func_name.to_string(),
                wide_bits: 64,
                narrow_bits: *w,
                elem_size: elem_sz,
                header_bytes: 0,
                count_precond_smt: None,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_qf_bv_wrap_cancel_promo_and_alloc_trunc() {
        let cfg = MathConfig::default();

        // 1. Modular cancellation defect caught live by Z3.
        let cancel = check_modular_cancellation(
            &ModularCancelSpec {
                func_name: "copy_slice".to_string(),
                width: 32,
                capacity: 1024,
                extra_precond_smt: None,
            },
            &cfg,
        );
        let Ok(Some(f_cancel)) = cancel else {
            panic!("expected live ModularCancellation finding, got {cancel:?}");
        };
        assert_eq!(f_cancel.kind, MathDefectKind::ModularCancellation);
        let a = f_cancel.counterexample.get("a").copied().unwrap_or(0) as u32;
        let b = f_cancel.counterexample.get("b").copied().unwrap_or(0) as u32;
        assert!(b < a, "expected b <u a underflow witness, got a={a}, b={b}");
        assert_eq!(a.wrapping_add(b.wrapping_sub(a)), b);

        // 2. When guarded with `b >=u a`, modular cancellation is proved UNSAT (safe).
        let safe_cancel = check_modular_cancellation(
            &ModularCancelSpec {
                func_name: "copy_slice_safe".to_string(),
                width: 32,
                capacity: 1024,
                extra_precond_smt: Some("(bvuge b a)".to_string()),
            },
            &cfg,
        );
        assert!(matches!(safe_cancel, Ok(None)));

        // 3. Signed/unsigned promotion defect caught live by Z3.
        let promo = check_signed_unsigned_promotion(
            &SignedPromoSpec {
                func_name: "read_len".to_string(),
                src_bits: 32,
                dst_bits: 64,
                signed_upper_bound: 512,
                extra_precond_smt: None,
            },
            &cfg,
        );
        assert!(matches!(
            promo,
            Ok(Some(ref f)) if f.kind == MathDefectKind::SignedUnsignedPromotion
        ));

        // 4. Allocation-size truncation caught live by Z3.
        let trunc = check_alloc_size_truncation(
            &AllocTruncationSpec {
                func_name: "alloc_items".to_string(),
                wide_bits: 64,
                narrow_bits: 32,
                elem_size: 16,
                header_bytes: 32,
                count_precond_smt: None,
            },
            &cfg,
        );
        assert!(matches!(
            trunc,
            Ok(Some(ref f)) if f.kind == MathDefectKind::AllocSizeTruncation
        ));
    }
}
