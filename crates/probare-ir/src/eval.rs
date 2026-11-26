//! Concrete evaluator for terms and formulas in logic IR.

use std::collections::HashMap;

use probare_core::mutant;

use crate::formula::Formula;
use crate::predicates::{from_twos_complement, to_twos_complement};
use crate::sort::Sort;
use crate::term::Term;

/// A concrete value assigned to a logic IR symbol in a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelValue {
    /// Boolean value.
    Bool(bool),
    /// Bit-vector value masked to given width.
    BitVec(u128, u32),
    /// Array mapping index bit-vector to element bit-vector with a default.
    Array(HashMap<u128, u128>, u128),
}

impl ModelValue {
    /// Returns boolean if this is a Bool value.
    pub fn as_bool(&self) -> Result<bool, EvalError> {
        match self {
            ModelValue::Bool(b) => Ok(*b),
            _ => Err(EvalError::TypeMismatch("expected Bool".into())),
        }
    }

    /// Returns `(val, width)` if this is a BitVec value.
    pub fn as_bv(&self) -> Result<(u128, u32), EvalError> {
        match self {
            ModelValue::BitVec(val, w) => Ok((*val, *w)),
            _ => Err(EvalError::TypeMismatch("expected BitVec".into())),
        }
    }
}

/// Errors occurring during concrete evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvalError {
    /// Variable is missing from assignment.
    UnboundVariable(String),
    /// Type mismatch in term evaluation.
    TypeMismatch(String),
    /// Division by zero in concrete term.
    DivZero,
    /// Unsupported unbounded quantifier in concrete evaluation.
    UnboundedQuantifier(String),
}

/// Evaluates a logic term in a concrete assignment.
pub fn eval_term(term: &Term, env: &HashMap<String, ModelValue>) -> Result<ModelValue, EvalError> {
    match term {
        Term::Var(name, _) => env
            .get(name)
            .cloned()
            .ok_or_else(|| EvalError::UnboundVariable(name.clone())),
        Term::BoolLit(b) => Ok(ModelValue::Bool(*b)),
        Term::BitVecLit(v, w) => Ok(ModelValue::BitVec(*v, *w)),
        Term::BigBitVecLit(bv, w) => Ok(ModelValue::BitVec(bv.as_u64() as u128, *w)),

        Term::BVAdd(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVAdd width mismatch".into()));
            }
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            Ok(ModelValue::BitVec((va.wrapping_add(vb)) & mask, wa))
        }
        Term::BVSub(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVSub width mismatch".into()));
            }
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            Ok(ModelValue::BitVec((va.wrapping_sub(vb)) & mask, wa))
        }
        Term::BVMul(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVMul width mismatch".into()));
            }
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            Ok(ModelValue::BitVec((va.wrapping_mul(vb)) & mask, wa))
        }
        Term::BVUDiv(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVUDiv width mismatch".into()));
            }
            if vb == 0 {
                return Err(EvalError::DivZero);
            }
            Ok(ModelValue::BitVec(va / vb, wa))
        }
        Term::BVSDiv(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVSDiv width mismatch".into()));
            }
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            if sb == 0 {
                return Err(EvalError::DivZero);
            }
            let res = if mutant!("M109", true, false) {
                sa.wrapping_mul(sb)
            } else {
                sa.wrapping_div(sb)
            };
            Ok(ModelValue::BitVec(to_twos_complement(res, wa), wa))
        }
        Term::BVURem(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVURem width mismatch".into()));
            }
            if vb == 0 {
                return Err(EvalError::DivZero);
            }
            Ok(ModelValue::BitVec(va % vb, wa))
        }
        Term::BVSRem(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVSRem width mismatch".into()));
            }
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            if sb == 0 {
                return Err(EvalError::DivZero);
            }
            let res = sa.wrapping_rem(sb);
            Ok(ModelValue::BitVec(to_twos_complement(res, wa), wa))
        }
        Term::BVNeg(a) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            Ok(ModelValue::BitVec((!va).wrapping_add(1) & mask, wa))
        }
        Term::BVAnd(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVAnd width mismatch".into()));
            }
            Ok(ModelValue::BitVec(va & vb, wa))
        }
        Term::BVOr(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVOr width mismatch".into()));
            }
            Ok(ModelValue::BitVec(va | vb, wa))
        }
        Term::BVXor(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVXor width mismatch".into()));
            }
            Ok(ModelValue::BitVec(va ^ vb, wa))
        }
        Term::BVNot(a) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            Ok(ModelValue::BitVec((!va) & mask, wa))
        }
        Term::BVShl(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVShl width mismatch".into()));
            }
            let mask = if wa >= 128 {
                u128::MAX
            } else {
                (1u128 << wa) - 1
            };
            let res = if vb >= wa as u128 {
                0
            } else {
                (va << (vb as u32)) & mask
            };
            Ok(ModelValue::BitVec(res, wa))
        }
        Term::BVLshr(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVLshr width mismatch".into()));
            }
            let res = if vb >= wa as u128 {
                0
            } else {
                va >> (vb as u32)
            };
            Ok(ModelValue::BitVec(res, wa))
        }
        Term::BVAshr(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            if wa != wb {
                return Err(EvalError::TypeMismatch("BVAshr width mismatch".into()));
            }
            let sa = from_twos_complement(va, wa);
            let shift = (vb as u32).min(wa - 1);
            let res = sa >> shift;
            Ok(ModelValue::BitVec(to_twos_complement(res, wa), wa))
        }
        Term::ZeroExtend(k, a) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            Ok(ModelValue::BitVec(va, wa + k))
        }
        Term::SignExtend(k, a) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let sa = from_twos_complement(va, wa);
            Ok(ModelValue::BitVec(to_twos_complement(sa, wa + k), wa + k))
        }
        Term::Extract(hi, lo, a) => {
            let (va, _) = eval_term(a, env)?.as_bv()?;
            let shifted = va >> lo;
            let width = hi - lo + 1;
            let mask = if width >= 128 {
                u128::MAX
            } else {
                (1u128 << width) - 1
            };
            Ok(ModelValue::BitVec(shifted & mask, width))
        }
        Term::Select(arr, idx) => {
            let (i_val, _) = eval_term(idx, env)?.as_bv()?;
            match eval_term(arr, env)? {
                ModelValue::Array(map, default_val) => {
                    let val = map.get(&i_val).copied().unwrap_or(default_val);
                    // Determine element bit width from array sort if available
                    let elem_w = match arr.sort() {
                        Some(Sort::Array(_, elem)) => elem.bit_width().unwrap_or(8),
                        _ => 8,
                    };
                    Ok(ModelValue::BitVec(val, elem_w))
                }
                _ => Err(EvalError::TypeMismatch("Select on non-array".into())),
            }
        }
        Term::Store(arr, idx, val) => {
            let (i_val, _) = eval_term(idx, env)?.as_bv()?;
            let (v_val, _) = eval_term(val, env)?.as_bv()?;
            match eval_term(arr, env)? {
                ModelValue::Array(mut map, default_val) => {
                    if v_val == default_val {
                        map.remove(&i_val);
                    } else {
                        map.insert(i_val, v_val);
                    }
                    Ok(ModelValue::Array(map, default_val))
                }
                _ => Err(EvalError::TypeMismatch("Store on non-array".into())),
            }
        }
        Term::BVConcat(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            let total_w = wa + wb;
            let res = if total_w > 128 {
                return Err(EvalError::TypeMismatch("BVConcat total width > 128".into()));
            } else {
                (va << wb) | vb
            };
            Ok(ModelValue::BitVec(res, total_w))
        }
        Term::Ite(cond, then_t, else_t) => {
            if eval_formula(cond, env)? {
                eval_term(then_t, env)
            } else {
                eval_term(else_t, env)
            }
        }
        Term::Fma(a, b, c) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, _) = eval_term(b, env)?.as_bv()?;
            let (vc, _) = eval_term(c, env)?.as_bv()?;
            if wa == 32 {
                let fa = f32::from_bits(va as u32);
                let fb = f32::from_bits(vb as u32);
                let fc = f32::from_bits(vc as u32);
                let res = fa.mul_add(fb, fc);
                Ok(ModelValue::BitVec(res.to_bits() as u128, 32))
            } else {
                let fa = f64::from_bits(va as u64);
                let fb = f64::from_bits(vb as u64);
                let fc = f64::from_bits(vc as u64);
                let res = fa.mul_add(fb, fc);
                Ok(ModelValue::BitVec(res.to_bits() as u128, 64))
            }
        }
    }
}

/// Evaluates a logic formula in a concrete assignment.
pub fn eval_formula(
    formula: &Formula,
    env: &HashMap<String, ModelValue>,
) -> Result<bool, EvalError> {
    match formula {
        Formula::True => Ok(true),
        Formula::False => Ok(false),
        Formula::Var(name) => match env.get(name) {
            Some(ModelValue::Bool(b)) => Ok(*b),
            Some(_) => Err(EvalError::TypeMismatch(
                "expected Bool for formula var".into(),
            )),
            None => Err(EvalError::UnboundVariable(name.clone())),
        },
        Formula::Not(inner) => Ok(!eval_formula(inner, env)?),
        Formula::And(conjuncts) => {
            for c in conjuncts {
                if !eval_formula(c, env)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Formula::Or(disjuncts) => {
            for d in disjuncts {
                if eval_formula(d, env)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Formula::Implies(a, b) => {
            if !eval_formula(a, env)? {
                Ok(true)
            } else {
                eval_formula(b, env)
            }
        }
        Formula::Iff(a, b) => Ok(eval_formula(a, env)? == eval_formula(b, env)?),

        Formula::Eq(a, b) => {
            let va = eval_term(a, env)?;
            let vb = eval_term(b, env)?;
            let eq = match (&va, &vb) {
                (ModelValue::Array(m1, d1), ModelValue::Array(m2, d2)) => {
                    d1 == d2
                        && m1.iter().all(|(k, v)| m2.get(k).copied().unwrap_or(*d2) == *v)
                        && m2.iter().all(|(k, v)| m1.get(k).copied().unwrap_or(*d1) == *v)
                }
                _ => va == vb,
            };
            Ok(eq)
        }

        Formula::BvULt(a, b) => {
            let (va, _) = eval_term(a, env)?.as_bv()?;
            let (vb, _) = eval_term(b, env)?.as_bv()?;
            Ok(va < vb)
        }
        Formula::BvULe(a, b) => {
            let (va, _) = eval_term(a, env)?.as_bv()?;
            let (vb, _) = eval_term(b, env)?.as_bv()?;
            Ok(va <= vb)
        }
        Formula::BvUGt(a, b) => {
            let (va, _) = eval_term(a, env)?.as_bv()?;
            let (vb, _) = eval_term(b, env)?.as_bv()?;
            Ok(va > vb)
        }
        Formula::BvUGe(a, b) => {
            let (va, _) = eval_term(a, env)?.as_bv()?;
            let (vb, _) = eval_term(b, env)?.as_bv()?;
            Ok(va >= vb)
        }

        Formula::BvSLt(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            Ok(sa < sb)
        }
        Formula::BvSLe(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            Ok(sa <= sb)
        }
        Formula::BvSGt(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            Ok(sa > sb)
        }
        Formula::BvSGe(a, b) => {
            let (va, wa) = eval_term(a, env)?.as_bv()?;
            let (vb, wb) = eval_term(b, env)?.as_bv()?;
            let sa = from_twos_complement(va, wa);
            let sb = from_twos_complement(vb, wb);
            Ok(sa >= sb)
        }

        Formula::Forall { var, sort, body } => eval_quantifier(var, sort, body, true, env),
        Formula::Exists { var, sort, body } => eval_quantifier(var, sort, body, false, env),
    }
}

fn eval_quantifier(
    var: &str,
    sort: &Sort,
    body: &Formula,
    is_forall: bool,
    env: &HashMap<String, ModelValue>,
) -> Result<bool, EvalError> {
    match sort {
        Sort::Bool => {
            for b in [false, true] {
                let mut sub_env = env.clone();
                sub_env.insert(var.to_string(), ModelValue::Bool(b));
                let res = eval_formula(body, &sub_env)?;
                if is_forall && !res {
                    return Ok(false);
                }
                if !is_forall && res {
                    return Ok(true);
                }
            }
            Ok(is_forall)
        }
        Sort::BitVec(w) => {
            // Check for bounded quantifier pattern:
            // lo <= var && var < hi => inner_body (forall)
            // lo <= var && var < hi && inner_body (exists)
            if let Some((lo, hi, is_signed)) = extract_bounds(var, body, is_forall, env)? {
                if is_signed {
                    let slo = from_twos_complement(lo, *w);
                    let shi = from_twos_complement(hi, *w);
                    if slo >= shi {
                        return Ok(is_forall); // empty range
                    }
                    for i in slo..shi {
                        let mut sub_env = env.clone();
                        sub_env.insert(
                            var.to_string(),
                            ModelValue::BitVec(to_twos_complement(i, *w), *w),
                        );
                        let res = eval_formula(body, &sub_env)?;
                        if is_forall && !res {
                            return Ok(false);
                        }
                        if !is_forall && res {
                            return Ok(true);
                        }
                    }
                } else {
                    if lo >= hi {
                        return Ok(is_forall); // empty range
                    }
                    for i in lo..hi {
                        let mut sub_env = env.clone();
                        sub_env.insert(var.to_string(), ModelValue::BitVec(i, *w));
                        let res = eval_formula(body, &sub_env)?;
                        if is_forall && !res {
                            return Ok(false);
                        }
                        if !is_forall && res {
                            return Ok(true);
                        }
                    }
                }
                return Ok(is_forall);
            }

            // Small width domain iteration fallback
            if *w <= 8 {
                let limit = 1u128 << w;
                for i in 0..limit {
                    let mut sub_env = env.clone();
                    sub_env.insert(var.to_string(), ModelValue::BitVec(i, *w));
                    let res = eval_formula(body, &sub_env)?;
                    if is_forall && !res {
                        return Ok(false);
                    }
                    if !is_forall && res {
                        return Ok(true);
                    }
                }
                Ok(is_forall)
            } else {
                Err(EvalError::UnboundedQuantifier(format!(
                    "quantifier over BitVec({}) without extractable finite bounds",
                    w
                )))
            }
        }
        _ => Err(EvalError::UnboundedQuantifier(format!(
            "quantifier over sort {:?} is not supported in concrete evaluation",
            sort
        ))),
    }
}

/// Attempts to extract bounds `(lo, hi, is_signed)` for variable `var` from `body`.
fn extract_bounds(
    var: &str,
    body: &Formula,
    is_forall: bool,
    env: &HashMap<String, ModelValue>,
) -> Result<Option<(u128, u128, bool)>, EvalError> {
    let guard = if is_forall {
        if let Formula::Implies(antecedent, _) = body {
            antecedent.as_ref()
        } else {
            return Ok(None);
        }
    } else {
        body
    };

    let conjuncts = match guard {
        Formula::And(list) => list.as_slice(),
        other => std::slice::from_ref(other),
    };

    let mut lo_val = None;
    let mut hi_val = None;
    let mut signed = false;

    for c in conjuncts {
        match c {
            Formula::BvULe(lo_term, var_term) | Formula::BvUGe(var_term, lo_term) => {
                if is_var_term(var_term, var) {
                    if let Ok((v, _)) = eval_term(lo_term, env)?.as_bv() {
                        lo_val = Some(v);
                        signed = false;
                    }
                }
            }
            Formula::BvULt(var_term, hi_term) => {
                if is_var_term(var_term, var) {
                    if let Ok((v, _)) = eval_term(hi_term, env)?.as_bv() {
                        hi_val = Some(v);
                        signed = false;
                    }
                }
            }
            Formula::BvSLe(lo_term, var_term) | Formula::BvSGe(var_term, lo_term) => {
                if is_var_term(var_term, var) {
                    if let Ok((v, _)) = eval_term(lo_term, env)?.as_bv() {
                        lo_val = Some(v);
                        signed = true;
                    }
                }
            }
            Formula::BvSLt(var_term, hi_term) => {
                if is_var_term(var_term, var) {
                    if let Ok((v, _)) = eval_term(hi_term, env)?.as_bv() {
                        hi_val = Some(v);
                        signed = true;
                    }
                }
            }
            _ => {}
        }
    }

    if let (Some(lo), Some(hi)) = (lo_val, hi_val) {
        Ok(Some((lo, hi, signed)))
    } else {
        Ok(None)
    }
}

fn is_var_term(term: &Term, var_name: &str) -> bool {
    matches!(term, Term::Var(n, _) if n == var_name)
}

/// Evaluates a [`crate::predicates::SafetyPredicate`] in a concrete model environment.
pub fn eval_safety_predicate(
    pred: &crate::predicates::SafetyPredicate,
    env: &HashMap<String, ModelValue>,
) -> Result<bool, EvalError> {
    eval_formula(&pred.to_formula(), env)
}
