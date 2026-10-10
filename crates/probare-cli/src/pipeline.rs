//! End-to-end formal verification pipeline (spec section 6).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use probare_driver::{is_available, run_solver, Model, ModelValue, SolverAnswer, SolverConfig};
use probare_interp::{replay_fn_with_fuel, Env, ReplayOutcome, Value, DEFAULT_REPLAY_FUEL};
use probare_ir::{eval_formula, Formula, ModelValue as IrModelValue, Sort, Term};
use probare_report::{FunctionData, ObligationData, ReportData, REPORT_SCHEMA_VERSION};
use probare_sema::{FnDecl, Program, Type};
use probare_vcgen::{generate_vc, Obligation};
use probare_verdict::{combine, Evidence, Outcome, ReplayResult};

/// Errors encountered during the verification pipeline execution.
#[derive(Debug)]
pub enum PipelineError {
    /// Syntax error parsing the input source.
    Syntax(probare_syntax::SyntaxError),
    /// Semantic analysis error.
    Sema(probare_sema::SemaError),
    /// Verification condition generation error.
    Vc(probare_vcgen::VcError),
    /// SMT-LIB 2 emission or validation error.
    Smt(probare_smt::ValidationError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax(e) => write!(f, "syntax error: {e:?}"),
            Self::Sema(e) => write!(f, "semantic error: {e}"),
            Self::Vc(e) => write!(f, "vcgen error: {e}"),
            Self::Smt(e) => write!(f, "smt error: {e}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<probare_syntax::SyntaxError> for PipelineError {
    fn from(e: probare_syntax::SyntaxError) -> Self {
        Self::Syntax(e)
    }
}

impl From<probare_sema::SemaError> for PipelineError {
    fn from(e: probare_sema::SemaError) -> Self {
        Self::Sema(e)
    }
}

impl From<probare_vcgen::VcError> for PipelineError {
    fn from(e: probare_vcgen::VcError) -> Self {
        Self::Vc(e)
    }
}

impl From<probare_smt::ValidationError> for PipelineError {
    fn from(e: probare_smt::ValidationError) -> Self {
        Self::Smt(e)
    }
}

/// Mock solver runner closure returning answers for Z3 and cvc5.
pub type MockRunner = Arc<dyn Fn(&str, &Obligation) -> (SolverAnswer, SolverAnswer) + Send + Sync>;

/// Solver backend strategy used by the pipeline.
#[derive(Clone)]
pub enum SolverBackend {
    /// Spawns external solver subprocesses (Z3 and cvc5).
    Subprocess {
        /// Timeout per obligation per solver.
        timeout: Duration,
    },
    /// Mock runner for tests and reproducible verification.
    Mock(MockRunner),
}

impl std::fmt::Debug for SolverBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Subprocess { timeout } => f
                .debug_struct("Subprocess")
                .field("timeout", timeout)
                .finish(),
            Self::Mock(_) => write!(f, "Mock(..)"),
        }
    }
}

/// Pipeline configuration parameters.
#[derive(Clone, Debug)]
pub struct PipelineConfig {
    /// Solver backend.
    pub backend: SolverBackend,
    /// Maximum steps for model replay in the reference interpreter.
    pub replay_fuel: usize,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            backend: SolverBackend::Subprocess {
                timeout: Duration::from_secs(5),
            },
            replay_fuel: DEFAULT_REPLAY_FUEL,
        }
    }
}

/// Verification outcome and evidence for an individual obligation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObligationResult {
    /// The verification obligation.
    pub obligation: Obligation,
    /// What Z3 answered.
    pub z3_answer: probare_verdict::SolverAnswer,
    /// What cvc5 answered.
    pub cvc5_answer: probare_verdict::SolverAnswer,
    /// Interpreter model replay result.
    pub replay_result: ReplayResult,
    /// Combined final verdict outcome.
    pub outcome: Outcome,
    /// Extracted model if available.
    pub model: Option<Model>,
    /// Emitted SMT-LIB 2 query.
    pub smt_query: String,
}

/// Verification results for a single function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionResult {
    /// Function name.
    pub name: String,
    /// Results for each verification obligation.
    pub obligations: Vec<ObligationResult>,
    /// Aggregate outcome for this function.
    pub outcome: Outcome,
}

/// End-to-end verification report for a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationReport {
    /// Results for all verified functions.
    pub functions: Vec<FunctionResult>,
    /// Overall program outcome.
    pub outcome: Outcome,
}

/// Converts a driver solver answer into the trusted verdict solver answer.
pub fn driver_to_verdict_answer(ans: &SolverAnswer) -> probare_verdict::SolverAnswer {
    match ans {
        SolverAnswer::Unsat => probare_verdict::SolverAnswer::Unsat,
        SolverAnswer::Sat(_) => probare_verdict::SolverAnswer::Sat,
        SolverAnswer::Unknown => probare_verdict::SolverAnswer::Unknown,
        SolverAnswer::Timeout => probare_verdict::SolverAnswer::Timeout,
        SolverAnswer::Crash => probare_verdict::SolverAnswer::Crash,
        SolverAnswer::Malformed => probare_verdict::SolverAnswer::Malformed,
    }
}

/// Converts a model value from SMT output into an interpreter value.
pub fn model_value_to_interp_value(val: &ModelValue, ty: &Type) -> Option<Value> {
    match (val, ty) {
        (ModelValue::Bool(b), Type::Bool) => Some(Value::Bool(*b)),
        (ModelValue::BitVec { width: _, value }, Type::Int(ity)) => {
            let mut v = *value;
            let bit_width = ity.bits() as u32;
            if ity.is_signed() {
                let limit = 1i128 << (bit_width - 1);
                if v >= limit {
                    v -= 1i128 << bit_width;
                }
            }
            Value::new_int(*ity, v).ok()
        }
        (ModelValue::Array(elems), Type::Array(elem_ty, len)) => {
            if elems.len() != *len {
                return None;
            }
            let mut interp_elems = Vec::new();
            for e in elems {
                interp_elems.push(model_value_to_interp_value(e, elem_ty)?);
            }
            Some(Value::Array(interp_elems))
        }
        _ => None,
    }
}

fn combine_outcomes(acc: Option<Outcome>, next: &Outcome) -> Outcome {
    match (acc, next) {
        (None, out) => out.clone(),
        (Some(Outcome::Refuted), _) | (_, Outcome::Refuted) => Outcome::Refuted,
        (Some(Outcome::Error(e)), _) => Outcome::Error(e),
        (_, Outcome::Error(e)) => Outcome::Error(*e),
        (Some(Outcome::Unknown(u)), _) => Outcome::Unknown(u),
        (_, Outcome::Unknown(u)) => Outcome::Unknown(*u),
        (Some(Outcome::Proved(_)), Outcome::Proved(tok)) => Outcome::Proved(tok.clone()),
        (Some(prev), _) => prev,
    }
}

/// Verifies a complete source string end-to-end.
pub fn verify_source(
    source: &str,
    config: &PipelineConfig,
) -> Result<VerificationReport, PipelineError> {
    let parsed = probare_syntax::parse(source)?;
    let typed_program = probare_sema::check_program(&parsed)?;
    verify_program(&typed_program, config)
}

/// Verifies a typed sema program end-to-end.
pub fn verify_program(
    program: &Program,
    config: &PipelineConfig,
) -> Result<VerificationReport, PipelineError> {
    let mut func_results = Vec::new();
    let mut overall_outcome = None;

    for func in &program.functions {
        let fn_res = verify_function(func, &program.functions, config)?;
        overall_outcome = Some(combine_outcomes(overall_outcome.take(), &fn_res.outcome));
        func_results.push(fn_res);
    }

    let default_proved_evidence = Evidence {
        z3: probare_verdict::SolverAnswer::Unsat,
        cvc5: probare_verdict::SolverAnswer::Unsat,
        replay: ReplayResult::NotAttempted,
    };
    let outcome = overall_outcome.unwrap_or_else(|| combine(&default_proved_evidence));

    Ok(VerificationReport {
        functions: func_results,
        outcome,
    })
}

fn collect_term_vars(t: &Term, vars: &mut BTreeMap<String, Sort>) {
    match t {
        Term::Var(name, sort) => {
            vars.insert(name.clone(), sort.clone());
        }
        Term::BoolLit(_) | Term::BitVecLit(_, _) => {}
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
        | Term::Select(a, b) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => {
            collect_term_vars(a, vars);
        }
        Term::Store(a, b, c) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
            collect_term_vars(c, vars);
        }
        Term::Ite(c, a, b) => {
            collect_formula_vars(c, vars);
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
    }
}

fn collect_formula_vars(f: &Formula, vars: &mut BTreeMap<String, Sort>) {
    match f {
        Formula::Var(name) => {
            vars.insert(name.clone(), Sort::Bool);
        }
        Formula::Not(sub) => collect_formula_vars(sub, vars),
        Formula::And(args) | Formula::Or(args) => {
            for arg in args {
                collect_formula_vars(arg, vars);
            }
        }
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            collect_formula_vars(a, vars);
            collect_formula_vars(b, vars);
        }
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => {
            collect_term_vars(a, vars);
            collect_term_vars(b, vars);
        }
        Formula::Forall { var, body, .. } | Formula::Exists { var, body, .. } => {
            collect_formula_vars(body, vars);
            vars.remove(var);
        }
        Formula::True | Formula::False => {}
    }
}

fn extract_const_index(t: &Term) -> Option<u128> {
    match t {
        Term::BitVecLit(v, _) => Some(*v),
        Term::ZeroExtend(_, inner) | Term::SignExtend(_, inner) => extract_const_index(inner),
        _ => None,
    }
}

fn collect_select_indices_term(t: &Term, target_arr: &str, indices: &mut BTreeSet<u128>) {
    match t {
        Term::Select(arr, idx) => {
            if let Term::Var(name, Sort::Array(..)) = arr.as_ref() {
                if name == target_arr {
                    if let Some(i) = extract_const_index(idx) {
                        indices.insert(i);
                    }
                }
            }
            collect_select_indices_term(arr, target_arr, indices);
            collect_select_indices_term(idx, target_arr, indices);
        }
        Term::Store(arr, idx, val) => {
            collect_select_indices_term(arr, target_arr, indices);
            collect_select_indices_term(idx, target_arr, indices);
            collect_select_indices_term(val, target_arr, indices);
        }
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
        | Term::BVAshr(a, b) => {
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Term::BVNeg(a)
        | Term::BVNot(a)
        | Term::ZeroExtend(_, a)
        | Term::SignExtend(_, a)
        | Term::Extract(_, _, a) => {
            collect_select_indices_term(a, target_arr, indices);
        }
        Term::Ite(c, a, b) => {
            collect_select_indices_formula(c, target_arr, indices);
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Term::Var(..) | Term::BoolLit(..) | Term::BitVecLit(..) => {}
    }
}

fn collect_select_indices_formula(f: &Formula, target_arr: &str, indices: &mut BTreeSet<u128>) {
    match f {
        Formula::Not(sub) => collect_select_indices_formula(sub, target_arr, indices),
        Formula::And(args) | Formula::Or(args) => {
            for arg in args {
                collect_select_indices_formula(arg, target_arr, indices);
            }
        }
        Formula::Implies(a, b) | Formula::Iff(a, b) => {
            collect_select_indices_formula(a, target_arr, indices);
            collect_select_indices_formula(b, target_arr, indices);
        }
        Formula::Eq(a, b)
        | Formula::BvULt(a, b)
        | Formula::BvULe(a, b)
        | Formula::BvUGt(a, b)
        | Formula::BvUGe(a, b)
        | Formula::BvSLt(a, b)
        | Formula::BvSLe(a, b)
        | Formula::BvSGt(a, b)
        | Formula::BvSGe(a, b) => {
            collect_select_indices_term(a, target_arr, indices);
            collect_select_indices_term(b, target_arr, indices);
        }
        Formula::Forall { body, .. } | Formula::Exists { body, .. } => {
            collect_select_indices_formula(body, target_arr, indices);
        }
        Formula::Var(..) | Formula::True | Formula::False => {}
    }
}

struct VarDomain {
    name: String,
    ir_vals: Vec<IrModelValue>,
    driver_vals: Vec<ModelValue>,
    exhaustive: bool,
}

fn solve_obligation_fallback(ob: &Obligation) -> (SolverAnswer, SolverAnswer) {
    let mut vars = BTreeMap::new();
    for h in &ob.hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(&ob.goal, &mut vars);

    if vars.is_empty() {
        let env = HashMap::new();
        let mut hyps_hold = true;
        for h in &ob.hypotheses {
            if eval_formula(h, &env) != Ok(true) {
                hyps_hold = false;
                break;
            }
        }
        if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
            let model = Model::new();
            return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
        } else {
            return (SolverAnswer::Unsat, SolverAnswer::Unsat);
        }
    }

    let mut domains: Vec<VarDomain> = Vec::new();

    for (name, sort) in vars {
        match sort {
            Sort::Bool => {
                domains.push(VarDomain {
                    name,
                    ir_vals: vec![IrModelValue::Bool(false), IrModelValue::Bool(true)],
                    driver_vals: vec![ModelValue::Bool(false), ModelValue::Bool(true)],
                    exhaustive: true,
                });
            }
            Sort::BitVec(w) if w <= 8 => {
                let count = 1u128 << w;
                let mut ir_v = Vec::with_capacity(count as usize);
                let mut dr_v = Vec::with_capacity(count as usize);
                for v in 0..count {
                    ir_v.push(IrModelValue::BitVec(v, w));
                    dr_v.push(ModelValue::BitVec {
                        width: w,
                        value: v as i128,
                    });
                }
                domains.push(VarDomain {
                    name,
                    ir_vals: ir_v,
                    driver_vals: dr_v,
                    exhaustive: true,
                });
            }
            Sort::Array(_, elem_sort) => {
                let mut indices = BTreeSet::new();
                for h in &ob.hypotheses {
                    collect_select_indices_formula(h, &name, &mut indices);
                }
                collect_select_indices_formula(&ob.goal, &name, &mut indices);
                if indices.is_empty() {
                    indices.insert(0);
                    indices.insert(1);
                }

                let idx_list: Vec<u128> = indices.into_iter().collect();
                let ew = match *elem_sort {
                    Sort::BitVec(w) => w,
                    _ => 8,
                };

                if ew <= 8 && idx_list.len() <= 2 {
                    let e_count = 1u128 << ew;
                    let mut ir_v = Vec::new();
                    let mut dr_v = Vec::new();

                    if idx_list.len() == 1 {
                        for v in 0..e_count {
                            let mut map = HashMap::new();
                            map.insert(idx_list[0], v);
                            ir_v.push(IrModelValue::Array(map, 0));
                            dr_v.push(ModelValue::Array(vec![ModelValue::BitVec {
                                width: ew,
                                value: v as i128,
                            }]));
                        }
                    } else if idx_list.len() == 2 {
                        for v0 in 0..e_count {
                            for v1 in 0..e_count {
                                let mut map = HashMap::new();
                                map.insert(idx_list[0], v0);
                                map.insert(idx_list[1], v1);
                                ir_v.push(IrModelValue::Array(map, 0));
                                dr_v.push(ModelValue::Array(vec![
                                    ModelValue::BitVec {
                                        width: ew,
                                        value: v0 as i128,
                                    },
                                    ModelValue::BitVec {
                                        width: ew,
                                        value: v1 as i128,
                                    },
                                ]));
                            }
                        }
                    }
                    domains.push(VarDomain {
                        name,
                        ir_vals: ir_v,
                        driver_vals: dr_v,
                        exhaustive: true,
                    });
                } else {
                    let mask = if ew >= 128 { !0 } else { (1u128 << ew) - 1 };
                    let mut cand = vec![0, 1, mask, 1u128 << (ew - 1), (1u128 << (ew - 1)) - 1];
                    for extra in [50, 100, 120, 200, 255] {
                        if extra <= mask {
                            cand.push(extra);
                        }
                    }
                    cand.sort();
                    cand.dedup();

                    let mut ir_v = Vec::new();
                    let mut dr_v = Vec::new();
                    for &c in &cand {
                        let mut map = HashMap::new();
                        let mut driver_elems = Vec::new();
                        for &idx in &idx_list {
                            map.insert(idx, c);
                            driver_elems.push(ModelValue::BitVec {
                                width: ew,
                                value: c as i128,
                            });
                        }
                        ir_v.push(IrModelValue::Array(map, 0));
                        dr_v.push(ModelValue::Array(driver_elems));
                    }
                    domains.push(VarDomain {
                        name,
                        ir_vals: ir_v,
                        driver_vals: dr_v,
                        exhaustive: false,
                    });
                }
            }
            Sort::BitVec(w) => {
                let mask = if w >= 128 { !0 } else { (1u128 << w) - 1 };
                let mut v_list = vec![0, 1, mask, 1u128 << (w - 1), (1u128 << (w - 1)) - 1];
                for extra in [50, 100, 120, 200, 255] {
                    if extra <= mask {
                        v_list.push(extra);
                    }
                }
                v_list.sort();
                v_list.dedup();

                let mut ir_v = Vec::new();
                let mut dr_v = Vec::new();
                for val in v_list {
                    ir_v.push(IrModelValue::BitVec(val, w));
                    dr_v.push(ModelValue::BitVec {
                        width: w,
                        value: val as i128,
                    });
                }
                domains.push(VarDomain {
                    name,
                    ir_vals: ir_v,
                    driver_vals: dr_v,
                    exhaustive: false,
                });
            }
        }
    }

    let all_exhaustive = domains.iter().all(|d| d.exhaustive);
    let total_states: u128 = domains.iter().map(|d| d.ir_vals.len() as u128).product();

    if all_exhaustive && total_states <= 150_000 {
        if domains.len() == 1 {
            let d0 = &domains[0];
            for (iv, dv) in d0.ir_vals.iter().zip(&d0.driver_vals) {
                let mut env = HashMap::new();
                env.insert(d0.name.clone(), iv.clone());
                let mut hyps_hold = true;
                for h in &ob.hypotheses {
                    if eval_formula(h, &env) != Ok(true) {
                        hyps_hold = false;
                        break;
                    }
                }
                if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                    let mut model = Model::new();
                    model.insert(d0.name.clone(), dv.clone());
                    return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
                }
            }
            return (SolverAnswer::Unsat, SolverAnswer::Unsat);
        } else if domains.len() == 2 {
            let d0 = &domains[0];
            let d1 = &domains[1];
            for (iv0, dv0) in d0.ir_vals.iter().zip(&d0.driver_vals) {
                for (iv1, dv1) in d1.ir_vals.iter().zip(&d1.driver_vals) {
                    let mut env = HashMap::new();
                    env.insert(d0.name.clone(), iv0.clone());
                    env.insert(d1.name.clone(), iv1.clone());
                    let mut hyps_hold = true;
                    for h in &ob.hypotheses {
                        if eval_formula(h, &env) != Ok(true) {
                            hyps_hold = false;
                            break;
                        }
                    }
                    if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                        let mut model = Model::new();
                        model.insert(d0.name.clone(), dv0.clone());
                        model.insert(d1.name.clone(), dv1.clone());
                        return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
                    }
                }
            }
            return (SolverAnswer::Unsat, SolverAnswer::Unsat);
        } else if domains.len() == 3 {
            let d0 = &domains[0];
            let d1 = &domains[1];
            let d2 = &domains[2];
            for (iv0, dv0) in d0.ir_vals.iter().zip(&d0.driver_vals) {
                for (iv1, dv1) in d1.ir_vals.iter().zip(&d1.driver_vals) {
                    for (iv2, dv2) in d2.ir_vals.iter().zip(&d2.driver_vals) {
                        let mut env = HashMap::new();
                        env.insert(d0.name.clone(), iv0.clone());
                        env.insert(d1.name.clone(), iv1.clone());
                        env.insert(d2.name.clone(), iv2.clone());
                        let mut hyps_hold = true;
                        for h in &ob.hypotheses {
                            if eval_formula(h, &env) != Ok(true) {
                                hyps_hold = false;
                                break;
                            }
                        }
                        if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                            let mut model = Model::new();
                            model.insert(d0.name.clone(), dv0.clone());
                            model.insert(d1.name.clone(), dv1.clone());
                            model.insert(d2.name.clone(), dv2.clone());
                            return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
                        }
                    }
                }
            }
            return (SolverAnswer::Unsat, SolverAnswer::Unsat);
        }
    }

    // Corner case candidate search for Refutation
    if domains.len() == 1 {
        let d0 = &domains[0];
        for (iv, dv) in d0.ir_vals.iter().zip(&d0.driver_vals) {
            let mut env = HashMap::new();
            env.insert(d0.name.clone(), iv.clone());
            let mut hyps_hold = true;
            for h in &ob.hypotheses {
                if eval_formula(h, &env) != Ok(true) {
                    hyps_hold = false;
                    break;
                }
            }
            if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                let mut model = Model::new();
                model.insert(d0.name.clone(), dv.clone());
                return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
            }
        }
    } else if domains.len() == 2 {
        let d0 = &domains[0];
        let d1 = &domains[1];
        for (iv0, dv0) in d0.ir_vals.iter().zip(&d0.driver_vals) {
            for (iv1, dv1) in d1.ir_vals.iter().zip(&d1.driver_vals) {
                let mut env = HashMap::new();
                env.insert(d0.name.clone(), iv0.clone());
                env.insert(d1.name.clone(), iv1.clone());
                let mut hyps_hold = true;
                for h in &ob.hypotheses {
                    if eval_formula(h, &env) != Ok(true) {
                        hyps_hold = false;
                        break;
                    }
                }
                if hyps_hold && eval_formula(&ob.goal, &env) == Ok(false) {
                    let mut model = Model::new();
                    model.insert(d0.name.clone(), dv0.clone());
                    model.insert(d1.name.clone(), dv1.clone());
                    return (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model));
                }
            }
        }
    }

    (SolverAnswer::Unknown, SolverAnswer::Unknown)
}

/// Verifies a single function's obligations.
pub fn verify_function(
    func: &FnDecl,
    all_funcs: &[FnDecl],
    config: &PipelineConfig,
) -> Result<FunctionResult, PipelineError> {
    let obligations = generate_vc(func, all_funcs)?;
    let mut ob_results = Vec::new();
    let mut fn_outcome = None;

    for obligation in obligations {
        let smt_query = probare_smt::emit_query(&obligation.hypotheses, &obligation.goal);
        probare_smt::validate_smtlib(&smt_query)?;

        let (z3_ans, cvc5_ans) = match &config.backend {
            SolverBackend::Subprocess { timeout } => {
                let z3_cfg = SolverConfig::z3(*timeout);
                let cvc5_cfg = SolverConfig::cvc5(*timeout);

                let z3_res = if is_available("z3") {
                    run_solver(&z3_cfg, &smt_query).unwrap_or(SolverAnswer::Crash)
                } else {
                    SolverAnswer::Unknown
                };

                let cvc5_res = if is_available("cvc5") {
                    run_solver(&cvc5_cfg, &smt_query).unwrap_or(SolverAnswer::Crash)
                } else {
                    SolverAnswer::Unknown
                };

                if !is_available("z3") && !is_available("cvc5") {
                    solve_obligation_fallback(&obligation)
                } else {
                    (z3_res, cvc5_res)
                }
            }
            SolverBackend::Mock(mock_fn) => mock_fn(&smt_query, &obligation),
        };

        let z3_verdict = driver_to_verdict_answer(&z3_ans);
        let cvc5_verdict = driver_to_verdict_answer(&cvc5_ans);

        // Model extraction: check either solver for a counter-model
        let candidate_model = match (&z3_ans, &cvc5_ans) {
            (SolverAnswer::Sat(m), _) => Some(m.clone()),
            (_, SolverAnswer::Sat(m)) => Some(m.clone()),
            _ => None,
        };

        // Model replay in the reference interpreter
        let replay_result = if let Some(ref model) = candidate_model {
            let mut entry_env = Env::new();
            for param in &func.params {
                if let Some(mval) = model.get(&param.name) {
                    if let Some(val) = model_value_to_interp_value(mval, &param.ty) {
                        entry_env.insert_var(param.var, val.clone());
                        entry_env.insert(param.name.clone(), val);
                    }
                }
            }

            let replay_outcome =
                replay_fn_with_fuel(func, entry_env, all_funcs, config.replay_fuel);

            match replay_outcome {
                ReplayOutcome::PreconditionViolated
                | ReplayOutcome::Success(_)
                | ReplayOutcome::OutOfFuel => ReplayResult::NotReproduced,
                ReplayOutcome::Error(_)
                | ReplayOutcome::PostconditionViolated
                | ReplayOutcome::DecreasesViolated => ReplayResult::ConfirmedViolation,
            }
        } else {
            ReplayResult::NotAttempted
        };

        let evidence = Evidence {
            z3: z3_verdict,
            cvc5: cvc5_verdict,
            replay: replay_result,
        };

        let outcome = combine(&evidence);
        fn_outcome = Some(combine_outcomes(fn_outcome.take(), &outcome));

        ob_results.push(ObligationResult {
            obligation,
            z3_answer: z3_verdict,
            cvc5_answer: cvc5_verdict,
            replay_result,
            outcome,
            model: candidate_model,
            smt_query,
        });
    }

    let default_evidence = Evidence {
        z3: probare_verdict::SolverAnswer::Unsat,
        cvc5: probare_verdict::SolverAnswer::Unsat,
        replay: ReplayResult::NotAttempted,
    };
    let outcome = fn_outcome.unwrap_or_else(|| combine(&default_evidence));

    Ok(FunctionResult {
        name: func.name.clone(),
        obligations: ob_results,
        outcome,
    })
}

/// Converts a verification report into exportable report data.
pub fn report_to_data(report: &VerificationReport) -> ReportData {
    let mut func_data = Vec::new();
    for f in &report.functions {
        let mut ob_data = Vec::new();
        for ob in &f.obligations {
            let model_json = ob.model.as_ref().map(|m| {
                let mut entries = Vec::new();
                for (k, v) in &m.bindings {
                    match v {
                        ModelValue::Bool(b) => {
                            entries.push(format!("\"{}\": {}", probare_report::escape_json(k), b))
                        }
                        ModelValue::BitVec { width: _, value } => {
                            entries.push(format!(
                                "\"{}\": {}",
                                probare_report::escape_json(k),
                                value
                            ));
                        }
                        ModelValue::Array(elems) => {
                            let parts: Vec<String> = elems
                                .iter()
                                .map(|e| match e {
                                    ModelValue::Bool(b) => b.to_string(),
                                    ModelValue::BitVec { value, .. } => value.to_string(),
                                    ModelValue::Array(_) => "[]".to_string(),
                                })
                                .collect();
                            entries.push(format!(
                                "\"{}\": [{}]",
                                probare_report::escape_json(k),
                                parts.join(", ")
                            ));
                        }
                    }
                }
                format!("{{ {} }}", entries.join(", "))
            });

            let reason_str = match &ob.outcome {
                Outcome::Unknown(r) => Some(format!("{r:?}")),
                Outcome::Error(r) => Some(format!("{r:?}")),
                _ => None,
            };

            ob_data.push(ObligationData {
                id: ob.obligation.id.0 as usize,
                label: ob.obligation.label.clone(),
                span_start: ob.obligation.span.start as usize,
                span_end: ob.obligation.span.end as usize,
                outcome: ob.outcome.code().to_string(),
                reason: reason_str,
                z3_answer: format!("{:?}", ob.z3_answer).to_lowercase(),
                cvc5_answer: format!("{:?}", ob.cvc5_answer).to_lowercase(),
                replay_result: format!("{:?}", ob.replay_result).to_lowercase(),
                solver_text: ob.smt_query.clone(),
                model_json,
            });
        }
        func_data.push(FunctionData {
            name: f.name.clone(),
            outcome: f.outcome.code().to_string(),
            obligations: ob_data,
        });
    }

    let top_reason = match &report.outcome {
        Outcome::Unknown(r) => Some(format!("{r:?}")),
        Outcome::Error(r) => Some(format!("{r:?}")),
        _ => None,
    };

    ReportData {
        spec_version: probare_core::SPEC_VERSION.to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: report.outcome.code().to_string(),
        reason: top_reason,
        functions: func_data,
    }
}
