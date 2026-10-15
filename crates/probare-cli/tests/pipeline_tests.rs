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
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        },
        "expected RefutedConfirmed for add_unguarded overflow counterexample, got {:?}",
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
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        },
        "expected RefutedConfirmed for abs on x=-128, got {:?}",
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
        Outcome::PossibleViolation,
        "expected PossibleViolation when model violates requires, got {:?}",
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
        Outcome::Unknown(UnknownReason::NoConsensus),
        "expected Unknown(NoConsensus) when one solver gives unknown, got {:?}",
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
        Outcome::PossibleViolation,
        "expected PossibleViolation when replay exhausts fuel, got {:?}",
        report.outcome
    );
    for f in &report.functions {
        for ob in &f.obligations {
            assert_eq!(
                ob.replay_result,
                probare_verdict::ReplayResult::NotReproduced
            );
        }
    }
}

#[test]
fn test_replay_decreases_violation_yields_not_reproduced_and_unknown() {
    // Loop where decreases expression increases instead of strictly decreasing
    let source = r#"
fn bad_decreases(n: u8) -> u8 {
    let mut i: u8 = 0u8;
    while i < 10u8
        decreases i;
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
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    // Spec Part B: a DecreasesViolated trap confirms a loop-decreases obligation
    // (kind-matched), so the outcome is a confirmed refutation, not PossibleViolation.
    assert_eq!(
        report.outcome,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        },
        "expected RefutedConfirmed on decreases violation, got {:?}",
        report.outcome
    );
    let mut saw_confirmed_decreases = false;
    for f in &report.functions {
        for ob in &f.obligations {
            if ob.obligation.label == "loop:preserve_and_decrease" {
                saw_confirmed_decreases = true;
                assert_eq!(
                    ob.replay_result,
                    probare_verdict::ReplayResult::ConfirmedViolation
                );
            }
        }
    }
    assert!(saw_confirmed_decreases, "no decreases obligation found");
}

#[test]
fn test_replay_missing_parameter_skips_replay_as_not_attempted() {
    let source = r#"
fn binary_add(a: u8, b: u8) -> u8 {
    return a + b;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Bind 'a' only; 'b' is missing
        model.insert(
            "a".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 200,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    // Task 2b: missing parameter -> ReplayResult::NotAttempted -> Outcome::PossibleViolation
    assert_eq!(
        report.outcome,
        Outcome::PossibleViolation,
        "expected PossibleViolation when parameter missing from model, got {:?}",
        report.outcome
    );
    for f in &report.functions {
        for ob in &f.obligations {
            assert_eq!(
                ob.replay_result,
                probare_verdict::ReplayResult::NotAttempted
            );
        }
    }
}

#[test]
fn test_replay_wrong_parameter_width_skips_replay_as_not_attempted() {
    let source = r#"
fn unary_fn(a: u8) -> u8 {
    return a;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Type is u8, but model provides width 32
        model.insert(
            "a".to_string(),
            ModelValue::BitVec {
                width: 32,
                value: 5,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(report.outcome, Outcome::PossibleViolation);
    for f in &report.functions {
        for ob in &f.obligations {
            assert_eq!(
                ob.replay_result,
                probare_verdict::ReplayResult::NotAttempted
            );
        }
    }
}

#[test]
fn test_replay_empty_sat_model_skips_replay_as_not_attempted() {
    let source = r#"
fn simple_ret() -> u8 {
    return 10u8;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let empty_model = Model::default();
        (
            SolverAnswer::Sat(empty_model.clone()),
            SolverAnswer::Sat(empty_model),
        )
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(
        report.outcome,
        Outcome::PossibleViolation,
        "expected PossibleViolation when model is empty, got {:?}",
        report.outcome
    );
    for f in &report.functions {
        for ob in &f.obligations {
            assert_eq!(
                ob.replay_result,
                probare_verdict::ReplayResult::NotReproduced
            );
        }
    }
}

#[test]
fn test_zero_param_function_wrong_return_yields_refuted_confirmed() {
    let source = r#"
fn wrong_ret() -> u8
ensures result == 100u8;
{
    return 0u8;
}
"#;
    let config = PipelineConfig::default();
    let report = require_ok(verify_source(source, &config));
    assert_eq!(
        report.outcome,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        },
        "zero-param function with violated ensures must be RefutedConfirmed, got {:?}",
        report.outcome
    );
}

#[test]
fn test_empty_model_with_params_free_in_formula_still_not_attempted() {
    let source = r#"
fn binary_add(a: u8, b: u8) -> u8 {
    return a + b;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let empty_model = Model::default();
        (
            SolverAnswer::Sat(empty_model.clone()),
            SolverAnswer::Sat(empty_model),
        )
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(report.outcome, Outcome::PossibleViolation);
    for f in &report.functions {
        for ob in &f.obligations {
            assert_eq!(
                ob.replay_result,
                probare_verdict::ReplayResult::NotAttempted
            );
        }
    }
}

#[test]
fn test_empty_function_emits_at_least_one_obligation() {
    let source = r#"
fn noop() {}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        (SolverAnswer::Unsat, SolverAnswer::Unsat)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert!(report.outcome.is_proved());
    assert_eq!(report.functions.len(), 1);
    assert_eq!(report.functions[0].obligations.len(), 1);
    assert_eq!(
        report.functions[0].obligations[0].obligation.label,
        "safety:entry"
    );
    assert!(!report.functions[0].vacuous);

    let data = probare_cli::report_to_data(&report);
    let json = probare_report::emit_json(&data);
    assert!(json.contains("\"vacuous\": false"));
    assert!(json.contains("\"label\": \"safety:entry\""));
}

#[test]
fn test_vacuous_function_with_false_requires_flags_vacuous() {
    let source = r#"
fn vacuous_fn(x: u8) -> u8
    requires false;
    ensures result == 0u8;
{
    return 1u8;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        (SolverAnswer::Unsat, SolverAnswer::Unsat)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(report.functions.len(), 1);
    assert!(
        report.functions[0].vacuous,
        "expected vacuous == true for requires false"
    );

    let data = probare_cli::report_to_data(&report);
    assert!(data.vacuous, "expected report-level vacuous == true");
    let json = probare_report::emit_json(&data);
    assert!(json.contains("\"vacuous\": true"));
}

#[test]
fn test_vacuous_function_with_contradictory_requires_flags_vacuous_via_solver() {
    let source = r#"
fn contradictory(x: u8) -> u8
    requires x > 10u8;
    requires x < 5u8;
{
    return x;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        (SolverAnswer::Unsat, SolverAnswer::Unsat)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(report.functions.len(), 1);
    assert!(
        report.functions[0].vacuous,
        "expected vacuous == true when solver finds requires unsat"
    );

    let data = probare_cli::report_to_data(&report);
    assert!(data.vacuous, "expected report-level vacuous == true");
    let json = probare_report::emit_json(&data);
    assert!(json.contains("\"vacuous\": true"));
}

#[test]
fn test_pipeline_injected_solver_disagreement_unconfirmed_replay() {
    // Z3 gives Unsat, cvc5 gives Sat with a model that violates the precondition (unconfirmed)
    // Spec row 3: One Unsat + other Sat (NotConfirmed/None) -> SolverDisagreement
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Model violates precondition a <= 100, b <= 100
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
        (SolverAnswer::Unsat, SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(CASE_001_ADD_GUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::SolverDisagreement,
        "expected SolverDisagreement when one Unsat and one Sat unconfirmed, got {:?}",
        report.outcome
    );

    // Verify exit code contract through public exit_code_for
    assert_eq!(
        probare_cli::exit::exit_code_for(&report.outcome),
        probare_cli::exit::ERROR,
        "SolverDisagreement must yield exit code 20 (ERROR)"
    );
}

#[test]
fn test_pipeline_injected_solver_disagreement_swapped_mock_ordering() {
    // Swapped order: Z3 gives Sat with unconfirmed model, cvc5 gives Unsat
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Model violates precondition a <= 100, b <= 100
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
        (SolverAnswer::Sat(model), SolverAnswer::Unsat)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(CASE_001_ADD_GUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::SolverDisagreement,
        "expected SolverDisagreement when Sat swapped to Z3 and Unsat to cvc5, got {:?}",
        report.outcome
    );
    assert_eq!(
        probare_cli::exit::exit_code_for(&report.outcome),
        probare_cli::exit::ERROR
    );
}

#[test]
fn test_pipeline_injected_sat_confirmed_and_missing_yields_solver_unavailable() {
    // Z3 gives Sat with valid failing input (confirmed on CASE_002_ADD_UNGUARDED),
    // but cvc5 is Missing.
    // Spec row 1 (checked FIRST): A or B Missing -> Error(SolverUnavailable)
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
        (SolverAnswer::Sat(model), SolverAnswer::Missing)
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_002_ADD_UNGUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::Error(probare_verdict::ErrorReason::SolverUnavailable),
        "expected Error(SolverUnavailable) when a solver is Missing even if Sat confirmed, got {:?}",
        report.outcome
    );

    assert_eq!(
        probare_cli::exit::exit_code_for(&report.outcome),
        probare_cli::exit::ERROR,
        "Error(SolverUnavailable) must yield exit code 20 (ERROR)"
    );
}

#[test]
fn test_pipeline_injected_refuted_confirmed_exit_code() {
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
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        }
    );

    assert_eq!(
        probare_cli::exit::exit_code_for(&report.outcome),
        probare_cli::exit::REFUTED,
        "RefutedConfirmed must yield exit code 10 (REFUTED)"
    );
}

#[test]
fn test_pipeline_injected_solver_unsound_suspected_end_to_end_json() {
    // Row 3: Z3 gives Unsat, cvc5 gives Sat with confirmed failing input on CASE_002_ADD_UNGUARDED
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
        (SolverAnswer::Unsat, SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 10_000,
    };

    let report = require_ok(verify_source(CASE_002_ADD_UNGUARDED, &config));
    assert_eq!(
        report.outcome,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: true
        }
    );

    let report_data = probare_cli::report_to_data(&report);
    let json = probare_report::emit_json(&report_data);
    assert!(
        json.contains("\"solver_unsound_suspected\": true"),
        "JSON must contain solver_unsound_suspected == true when Unsat+Sat(Confirmed)"
    );
}

#[test]
fn test_replay_param_not_in_formula_gets_defaulted_and_in_json() {
    let source = r#"
fn get_elem(arr: [u32; 4], idx: u64) -> u32 {
    return arr[idx];
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Bind idx only (arr absent from formula and model)
        model.insert(
            "idx".to_string(),
            ModelValue::BitVec {
                width: 64,
                value: 4,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(
        report.outcome,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        }
    );

    let ob = &report.functions[0].obligations[0];
    assert_eq!(ob.replay_defaulted_params, vec!["arr".to_string()]);

    let data = probare_cli::report_to_data(&report);
    let json = probare_report::emit_json(&data);
    assert!(
        json.contains("\"replay_defaulted_params\": [\"arr\"]"),
        "JSON must include replay_defaulted_params containing 'arr': {json}"
    );
}

#[test]
fn test_replay_param_in_formula_absent_from_model_not_defaulted() {
    let source = r#"
fn add(a: u8, b: u8) -> u8 {
    return a + b;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // 'a' is in model, but 'b' is missing although 'b' IS in the formula!
        model.insert(
            "a".to_string(),
            ModelValue::BitVec {
                width: 8,
                value: 200,
            },
        );
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(report.outcome, Outcome::PossibleViolation);

    let ob = &report.functions[0].obligations[0];
    assert_eq!(
        ob.replay_result,
        probare_verdict::ReplayResult::NotAttempted
    );
    assert!(ob.replay_defaulted_params.is_empty());
}

#[test]
fn test_replay_multiple_unused_params_both_defaulted() {
    let source = r#"
fn multi_unused(unused1: u32, unused2: bool, x: u8) -> u8 {
    return x - 1;
}
"#;
    let mock = Arc::new(|_query: &str, _ob: &probare_vcgen::Obligation| {
        let mut model = Model::new();
        // Bind x = 0 (underflow)
        model.insert("x".to_string(), ModelValue::BitVec { width: 8, value: 0 });
        (SolverAnswer::Sat(model.clone()), SolverAnswer::Sat(model))
    });
    let config = PipelineConfig {
        backend: SolverBackend::Mock(mock),
        replay_fuel: 1_000,
    };

    let report = require_ok(verify_source(source, &config));
    assert_eq!(
        report.outcome,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false
        }
    );

    let ob = &report.functions[0].obligations[0];
    assert_eq!(
        ob.replay_defaulted_params,
        vec!["unused1".to_string(), "unused2".to_string()]
    );

    let data = probare_cli::report_to_data(&report);
    let json = probare_report::emit_json(&data);
    assert!(
        json.contains("\"replay_defaulted_params\": [\"unused1\", \"unused2\"]"),
        "JSON must include sorted defaulted params: {json}"
    );
}
