//! Invariant test: With PATH containing no solvers, no program can legitimately be Proved.
//!
//! (1) All three conformance programs must return non-Proved (Unknown/Refuted/Error).
//! (2) The needle program (division by zero at one u64 value) must return non-Proved.
//! (3) An unsigned increment (overflow at u64::MAX) must return non-Proved.

use probare_cli::{verify_source, PipelineConfig};

const NEEDLE_SRC: &str = r#"
fn f(a: u64) -> u64 {
    if a == 123456789012345 { return 1 / (a - a); }
    return a;
}
"#;

const ADD_U64_SRC: &str = r#"
fn f(a: u64) -> u64 {
    return a + 1;
}
"#;

#[test]
fn test_no_solvers_all_three_conformance_cases_return_non_proved() {
    let config = PipelineConfig::default();

    let conf_cases = [
        "conformance/cases/001_add_guarded/program.prb",
        "conformance/cases/002_add_unguarded/program.prb",
        "conformance/cases/003_abs_i8_min/program.prb",
    ];

    for path in conf_cases {
        let full_path = if std::path::Path::new(path).exists() {
            std::path::PathBuf::from(path)
        } else {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../")
                .join(path)
        };
        let src = match std::fs::read_to_string(&full_path) {
            Ok(s) => s,
            Err(e) => panic!("failed to read conformance program {full_path:?}: {e}"),
        };
        let report = match verify_source(&src, &config) {
            Ok(r) => r,
            Err(e) => panic!("failed to verify {path}: {e}"),
        };

        assert!(
            !report.outcome.is_proved(),
            "FATAL SOUNDNESS VIOLATION: {path} was reported as Proved without solvers installed! Outcome: {:?}",
            report.outcome
        );
        assert!(
            matches!(report.outcome, probare_verdict::Outcome::Unknown(_)),
            "expected Unknown without solvers, got: {:?}",
            report.outcome
        );
    }
}

#[test]
fn test_no_solvers_needle_program_returns_non_proved() {
    let config = PipelineConfig::default();
    let report = match verify_source(NEEDLE_SRC, &config) {
        Ok(r) => r,
        Err(e) => panic!("failed to verify needle program: {e}"),
    };

    assert!(
        !report.outcome.is_proved(),
        "FATAL SOUNDNESS VIOLATION: needle program with division by zero was reported as Proved! Outcome: {:?}",
        report.outcome
    );
    assert!(
        matches!(report.outcome, probare_verdict::Outcome::Unknown(_)),
        "needle program expected Unknown without solvers, got: {:?}",
        report.outcome
    );
}

#[test]
fn test_no_solvers_add_u64_returns_non_proved() {
    let config = PipelineConfig::default();
    let report = match verify_source(ADD_U64_SRC, &config) {
        Ok(r) => r,
        Err(e) => panic!("failed to verify add_u64 program: {e}"),
    };

    assert!(
        !report.outcome.is_proved(),
        "FATAL SOUNDNESS VIOLATION: add_u64 program was reported as Proved without solvers! Outcome: {:?}",
        report.outcome
    );
    assert!(
        matches!(report.outcome, probare_verdict::Outcome::Unknown(_)),
        "add_u64 program expected Unknown without solvers, got: {:?}",
        report.outcome
    );
}
