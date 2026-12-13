//! Unit tests for probare-report JSON and SARIF emitters.

use probare_report::{
    emit_json, emit_sarif, FunctionData, ObligationData, ReportData, SolverReportInfo,
    REPORT_SCHEMA_VERSION,
};

fn ob(
    id: usize,
    label: &str,
    span: (usize, usize),
    outcome: &str,
    reason: Option<&str>,
    ans: (&str, &str, &str),
) -> ObligationData {
    ObligationData {
        id,
        label: label.to_string(),
        span_start: span.0,
        span_end: span.1,
        outcome: outcome.to_string(),
        reason: reason.map(str::to_string),
        z3_answer: ans.0.to_string(),
        cvc5_answer: ans.1.to_string(),
        replay_result: ans.2.to_string(),
        solver_text: String::new(),
        model_json: None,
        solver_unsound_suspected: false,
        replay_defaulted_params: Vec::new(),
    }
}

fn report(
    outcome: &str,
    reason: Option<&str>,
    solvers: Vec<SolverReportInfo>,
    func: &str,
    obligations: Vec<ObligationData>,
) -> ReportData {
    ReportData {
        spec_version: probare_core::SPEC_VERSION.to_string(),
        schema_version: REPORT_SCHEMA_VERSION.to_string(),
        outcome: outcome.to_string(),
        reason: reason.map(str::to_string),
        vacuous: false,
        solvers,
        functions: vec![FunctionData {
            name: func.to_string(),
            outcome: outcome.to_string(),
            vacuous: false,
            obligations,
        }],
    }
}

#[test]
fn test_json_emission_and_schema_version() {
    let mut o = ob(
        1,
        "wp:return:overflow",
        (10, 25),
        "refuted",
        Some("overflow"),
        ("sat", "sat", "confirmed_violation"),
    );
    o.solver_text = "(check-sat)".to_string();
    o.model_json = Some("{\"a\": 200, \"b\": 100}".to_string());
    o.solver_unsound_suspected = true;
    let r = report(
        "refuted",
        Some("model_not_reproducible"),
        vec![SolverReportInfo {
            name: "z3".to_string(),
            version: Some("Z3 4.12.2".to_string()),
            approved: false,
        }],
        "add_unguarded",
        vec![o],
    );
    let json = emit_json(&r);
    assert!(json.contains("\"schema_version\": \"1\""));
    assert!(json.contains("\"spec_version\": \"0.1.3-draft\""));
    assert!(json.contains("\"outcome\": \"refuted\""));
    assert!(json.contains("\"reason\": \"model_not_reproducible\""));
    assert!(json.contains("\"vacuous\": false"));
    assert!(json.contains("\"solver_text\": \"(check-sat)\""));
    assert!(json.contains("\"a\": 200"));
}

#[test]
fn test_json_and_sarif_refuted_confirmed_flags() {
    let mut o_true = ob(
        1,
        "wp:call:ensures",
        (10, 25),
        "refuted",
        Some("disagreement confirmed"),
        ("sat", "unsat", "confirmed_violation"),
    );
    o_true.solver_unsound_suspected = true;
    let r_true = report("refuted", None, vec![], "flag_true_fn", vec![o_true]);
    let json_true = emit_json(&r_true);
    assert!(
        json_true.contains("\"solver_unsound_suspected\": true")
            && json_true.contains("\"outcome\": \"refuted\"")
    );
    let sarif_true = emit_sarif(&r_true, "test.prb");
    assert!(
        sarif_true.contains("\"byteOffset\": 10") && sarif_true.contains("\"level\": \"error\"")
    );

    let o_false = ob(
        2,
        "wp:return:overflow",
        (30, 45),
        "refuted",
        Some("overflow"),
        ("sat", "sat", "confirmed_violation"),
    );
    let r_false = report("refuted", None, vec![], "flag_false_fn", vec![o_false]);
    let json_false = emit_json(&r_false);
    assert!(
        json_false.contains("\"solver_unsound_suspected\": false")
            && json_false.contains("\"outcome\": \"refuted\"")
    );
    let sarif_false = emit_sarif(&r_false, "test.prb");
    assert!(
        sarif_false.contains("\"byteOffset\": 30") && sarif_false.contains("\"level\": \"error\"")
    );
}

#[test]
fn test_json_and_sarif_solver_disagreement() {
    let o = ob(
        1,
        "wp:check",
        (15, 35),
        "solver_disagreement",
        Some("solver disagreement"),
        ("sat", "unsat", "not_reproduced"),
    );
    let r = report(
        "solver_disagreement",
        Some("one unsat, one sat unconfirmed"),
        vec![],
        "disagree_fn",
        vec![o],
    );
    let json = emit_json(&r);
    assert!(
        json.contains("\"outcome\": \"solver_disagreement\"")
            && json.contains("\"reason\": \"one unsat, one sat unconfirmed\"")
    );
    let sarif = emit_sarif(&r, "disagree.prb");
    assert!(
        sarif.contains("\"byteOffset\": 15")
            && sarif.contains("\"byteLength\": 20")
            && sarif.contains("\"level\": \"error\"")
    );
}

#[test]
fn test_sarif_emission_maps_non_proved_spans() {
    let r = report(
        "refuted",
        None,
        vec![],
        "abs",
        vec![
            ob(
                1,
                "wp:call:ensures",
                (5, 15),
                "proved",
                None,
                ("unsat", "unsat", "not_attempted"),
            ),
            ob(
                2,
                "wp:negate:overflow",
                (20, 35),
                "refuted",
                Some("overflow on -128"),
                ("sat", "sat", "confirmed_violation"),
            ),
        ],
    );
    let sarif = emit_sarif(&r, "abs.prb");
    assert!(sarif.contains("\"version\": \"2.1.0\""));
    assert!(sarif.contains("\"byteOffset\": 20") && sarif.contains("\"byteLength\": 15"));
    assert!(sarif.contains("\"artifactLocation\": { \"uri\": \"abs.prb\" }"));
    assert!(!sarif.contains("\"byteOffset\": 5"));
}

#[test]
fn test_unsupported_outcome_json_and_sarif_emission() {
    let o = ob(
        1,
        "frontend:unsupported:inline_asm",
        (42, 58),
        "unsupported",
        Some("inline asm"),
        ("not_attempted", "not_attempted", "not_attempted"),
    );
    let r = report(
        "unsupported",
        Some("inline asm"),
        vec![],
        "hardware_poll",
        vec![o],
    );
    let json = emit_json(&r);
    assert!(
        json.contains("\"solver_unsound_suspected\": false")
            && json.contains("\"outcome\": \"unsupported\"")
    );
    assert!(
        json.contains("\"reason\": \"inline asm\"")
            && json.contains("\"span\": { \"start\": 42, \"end\": 58 }")
    );
    let sarif = emit_sarif(&r, "poll.prb");
    assert!(
        sarif.contains("unsupported")
            && sarif.contains("\"byteOffset\": 42")
            && sarif.contains("\"byteLength\": 16")
            && sarif.contains("\"level\": \"error\"")
    );
}
