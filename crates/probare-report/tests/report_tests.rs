//! Unit tests for probare-report JSON and SARIF emitters.

use probare_report::{
    emit_json, emit_sarif, FunctionData, ObligationData, ReportData, REPORT_SCHEMA_VERSION,
};

#[test]
fn test_json_emission_and_schema_version() {
    let report = ReportData {
        spec_version: "0.1.3-draft".to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: "refuted".to_string(),
        reason: Some("model_not_reproducible".to_string()),
        vacuous: false,
        solvers: vec![probare_report::SolverReportInfo {
            name: "z3".to_string(),
            version: Some("Z3 4.12.2".to_string()),
            approved: false,
        }],
        functions: vec![FunctionData {
            name: "add_unguarded".to_string(),
            outcome: "refuted".to_string(),
            vacuous: false,
            obligations: vec![ObligationData {
                id: 1,
                label: "wp:return:overflow".to_string(),
                span_start: 10,
                span_end: 25,
                outcome: "refuted".to_string(),
                reason: Some("overflow".to_string()),
                z3_answer: "sat".to_string(),
                cvc5_answer: "sat".to_string(),
                replay_result: "confirmed_violation".to_string(),
                solver_text: "(check-sat)".to_string(),
                model_json: Some("{\"a\": 200, \"b\": 100}".to_string()),
                solver_unsound_suspected: true,
            }],
        }],
    };

    let json = emit_json(&report);
    assert!(json.contains("\"schema_version\": \"1\""));
    assert!(json.contains("\"spec_version\": \"0.1.3-draft\""));
    assert!(json.contains("\"outcome\": \"refuted\""));
    assert!(json.contains("\"reason\": \"model_not_reproducible\""));
    assert!(json.contains("\"vacuous\": false"));
    assert!(json.contains("\"solver_text\": \"(check-sat)\""));
    assert!(json.contains("\"a\": 200"));
}

#[test]
fn test_sarif_emission_maps_non_proved_spans() {
    let report = ReportData {
        spec_version: "0.1.3-draft".to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: "refuted".to_string(),
        reason: None,
        vacuous: false,
        solvers: vec![],
        functions: vec![FunctionData {
            name: "abs".to_string(),
            outcome: "refuted".to_string(),
            vacuous: false,
            obligations: vec![
                ObligationData {
                    id: 1,
                    label: "wp:call:ensures".to_string(),
                    span_start: 5,
                    span_end: 15,
                    outcome: "proved".to_string(),
                    reason: None,
                    z3_answer: "unsat".to_string(),
                    cvc5_answer: "unsat".to_string(),
                    replay_result: "not_attempted".to_string(),
                    solver_text: "".to_string(),
                    model_json: None,
                    solver_unsound_suspected: false,
                },
                ObligationData {
                    id: 2,
                    label: "wp:negate:overflow".to_string(),
                    span_start: 20,
                    span_end: 35,
                    outcome: "refuted".to_string(),
                    reason: Some("overflow on -128".to_string()),
                    z3_answer: "sat".to_string(),
                    cvc5_answer: "sat".to_string(),
                    replay_result: "confirmed_violation".to_string(),
                    solver_text: "".to_string(),
                    model_json: None,
                    solver_unsound_suspected: false,
                },
            ],
        }],
    };

    let sarif = emit_sarif(&report, "abs.prb");
    assert!(sarif.contains("\"version\": \"2.1.0\""));
    assert!(sarif.contains("\"byteOffset\": 20"));
    assert!(sarif.contains("\"byteLength\": 15"));
    assert!(sarif.contains("\"artifactLocation\": { \"uri\": \"abs.prb\" }"));
    // Proved obligation must not appear in SARIF results
    assert!(!sarif.contains("\"byteOffset\": 5"));
}

#[test]
fn test_unsupported_outcome_json_and_sarif_emission() {
    let report = ReportData {
        spec_version: "0.1.3-draft".to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: "unsupported".to_string(),
        reason: Some("inline asm".to_string()),
        vacuous: false,
        solvers: vec![],
        functions: vec![FunctionData {
            name: "hardware_poll".to_string(),
            outcome: "unsupported".to_string(),
            vacuous: false,
            obligations: vec![ObligationData {
                id: 1,
                label: "frontend:unsupported:inline_asm".to_string(),
                span_start: 42,
                span_end: 58,
                outcome: "unsupported".to_string(),
                reason: Some("inline asm".to_string()),
                z3_answer: "not_attempted".to_string(),
                cvc5_answer: "not_attempted".to_string(),
                replay_result: "not_attempted".to_string(),
                solver_text: "".to_string(),
                model_json: None,
                solver_unsound_suspected: false,
            }],
        }],
    };

    let json = emit_json(&report);
    assert!(json.contains("\"solver_unsound_suspected\": false"));
    assert!(json.contains("\"outcome\": \"unsupported\""));
    assert!(json.contains("\"reason\": \"inline asm\""));
    assert!(json.contains("\"span\": { \"start\": 42, \"end\": 58 }"));

    let sarif = emit_sarif(&report, "poll.prb");
    assert!(sarif.contains("\"outcome\": \"unsupported\"") || sarif.contains("unsupported"));
    assert!(sarif.contains("\"byteOffset\": 42"));
    assert!(sarif.contains("\"byteLength\": 16"));
    assert!(sarif.contains("\"level\": \"error\""));
}
