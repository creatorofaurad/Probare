//! Live Phase 1 end-to-end integration tests exercising all 5 pinned Pantheon solvers,
//! Craig interpolation on OpenSMT, CHC/HORN on Z3 Spacer, and the 32-row `combine_pantheon` table.

use std::collections::BTreeMap;
use std::time::Duration;

use probare_core::{PantheonReplayOutcome, PantheonReplayOutcomes, PantheonVerdict};
use probare_driver::{
    run_interpolator, run_pantheon, run_solver, verify_pinned_solver, InterpolationAnswer,
    PantheonRunnerConfig, SolverAnswer, SolverConfig, PINNED_PANTHEON_LOCAL,
};
use probare_ir::{Formula, Sort, Term};
use probare_smt::{
    emit_chc_query, emit_lia_interpolation_query, try_emit_pantheon_bundle, ChcDialect, ChcHead,
    ChcPredApp, ChcRule, ChcSystem, InterpolatorDialect, LiaExpr, LiaFormula, PantheonEmitOptions,
    SolverDialect,
};
use probare_verdict::{combine_pantheon_with_trace, PantheonDecisionRow};

#[test]
fn test_live_5_solver_pin_verification() {
    let cfg = PantheonRunnerConfig::local_default(Duration::from_secs(10));
    for (idx, (solver_cfg, pin)) in cfg
        .solvers
        .iter()
        .zip(PINNED_PANTHEON_LOCAL.iter())
        .enumerate()
    {
        let status = verify_pinned_solver(&solver_cfg.binary_path, pin);
        assert!(
            status.is_approved(),
            "Pantheon slot {idx} ({}) failed pin verification: {status:?}",
            pin.solver_name
        );
    }
}

#[test]
fn test_live_5_solver_pantheon_unanimous_proved_and_deterministic() {
    let x = Term::var("x", Sort::bitvec(16));
    let y = Term::var("y", Sort::bitvec(16));
    // Prove commutativity of 16-bit addition: x + y == y + x
    let goal = Formula::eq(
        Term::BVAdd(Box::new(x.clone()), Box::new(y.clone())),
        Term::BVAdd(Box::new(y), Box::new(x)),
    );

    let opts = PantheonEmitOptions::default();
    let results = try_emit_pantheon_bundle(&SolverDialect::PANTHEON_LOCAL, &[], &goal, &opts);
    let scripts: [String; 5] = [
        match &results[0] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 0 emit failed: {e}"),
        },
        match &results[1] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 1 emit failed: {e}"),
        },
        match &results[2] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 2 emit failed: {e}"),
        },
        match &results[3] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 3 emit failed: {e}"),
        },
        match &results[4] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 4 emit failed: {e}"),
        },
    ];

    let runner_cfg = PantheonRunnerConfig::local_default(Duration::from_secs(15));
    let report1 = run_pantheon(&runner_cfg, &scripts);
    let report2 = run_pantheon(&runner_cfg, &scripts);

    assert_eq!(
        report1.core_results, report2.core_results,
        "Pantheon results must be deterministic across consecutive runs"
    );

    let decision = combine_pantheon_with_trace(
        &report1.core_results,
        &PantheonReplayOutcomes::none_attempted(),
    );
    assert_eq!(
        decision.row,
        PantheonDecisionRow::Row06UnanimousUnsatProved,
        "expected unanimous 5/5 PROVED, got answers={:?}",
        report1.answers
    );
    assert!(decision.outcome.is_proved());
    assert_eq!(decision.verdict, PantheonVerdict::Proved);
    assert_eq!(decision.verdict.exit_code(), 0);
}

#[test]
fn test_live_5_solver_pantheon_refuted_on_falsifiable_property() {
    let x = Term::var("x", Sort::bitvec(8));
    // False property: x + 1 >u x (counterexample: x = 255 wraps to 0)
    let goal = Formula::BvUGt(
        Box::new(Term::BVAdd(
            Box::new(x.clone()),
            Box::new(Term::bv_lit(1, 8)),
        )),
        Box::new(x),
    );
    let opts = PantheonEmitOptions::default();
    let results = try_emit_pantheon_bundle(&SolverDialect::PANTHEON_LOCAL, &[], &goal, &opts);
    let scripts: [String; 5] = [
        match &results[0] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 0 emit failed: {e}"),
        },
        match &results[1] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 1 emit failed: {e}"),
        },
        match &results[2] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 2 emit failed: {e}"),
        },
        match &results[3] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 3 emit failed: {e}"),
        },
        match &results[4] {
            Ok(s) => s.clone(),
            Err(e) => panic!("slot 4 emit failed: {e}"),
        },
    ];

    let runner_cfg = PantheonRunnerConfig::local_default(Duration::from_secs(15));
    let report = run_pantheon(&runner_cfg, &scripts);

    // Confirm all 5 solvers report SAT on the wraparound bug.
    assert_eq!(
        report
            .answers
            .iter()
            .filter(|a| matches!(a, SolverAnswer::Sat(_)))
            .count(),
        5,
        "expected 5/5 SAT on 8-bit wraparound bug, got {:?}",
        report.answers
    );

    // With concrete replay confirmation, Row 7 -> Refuted (exit 10).
    let replays = PantheonReplayOutcomes::new([PantheonReplayOutcome::Confirmed; 5]);
    let decision = combine_pantheon_with_trace(&report.core_results, &replays);
    assert_eq!(
        decision.row,
        PantheonDecisionRow::Row07UnanimousSatConfirmed
    );
    assert_eq!(decision.verdict.exit_code(), 10);
}

#[test]
fn test_live_opensmt_craig_interpolation() {
    let a = LiaFormula::Gt(LiaExpr::Var("x".to_string()), LiaExpr::IntLit(5));
    let b = LiaFormula::Lt(LiaExpr::Var("x".to_string()), LiaExpr::IntLit(3));
    let script =
        match emit_lia_interpolation_query(InterpolatorDialect::OpenSmt, &[("A", a), ("B", b)]) {
            Ok(s) => s,
            Err(e) => panic!("interpolation emit failed: {e}"),
        };

    let cfg = SolverConfig::opensmt(Duration::from_secs(10));
    let ans = match run_interpolator(&cfg, &script) {
        Ok(a) => a,
        Err(e) => panic!("run_interpolator failed: {e}"),
    };
    match ans {
        InterpolationAnswer::UnsatWithInterpolant(interp) => {
            assert!(
                interp.contains('x'),
                "expected interpolant over shared variable `x`, got: {interp}"
            );
        }
        other => panic!("expected UnsatWithInterpolant from OpenSMT, got {other:?}"),
    }
}

#[test]
fn test_live_z3_spacer_chc_horn_query() {
    let mut sys = ChcSystem::new();
    sys.declare_predicate("Inv", vec![Sort::bitvec(8)]);

    let i = Term::var("i", Sort::bitvec(8));
    let i_next = Term::var("i_next", Sort::bitvec(8));

    let mut v1 = BTreeMap::new();
    v1.insert("i".to_string(), Sort::bitvec(8));
    sys.add_rule(ChcRule {
        label: Some("init".to_string()),
        vars: v1,
        body_preds: vec![],
        constraint: Formula::eq(i.clone(), Term::bv_lit(0, 8)),
        head: ChcHead::Predicate(ChcPredApp {
            predicate: "Inv".to_string(),
            args: vec![i.clone()],
        }),
    });

    let mut v2 = BTreeMap::new();
    v2.insert("i".to_string(), Sort::bitvec(8));
    v2.insert("i_next".to_string(), Sort::bitvec(8));
    sys.add_rule(ChcRule {
        label: Some("step".to_string()),
        vars: v2,
        body_preds: vec![ChcPredApp {
            predicate: "Inv".to_string(),
            args: vec![i.clone()],
        }],
        constraint: Formula::and(vec![
            Formula::BvULt(Box::new(i.clone()), Box::new(Term::bv_lit(10, 8))),
            Formula::eq(
                i_next.clone(),
                Term::BVAdd(Box::new(i.clone()), Box::new(Term::bv_lit(1, 8))),
            ),
        ]),
        head: ChcHead::Predicate(ChcPredApp {
            predicate: "Inv".to_string(),
            args: vec![i_next],
        }),
    });

    let mut v3 = BTreeMap::new();
    v3.insert("i".to_string(), Sort::bitvec(8));
    sys.add_rule(ChcRule {
        label: Some("query".to_string()),
        vars: v3,
        body_preds: vec![ChcPredApp {
            predicate: "Inv".to_string(),
            args: vec![i.clone()],
        }],
        constraint: Formula::BvUGt(Box::new(i), Box::new(Term::bv_lit(10, 8))),
        head: ChcHead::Query,
    });

    let script = match emit_chc_query(&sys, ChcDialect::Z3Spacer, false) {
        Ok(s) => s,
        Err(e) => panic!("CHC emit failed: {e}"),
    };
    let z3_cfg = SolverConfig::z3(Duration::from_secs(15));
    let ans = match run_solver(&z3_cfg, &script) {
        Ok(a) => a,
        Err(e) => panic!("Z3 Spacer run failed: {e}"),
    };
    // Note: in CHC (HORN), `sat` means an inductive invariant exists (property is SAFE).
    assert!(
        matches!(ans, SolverAnswer::Sat(_)),
        "expected Z3 Spacer to synthesize inductive invariant (sat), got {ans:?}"
    );
}
