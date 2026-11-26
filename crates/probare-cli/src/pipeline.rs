//! End-to-end formal verification pipeline (spec section 6).

use std::sync::Arc;
use std::time::Duration;

use probare_core::{ReplayResult as CoreReplayResult, RuntimeError};
use probare_driver::{is_available, run_solver, Model, ModelValue, SolverAnswer, SolverConfig};
use probare_interp::{replay_fn_with_fuel, Env, ReplayOutcome, Value, DEFAULT_REPLAY_FUEL};
use probare_ir::Formula;
use probare_report::{FunctionData, ObligationData, ReportData, REPORT_SCHEMA_VERSION};
use probare_sema::{FnDecl, Program, Type};
use probare_vcgen::{compute_pre_f, generate_vc, Obligation, ObligationId};
use probare_verdict::{aggregate, combine_dual_solver, Outcome, ReplayResult};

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
    /// Assumption target or validation error.
    Assumption(probare_assume::AssumptionError),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax(e) => write!(f, "syntax error: {e:?}"),
            Self::Sema(e) => write!(f, "semantic error: {e}"),
            Self::Vc(e) => write!(f, "vcgen error: {e}"),
            Self::Smt(e) => write!(f, "smt error: {e}"),
            Self::Assumption(e) => write!(f, "assumption error: {e}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<probare_assume::AssumptionError> for PipelineError {
    fn from(e: probare_assume::AssumptionError) -> Self {
        Self::Assumption(e)
    }
}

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

/// Classify the runtime trap produced by a model replay.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrapKind {
    /// Overflow / DivZero / ShiftRange: arithmetic safety.
    Arithmetic,
    /// Array index out of bounds.
    IndexBounds,
    /// Callee precondition failure.
    Precondition,
    /// Postcondition (ensures) failure.
    Postcondition,
    /// Loop invariant failure.
    Invariant,
    /// Loop decreases violation.
    Decreases,
    /// User assert failure.
    Assert,
    /// Interpreter-internal failure: never confirms any obligation.
    Internal,
    /// No trap (success, out of fuel, or entry precondition violated).
    None,
}

fn trap_kind(outcome: &ReplayOutcome) -> TrapKind {
    use ReplayOutcome::*;
    match outcome {
        Error(RuntimeError::Overflow)
        | Error(RuntimeError::DivZero)
        | Error(RuntimeError::ShiftRange) => TrapKind::Arithmetic,
        Error(RuntimeError::OutOfBounds) => TrapKind::IndexBounds,
        Error(RuntimeError::PreconditionFailed) => TrapKind::Precondition,
        Error(RuntimeError::InvariantFailed) => TrapKind::Invariant,
        Error(RuntimeError::AssertFail) => TrapKind::Assert,
        Error(RuntimeError::Internal(_)) => TrapKind::Internal,
        // Any future/unknown error kind is never treated as a confirmation.
        Error(_) => TrapKind::Internal,
        PostconditionViolated => TrapKind::Postcondition,
        DecreasesViolated => TrapKind::Decreases,
        // Entry-state requires violated: the model is not a valid counterexample.
        PreconditionViolated | Success(_) | OutOfFuel => TrapKind::None,
    }
}

/// Does this replay outcome confirm the obligation with the given label?
/// Kind-matched confirmation: only a trap of the matching kind confirms.
fn replay_confirms(label: &str, outcome: &ReplayOutcome) -> bool {
    let t = trap_kind(outcome);
    match label {
        "call:pre" => t == TrapKind::Precondition,
        "ensures:post" => t == TrapKind::Postcondition,
        "loop:inv_entry" => t == TrapKind::Invariant,
        "loop:preserve_and_decrease" => t == TrapKind::Invariant || t == TrapKind::Decreases,
        "loop:dec_nonneg" => t == TrapKind::Decreases,
        "assert:cond" => t == TrapKind::Assert,
        // Array store index bounds.
        "assign:index_bounds" => t == TrapKind::IndexBounds,
        // All remaining labels are safety obligations: arithmetic safety, plus
        // index bounds folded into `safe_expr` for array reads.
        _ => t == TrapKind::Arithmetic || t == TrapKind::IndexBounds,
    }
}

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

/// Creates a zero/default value for a given type.
pub fn default_value_for_type(ty: &Type) -> Value {
    match ty {
        Type::Bool => Value::Bool(false),
        Type::Int(ity) => Value::new_int(*ity, 0).unwrap_or(Value::Int(*ity, 0)),
        Type::Array(elem_ty, len) => {
            let elem = default_value_for_type(elem_ty);
            Value::Array(vec![elem; *len])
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
    /// Parameter names defaulted during replay because they were absent from the obligation's formula.
    pub replay_defaulted_params: Vec<String>,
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
    /// Whether preconditions were vacuous (unsatisfiable).
    pub vacuous: bool,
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
        SolverAnswer::Unknown | SolverAnswer::SkippedQueryBudget => {
            probare_verdict::SolverAnswer::Unknown
        }
        SolverAnswer::Timeout => probare_verdict::SolverAnswer::Timeout,
        SolverAnswer::Crash => probare_verdict::SolverAnswer::Crash,
        SolverAnswer::Malformed => probare_verdict::SolverAnswer::Malformed,
        SolverAnswer::Missing | SolverAnswer::UnapprovedVersion => {
            probare_verdict::SolverAnswer::Crash
        }
    }
}

/// Converts a model value from SMT output into an interpreter value.
pub fn model_value_to_interp_value(val: &ModelValue, ty: &Type) -> Option<Value> {
    match (val, ty) {
        (ModelValue::Bool(b), Type::Bool) => Some(Value::Bool(*b)),
        (ModelValue::BitVec { width, value }, Type::Int(ity)) => {
            let bit_width = ity.bits() as u32;
            if *width != bit_width {
                return None;
            }
            let mut v = *value;
            if ity.is_signed() && !probare_core::mutant!("M63", true, false) {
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
        (ModelValue::MapArray { default, stores }, Type::Array(elem_ty, len)) => {
            let mut interp_elems = Vec::with_capacity(*len);
            for i in 0..*len {
                let elem_model = stores.get(&(i as u128)).unwrap_or(default.as_ref());
                interp_elems.push(model_value_to_interp_value(elem_model, elem_ty)?);
            }
            Some(Value::Array(interp_elems))
        }
        _ => None,
    }
}

/// Converts a single environment [`probare_assume::Assumption`] on parameter `param_name`
/// of type `ty` into its Logic IR hypothesis formulas.
fn assumption_to_formulas(
    assumption: &probare_assume::Assumption,
    param_name: &str,
    ty: &Type,
) -> Vec<Formula> {
    use probare_ir::predicates::to_twos_complement;
    use probare_ir::{Sort, Term};

    let mut out = Vec::new();
    let Type::Int(ity) = ty else {
        return out;
    };
    let w = ity.bits() as u32;
    let var_term = Term::Var(param_name.to_string(), Sort::BitVec(w));

    if ity.is_signed() {
        let lo_i128 = -(1i128 << (w - 1));
        let hi_i128 = (1i128 << (w - 1)) - 1;
        if let Some(min_v) = assumption.min {
            let mv = min_v as i128;
            if mv > hi_i128 {
                out.push(Formula::False);
            } else if mv >= lo_i128 {
                out.push(Formula::BvSGe(
                    Box::new(var_term.clone()),
                    Box::new(Term::bv_lit(to_twos_complement(mv, w), w)),
                ));
            }
        }
        if let Some(max_v) = assumption.max {
            let mv = max_v as i128;
            if mv < lo_i128 {
                out.push(Formula::False);
            } else if mv <= hi_i128 {
                out.push(Formula::BvSLe(
                    Box::new(var_term),
                    Box::new(Term::bv_lit(to_twos_complement(mv, w), w)),
                ));
            }
        }
    } else {
        let hi_u128 = if w >= 128 {
            u128::MAX
        } else {
            (1u128 << w) - 1
        };
        if let Some(min_v) = assumption.min {
            if min_v > 0 {
                let mu = min_v as u128;
                if mu > hi_u128 {
                    out.push(Formula::False);
                } else {
                    out.push(Formula::BvUGe(
                        Box::new(var_term.clone()),
                        Box::new(Term::bv_lit(mu, w)),
                    ));
                }
            }
        }
        if let Some(max_v) = assumption.max {
            if max_v < 0 {
                out.push(Formula::False);
            } else {
                let mu = max_v as u128;
                if mu <= hi_u128 {
                    out.push(Formula::BvULe(
                        Box::new(var_term),
                        Box::new(Term::bv_lit(mu, w)),
                    ));
                }
            }
        }
    }
    out
}

/// Verifies a complete source string end-to-end without extra environment assumptions.
pub fn verify_source(
    source: &str,
    config: &PipelineConfig,
) -> Result<VerificationReport, PipelineError> {
    verify_source_with_assumptions(source, config, &[])
}

/// Verifies a complete source string end-to-end under active environment assumptions.
pub fn verify_source_with_assumptions(
    source: &str,
    config: &PipelineConfig,
    assumptions: &[probare_assume::Assumption],
) -> Result<VerificationReport, PipelineError> {
    let parsed = probare_syntax::parse(source)?;
    let typed_program = probare_sema::check_program(&parsed)?;
    verify_program_with_assumptions(&typed_program, config, assumptions)
}

/// Verifies a typed sema program end-to-end without extra environment assumptions.
pub fn verify_program(
    program: &Program,
    config: &PipelineConfig,
) -> Result<VerificationReport, PipelineError> {
    verify_program_with_assumptions(program, config, &[])
}

/// Verifies a typed sema program end-to-end under active environment assumptions.
pub fn verify_program_with_assumptions(
    program: &Program,
    config: &PipelineConfig,
    assumptions: &[probare_assume::Assumption],
) -> Result<VerificationReport, PipelineError> {
    for a in assumptions {
        if !program.functions.iter().any(|f| f.name == a.function) {
            return Err(PipelineError::Assumption(
                probare_assume::AssumptionError::UnknownTarget {
                    function: a.function.clone(),
                    param: a.param.clone(),
                },
            ));
        }
    }

    let mut func_results = Vec::new();
    let mut fn_outcomes = Vec::new();

    for func in &program.functions {
        let fn_res =
            verify_function_with_assumptions(func, &program.functions, config, assumptions)?;
        fn_outcomes.push(fn_res.outcome.clone());
        func_results.push(fn_res);
    }

    let outcome = aggregate(&fn_outcomes);

    Ok(VerificationReport {
        functions: func_results,
        outcome,
    })
}

/// Verifies a single function's obligations without extra environment assumptions.
pub fn verify_function(
    func: &FnDecl,
    all_funcs: &[FnDecl],
    config: &PipelineConfig,
) -> Result<FunctionResult, PipelineError> {
    verify_function_with_assumptions(func, all_funcs, config, &[])
}

/// Verifies a single function's obligations with environment assumptions conjoined into SMT queries.
pub fn verify_function_with_assumptions(
    func: &FnDecl,
    all_funcs: &[FnDecl],
    config: &PipelineConfig,
    assumptions: &[probare_assume::Assumption],
) -> Result<FunctionResult, PipelineError> {
    let mut obligations = generate_vc(func, all_funcs)?;
    let mut assumption_hyps: Vec<Formula> = Vec::new();
    for a in assumptions.iter().filter(|a| a.function == func.name) {
        let param = func
            .params
            .iter()
            .find(|p| p.name == a.param)
            .ok_or_else(|| {
                PipelineError::Assumption(probare_assume::AssumptionError::UnknownTarget {
                    function: a.function.clone(),
                    param: a.param.clone(),
                })
            })?;
        assumption_hyps.extend(assumption_to_formulas(a, &param.name, &param.ty));
    }

    if !assumption_hyps.is_empty() {
        for ob in &mut obligations {
            let mut combined = assumption_hyps.clone();
            combined.append(&mut ob.hypotheses);
            ob.hypotheses = combined;
        }
    }

    let mut pre_f = compute_pre_f(func);
    pre_f.extend(assumption_hyps.iter().cloned());
    let mut is_vacuous = pre_f.iter().any(|f| matches!(f, Formula::False));

    if !is_vacuous && !pre_f.is_empty() {
        let vac_query = probare_smt::emit_query(&pre_f, &Formula::False);
        if probare_smt::validate_smtlib(&vac_query).is_ok() {
            let (z3_vac, cvc5_vac) = match &config.backend {
                SolverBackend::Subprocess { timeout } => {
                    let z3_cfg = SolverConfig::z3(*timeout);
                    let cvc5_cfg = SolverConfig::cvc5(*timeout);

                    let z3_res = if is_available("z3") {
                        run_solver(&z3_cfg, &vac_query).unwrap_or(SolverAnswer::Crash)
                    } else {
                        SolverAnswer::Unknown
                    };

                    let cvc5_res = if is_available("cvc5") {
                        run_solver(&cvc5_cfg, &vac_query).unwrap_or(SolverAnswer::Crash)
                    } else {
                        SolverAnswer::Unknown
                    };

                    (z3_res, cvc5_res)
                }
                SolverBackend::Mock(mock_fn) => {
                    let vac_obligation = Obligation {
                        id: ObligationId(0),
                        label: "vacuity:pre".into(),
                        span: func.span,
                        hypotheses: pre_f.clone(),
                        goal: Formula::False,
                    };
                    mock_fn(&vac_query, &vac_obligation)
                }
            };

            if matches!(z3_vac, SolverAnswer::Unsat) || matches!(cvc5_vac, SolverAnswer::Unsat) {
                is_vacuous = true;
            }
        }
    }

    let mut ob_results = Vec::new();
    let mut ob_outcomes = Vec::new();

    for obligation in obligations {
        let phase1_query = probare_smt::emit_query(&obligation.hypotheses, &obligation.goal);
        probare_smt::validate_smtlib(&phase1_query)?;

        let (mut z3_ans, mut cvc5_ans) = match &config.backend {
            SolverBackend::Subprocess { timeout } => {
                let z3_cfg = SolverConfig::z3(*timeout);
                let cvc5_cfg = SolverConfig::cvc5(*timeout);

                let z3_res = if is_available("z3") {
                    run_solver(&z3_cfg, &phase1_query).unwrap_or(SolverAnswer::Crash)
                } else {
                    SolverAnswer::Missing
                };

                let cvc5_res = if is_available("cvc5") {
                    run_solver(&cvc5_cfg, &phase1_query).unwrap_or(SolverAnswer::Crash)
                } else {
                    SolverAnswer::Missing
                };

                (z3_res, cvc5_res)
            }
            SolverBackend::Mock(mock_fn) => mock_fn(&phase1_query, &obligation),
        };

        // Phase 2: If either solver answered Sat, run Phase 2 with (get-value ...) appended
        // to extract the counter-model.
        let mut final_smt_query = phase1_query.clone();
        if matches!(z3_ans, SolverAnswer::Sat(_)) || matches!(cvc5_ans, SolverAnswer::Sat(_)) {
            if let Some(get_val_cmd) =
                probare_smt::emit_get_value(&obligation.hypotheses, &obligation.goal)
            {
                let phase2_query = format!("{phase1_query}{get_val_cmd}");
                final_smt_query = phase2_query.clone();
                match &config.backend {
                    SolverBackend::Subprocess { timeout } => {
                        if matches!(z3_ans, SolverAnswer::Sat(_)) && is_available("z3") {
                            let z3_cfg = SolverConfig::z3(*timeout);
                            z3_ans =
                                run_solver(&z3_cfg, &phase2_query).unwrap_or(SolverAnswer::Crash);
                        }
                        if matches!(cvc5_ans, SolverAnswer::Sat(_)) && is_available("cvc5") {
                            let cvc5_cfg = SolverConfig::cvc5(*timeout);
                            cvc5_ans =
                                run_solver(&cvc5_cfg, &phase2_query).unwrap_or(SolverAnswer::Crash);
                        }
                    }
                    SolverBackend::Mock(_) => {}
                }
            }
        }

        let z3_verdict = driver_to_verdict_answer(&z3_ans);
        let cvc5_verdict = driver_to_verdict_answer(&cvc5_ans);

        let z3_core = z3_ans.to_core();
        let cvc5_core = cvc5_ans.to_core();

        let mut ob_free_vars = std::collections::HashSet::new();
        for h in &obligation.hypotheses {
            h.free_vars(&mut ob_free_vars);
        }
        obligation.goal.free_vars(&mut ob_free_vars);

        // Helper to replay a model in the interpreter
        let run_replay = |model: &Model| -> (ReplayResult, Vec<String>) {
            let mut entry_env = Env::new();
            let mut all_bound = true;
            let mut defaulted = Vec::new();

            for param in &func.params {
                if let Some(mval) = model.get(&param.name) {
                    // Present in model: must convert to valid interp value
                    if let Some(val) = model_value_to_interp_value(mval, &param.ty) {
                        entry_env.insert_var(param.var, val.clone());
                        entry_env.insert(param.name.clone(), val);
                    } else {
                        all_bound = false;
                        break;
                    }
                } else if !ob_free_vars.contains(&param.name) {
                    // Absent from model AND not in obligation formula: default to zero of its type
                    let default_val = default_value_for_type(&param.ty);
                    entry_env.insert_var(param.var, default_val.clone());
                    entry_env.insert(param.name.clone(), default_val);
                    defaulted.push(param.name.clone());
                } else {
                    // Absent from model AND IS in formula: do NOT default
                    all_bound = false;
                    break;
                }
            }

            defaulted.sort();

            if !all_bound {
                (ReplayResult::NotAttempted, Vec::new())
            } else {
                let replay_outcome =
                    replay_fn_with_fuel(func, entry_env, all_funcs, config.replay_fuel);

                let res = if replay_confirms(&obligation.label, &replay_outcome) {
                    ReplayResult::ConfirmedViolation
                } else {
                    ReplayResult::NotReproduced
                };
                (res, defaulted)
            }
        };

        // Replay z3 model if sat
        let (rep_z3_core, rep_z3_legacy, def_z3) = if let SolverAnswer::Sat(ref m) = z3_ans {
            let (res, defaulted) = run_replay(m);
            let core_res = match res {
                ReplayResult::ConfirmedViolation => CoreReplayResult::Confirmed,
                _ => CoreReplayResult::NotConfirmed,
            };
            (Some(core_res), res, defaulted)
        } else {
            (None, ReplayResult::NotAttempted, Vec::new())
        };

        // Replay cvc5 model if sat
        let (rep_cvc5_core, rep_cvc5_legacy, def_cvc5) = if let SolverAnswer::Sat(ref m) = cvc5_ans
        {
            let (res, defaulted) = run_replay(m);
            let core_res = match res {
                ReplayResult::ConfirmedViolation => CoreReplayResult::Confirmed,
                _ => CoreReplayResult::NotConfirmed,
            };
            (Some(core_res), res, defaulted)
        } else {
            (None, ReplayResult::NotAttempted, Vec::new())
        };

        let outcome = combine_dual_solver(&z3_core, &cvc5_core, rep_z3_core, rep_cvc5_core);
        ob_outcomes.push(outcome.clone());

        // Model extraction for report
        let candidate_model = match (&z3_ans, &cvc5_ans) {
            (SolverAnswer::Sat(m), _) => Some(m.clone()),
            (_, SolverAnswer::Sat(m)) => Some(m.clone()),
            _ => None,
        };

        let display_replay = match (rep_z3_legacy, rep_cvc5_legacy) {
            (ReplayResult::ConfirmedViolation, _) | (_, ReplayResult::ConfirmedViolation) => {
                ReplayResult::ConfirmedViolation
            }
            (ReplayResult::NotReproduced, _) | (_, ReplayResult::NotReproduced) => {
                ReplayResult::NotReproduced
            }
            _ => ReplayResult::NotAttempted,
        };

        let mut replay_defaulted_params = if rep_z3_legacy == ReplayResult::ConfirmedViolation {
            def_z3
        } else if rep_cvc5_legacy == ReplayResult::ConfirmedViolation {
            def_cvc5
        } else if !def_z3.is_empty() {
            def_z3
        } else {
            def_cvc5
        };
        replay_defaulted_params.sort();
        replay_defaulted_params.dedup();

        ob_results.push(ObligationResult {
            obligation,
            z3_answer: z3_verdict,
            cvc5_answer: cvc5_verdict,
            replay_result: display_replay,
            replay_defaulted_params,
            outcome,
            model: candidate_model,
            smt_query: final_smt_query,
        });
    }

    let outcome = aggregate(&ob_outcomes);

    Ok(FunctionResult {
        name: func.name.clone(),
        vacuous: is_vacuous,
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
                                    ModelValue::MapArray { .. } => "{}".to_string(),
                                })
                                .collect();
                            entries.push(format!(
                                "\"{}\": [{}]",
                                probare_report::escape_json(k),
                                parts.join(", ")
                            ));
                        }
                        ModelValue::MapArray { default, stores } => {
                            let mut parts = Vec::new();
                            for (idx, val) in stores {
                                match val {
                                    ModelValue::Bool(b) => parts.push(format!("\"{idx}\": {b}")),
                                    ModelValue::BitVec { value, .. } => {
                                        parts.push(format!("\"{idx}\": {value}"))
                                    }
                                    _ => parts.push(format!("\"{idx}\": null")),
                                }
                            }
                            let def_str = match default.as_ref() {
                                ModelValue::Bool(b) => b.to_string(),
                                ModelValue::BitVec { value, .. } => value.to_string(),
                                _ => "null".to_string(),
                            };
                            entries.push(format!(
                                "\"{}\": {{ \"default\": {}, \"stores\": {{ {} }} }}",
                                probare_report::escape_json(k),
                                def_str,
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
                Outcome::Unsupported { construct, .. } => Some(construct.clone()),
                _ => None,
            };

            let unsound_suspected = match &ob.outcome {
                Outcome::RefutedConfirmed {
                    solver_unsound_suspected,
                } => *solver_unsound_suspected,
                _ => false,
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
                solver_unsound_suspected: unsound_suspected,
                replay_defaulted_params: ob.replay_defaulted_params.clone(),
            });
        }
        func_data.push(FunctionData {
            name: f.name.clone(),
            outcome: f.outcome.code().to_string(),
            vacuous: f.vacuous,
            obligations: ob_data,
        });
    }

    let any_vacuous = report.functions.iter().any(|f| f.vacuous);

    let top_reason = match &report.outcome {
        Outcome::Unknown(r) => Some(format!("{r:?}")),
        Outcome::Error(r) => Some(format!("{r:?}")),
        Outcome::Unsupported { construct, .. } => Some(construct.clone()),
        _ => None,
    };

    let (z3_ver, z3_app) = probare_driver::get_solver_version_info(std::path::Path::new("z3"));
    let (cvc5_ver, cvc5_app) =
        probare_driver::get_solver_version_info(std::path::Path::new("cvc5"));

    let solvers = vec![
        probare_report::SolverReportInfo {
            name: "z3".to_string(),
            version: z3_ver,
            approved: z3_app,
        },
        probare_report::SolverReportInfo {
            name: "cvc5".to_string(),
            version: cvc5_ver,
            approved: cvc5_app,
        },
    ];

    ReportData {
        spec_version: probare_core::SPEC_VERSION.to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: report.outcome.code().to_string(),
        reason: top_reason,
        vacuous: any_vacuous,
        solvers,
        functions: func_data,
    }
}
