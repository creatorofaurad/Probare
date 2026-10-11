//! Integration tests for the Probare formal verification pipeline.

use std::sync::Arc;

use probare_cli::{verify_source, Model, ModelValue, PipelineConfig, SolverAnswer, SolverBackend};
use probare_verdict::{Outcome, UnknownReason};

mod support;

const CASE_001_ADD_GUARDED: &str = r#"
fn add_guarded(a: u8, b: u8) -> u8
    requires a <= 120;
    requires b <= 120;
    ensures result == a + b;
{
    return a + b;
}
"#;

const CASE_002_ADD_UNGUARDED: &str = r#"
fn add_unguarded(a: u8, b: u8) -> u8 {
    return a + b;
}
"#;

const CASE_003_ABS: &str = r#"
fn abs(x: i8) -> i8
    ensures result >= 0;
{
    if x < 0 {
        return -x;
    }
    return x;
}
"#;

fn require_ok<T, E: std::fmt::Debug>(res: Result<T, E>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected pipeline error: {e:?}"),
    }
}

#[test]
fn test_conformance_001_add_guarded_proves_with_unsat() {
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        (SolverAnswer::Unsat, SolverAnswer::Unsat)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_001_ADD_GUARDED, &config));
    assert!(
        report.outcome.is_proved(),
        "expected Proved for add_guarded with unsat solvers, got {:?}",
        report.outcome
    );
    assert_eq!(report.functions.len(), 1);
    assert!(report.functions[0].outcome.is_proved());
}

#[test]
fn test_conformance_002_add_unguarded_refutes_on_overflow_counterexample() {
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        model.insert(
            "a".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 200,
            },
        );
        model.insert(
            "b".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 100,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_002_ADD_UNGUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::Refuted,
        "expected Refuted for add_unguarded overflow counterexample, got {:?}",
        report.outcome
    );
}

#[test]
fn test_conformance_003_abs_refutes_on_i8_min_counterexample() {
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // In SMT-LIB 8-bit bit-vector, -128 is #x80 (128 unsigned)
        model.insert(
            "x".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 128,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_003_ABS, &config));
    assert_eq!(
        report.outcome,
        Outcome::Refuted,
        "expected Refuted for abs on x=-128, got {:?}",
        report.outcome
    );
}

#[test]
fn test_model_violating_precondition_yields_unknown_model_not_reproducible() {
    // Counterexample model provides a=200, b=200 for add_guarded, but requires demands a <= 120 && b <= 120
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        model.insert(
            "a".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 200,
            },
        );
        model.insert(
            "b".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 200,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_001_ADD_GUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::Unknown(UnknownReason::ModelNotReproducible),
        "expected Unknown(ModelNotReproducible) when model violates requires, got {:?}",
        report.outcome
    );
}

#[test]
fn test_solver_unknown_yields_unknown() {
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        (SolverAnswer::Unsat, SolverAnswer::Unknown)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_001_ADD_GUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::Unknown(UnknownReason::SolverUnknown),
        "expected Unknown(SolverUnknown) when one solver gives unknown, got {:?}",
        report.outcome
    );
}

#[test]
fn test_replay_out_of_fuel_yields_unknown_model_not_reproducible() {
    let source = r#"
fn loop_counter(n: u8) -> u8 {
    let mut i: u8 = 0u8;
    while i < 100u8
        invariant i <= 100u8;
        decreases 100u8 - i;
    {
        i = i + 1u8;
    }
    return i;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        model.insert("n".to_string(), ModelValue::BitVec { width: 8, value: 0 });
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    // Set fuel very low (e.g. 5 steps) so loop exhausts fuel
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 5,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(
        report.outcome,
        Outcome::Unknown(UnknownReason::ModelNotReproducible),
        "expected Unknown(ModelNotReproducible) when replay exhausts fuel, got {:?}",
        report.outcome
    );
}
