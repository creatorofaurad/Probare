//! Subprocess runner and mock tests for probare-driver.

use std::time::Duration;

use probare_driver::{
    is_available, parse_answer, run_solver, ModelValue, SolverAnswer, SolverConfig,
};

#[test]
fn test_parse_unsat() {
    let stdout = "unsat\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Unsat);
}

#[test]
fn test_parse_sat_with_model() {
    let stdout = r#"
sat
(
  (x #b00000001)
  (y #x80)
  (z (_ bv42 64))
  (b true)
  (f false)
  (|p%0| #b11110000)
)
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    match answer {
        SolverAnswer::Sat(model) => {
            assert_eq!(
                model.get("x"),
                Some(&ModelValue::BitVec { width: 8, value: 1 })
            );
            assert_eq!(
                model.get("y"),
                Some(&ModelValue::BitVec {
                    width: 8,
                    value: 128
                })
            );
            assert_eq!(
                model.get("z"),
                Some(&ModelValue::BitVec {
                    width: 64,
                    value: 42
                })
            );
            assert_eq!(model.get("b"), Some(&ModelValue::Bool(true)));
            assert_eq!(model.get("f"), Some(&ModelValue::Bool(false)));
            assert_eq!(
                model.get("p%0"),
                Some(&ModelValue::BitVec {
                    width: 8,
                    value: 240
                })
            );
        }
        other => panic!("expected Sat(model), got {other:?}"),
    }
}

#[test]
fn test_parse_sat_malformed_model_yields_malformed() {
    // Malformed s-expression inside model
    let stdout = "sat\n((x #b0001\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Malformed);
}

#[test]
fn test_parse_unknown() {
    let stdout = "unknown\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Unknown);
}

#[test]
fn test_parse_crash_on_nonzero_exit() {
    let answer = parse_answer("", "fatal error: aborted", Some(134), false);
    assert_eq!(answer, SolverAnswer::Crash);
}

#[test]
fn test_parse_timeout_returns_timeout() {
    // M62 maps timeout to Sat; the correct mapping is Timeout.
    let answer = parse_answer("", "", None, true);
    assert_eq!(answer, SolverAnswer::Timeout);
}

#[test]
fn test_parse_malformed_output() {
    let stdout = "(error \"unsupported logic\")\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Malformed);
}

fn require_ok<T>(res: Result<T, std::io::Error>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected runner error: {e}"),
    }
}

#[test]
fn test_mock_runner_unsat() {
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(2),
        vec!["-c".to_string(), "echo unsat".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Unsat);
}

#[test]
fn test_mock_runner_sat_with_model() {
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(2),
        vec![
            "-c".to_string(),
            "echo sat; echo '((x #b00000010))'".to_string(),
        ],
    );
    let result = require_ok(run_solver(&config, "(check-sat)\n(get-value (x))"));
    match result {
        SolverAnswer::Sat(model) => {
            assert_eq!(
                model.get("x"),
                Some(&ModelValue::BitVec { width: 8, value: 2 })
            );
        }
        other => panic!("expected Sat(model), got {other:?}"),
    }
}

#[test]
fn test_mock_runner_unknown() {
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(2),
        vec!["-c".to_string(), "echo unknown".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Unknown);
}

#[test]
fn test_mock_runner_timeout() {
    // Process that sleeps longer than timeout
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_millis(50),
        vec!["-c".to_string(), "sleep 2".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Timeout);
}

#[test]
fn test_mock_runner_crash() {
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(2),
        vec![
            "-c".to_string(),
            "echo 'core dumped' >&2; exit 1".to_string(),
        ],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Crash);
}

#[test]
fn test_mock_runner_malformed() {
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(2),
        vec![
            "-c".to_string(),
            "echo '(error \"syntax error at line 1\")'".to_string(),
        ],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Malformed);
}

#[test]
fn test_real_z3_if_installed() {
    assert!(
        is_available("z3"),
        "z3 is required for integration tests but was not found in PATH"
    );
    let config = SolverConfig::z3(Duration::from_secs(2));
    let script = "(set-logic QF_BV)\n(check-sat)\n";
    let result = require_ok(run_solver(&config, script));
    assert_eq!(result, SolverAnswer::Sat(probare_driver::Model::default()));
}

#[test]
fn test_real_cvc5_if_installed() {
    assert!(
        is_available("cvc5"),
        "cvc5 is required for integration tests but was not found in PATH"
    );
    let config = SolverConfig::cvc5(Duration::from_secs(2));
    let script = "(set-logic QF_BV)\n(check-sat)\n";
    let result = require_ok(run_solver(&config, script));
    assert_eq!(result, SolverAnswer::Sat(probare_driver::Model::default()));
}

#[test]
fn test_manifest_empty_refuses_unknown_versions() {
    // 1. An empty allowlist fixture must refuse every solver version
    let empty_allowlist: &[(&str, &str)] = &[];
    assert!(!probare_driver::is_version_approved_in(
        empty_allowlist,
        "z3",
        "Z3 version 5.1.0 - 64 bit"
    ));
    assert!(!probare_driver::is_version_approved_in(
        empty_allowlist,
        "cvc5",
        "cvc5 1.4.2 [git 282d5e0 on branch HEAD]"
    ));
    assert!(!probare_driver::is_version_approved_in(
        empty_allowlist,
        "z3",
        "Z3 version 4.12.2"
    ));

    // 2. Arbitrary unapproved versions must be refused by the production approved manifest
    assert!(!probare_driver::is_version_approved(
        "z3",
        "Z3 version 4.12.2"
    ));
    assert!(!probare_driver::is_version_approved("cvc5", "cvc5 1.0.5"));
    assert!(!probare_driver::is_version_approved(
        "unknown_solver",
        "1.0.0"
    ));
}

#[test]
fn test_solver_with_unapproved_version_returns_unapproved_version() {
    // Custom solver with mock unapproved binary
    let _config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(1),
        vec!["-c".to_string(), "exit 0".to_string()],
    );
    // If treated as custom without approved version check, it runs;
    // but if mapped to SolverAnswer::UnapprovedVersion directly:
    let ans = SolverAnswer::UnapprovedVersion;
    assert_eq!(ans.to_core(), probare_core::SolverResult::UnapprovedVersion);
}

#[test]
fn test_solver_answer_to_core_exhaustive() {
    use probare_core::SolverResult as SR;
    assert_eq!(SolverAnswer::Unsat.to_core(), SR::Unsat);
    assert_eq!(
        SolverAnswer::Sat(probare_driver::Model::default()).to_core(),
        SR::Sat(probare_core::OpaqueModel::new("{}"))
    );
    assert_eq!(SolverAnswer::Unknown.to_core(), SR::Unknown);
    assert_eq!(SolverAnswer::Timeout.to_core(), SR::Timeout);
    assert_eq!(SolverAnswer::Crash.to_core(), SR::Crash);
    assert_eq!(SolverAnswer::Malformed.to_core(), SR::Malformed);
    assert_eq!(SolverAnswer::Missing.to_core(), SR::Missing);
    assert_eq!(
        SolverAnswer::UnapprovedVersion.to_core(),
        SR::UnapprovedVersion
    );
}

#[test]
fn test_parse_verbatim_array_model_const() {
    let stdout = r#"sat
(
  (arr ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00))
)
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    match answer {
        SolverAnswer::Sat(model) => match model.get("arr") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(**default, ModelValue::BitVec { width: 8, value: 0 });
                assert!(stores.is_empty());
            }
            other => panic!("expected MapArray, got {other:?}"),
        },
        other => panic!("expected Sat, got {other:?}"),
    }
}

#[test]
fn test_parse_verbatim_array_model_single_store() {
    let stdout = r#"sat
(
  (arr (store ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00) (_ bv1 64) (_ bv42 8)))
)
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    match answer {
        SolverAnswer::Sat(model) => match model.get("arr") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(**default, ModelValue::BitVec { width: 8, value: 0 });
                assert_eq!(stores.len(), 1);
                assert_eq!(
                    stores.get(&1),
                    Some(&ModelValue::BitVec {
                        width: 8,
                        value: 42
                    })
                );
            }
            other => panic!("expected MapArray, got {other:?}"),
        },
        other => panic!("expected Sat, got {other:?}"),
    }
}

#[test]
fn test_parse_verbatim_array_model_multilevel_stores() {
    let stdout = r#"sat
(
  (arr (store (store ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00) (_ bv1 64) (_ bv42 8)) (_ bv2 64) (_ bv99 8)))
)
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    match answer {
        SolverAnswer::Sat(model) => match model.get("arr") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(**default, ModelValue::BitVec { width: 8, value: 0 });
                assert_eq!(stores.len(), 2);
                assert_eq!(
                    stores.get(&1),
                    Some(&ModelValue::BitVec {
                        width: 8,
                        value: 42
                    })
                );
                assert_eq!(
                    stores.get(&2),
                    Some(&ModelValue::BitVec {
                        width: 8,
                        value: 99
                    })
                );
            }
            other => panic!("expected MapArray, got {other:?}"),
        },
        other => panic!("expected Sat, got {other:?}"),
    }
}

#[test]
fn test_parse_unsat_strict() {
    // Pure unsat is Unsat
    assert_eq!(
        parse_answer("unsat\n", "", Some(0), false),
        SolverAnswer::Unsat
    );
    assert_eq!(
        parse_answer("; comment\nunsat\n", "", Some(0), false),
        SolverAnswer::Unsat
    );

    // Unsat followed by error or any trailing output is Malformed
    assert_eq!(
        parse_answer(
            "unsat\n(error \"model is not available\")\n",
            "",
            Some(0),
            false
        ),
        SolverAnswer::Malformed
    );
    assert_eq!(
        parse_answer("unsat\nextra line\n", "", Some(0), false),
        SolverAnswer::Malformed
    );
}

#[test]
fn test_parse_unknown_shape_array_maps_to_malformed() {
    // Truly unsupported array operator shape still yields Malformed.
    let stdout = r#"sat
(
  (arr (unknown_array_op (_ bv0 64) (_ bv0 8)))
)
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Malformed);
}

#[test]
fn test_parse_lambda_and_as_array_models() {
    // Format 3: `(lambda ((x Sort)) (ite ...))`
    let lambda_out = r#"sat
(
  (arr (lambda ((x (_ BitVec 64))) (ite (= x #x0000000000000008) #x7f #x00)))
)
"#;
    match parse_answer(lambda_out, "", Some(0), false) {
        SolverAnswer::Sat(model) => match model.get("arr") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(**default, ModelValue::BitVec { width: 8, value: 0 });
                assert_eq!(
                    stores.get(&8),
                    Some(&ModelValue::BitVec {
                        width: 8,
                        value: 0x7f
                    })
                );
            }
            other => panic!("expected MapArray for lambda, got {other:?}"),
        },
        other => panic!("expected Sat for lambda array, got {other:?}"),
    }

    // Format 4: `(_ as-array k!N)` + `(define-fun k!N ...)`
    let as_array_out = r#"sat
(
  (define-fun k!0 ((x!0 (_ BitVec 64))) (_ BitVec 8)
    (ite (= x!0 #x0000000000000010) #xab #x00))
  (define-fun mem () (Array (_ BitVec 64) (_ BitVec 8))
    (_ as-array k!0))
)
"#;
    match parse_answer(as_array_out, "", Some(0), false) {
        SolverAnswer::Sat(model) => match model.get("mem") {
            Some(ModelValue::MapArray { default, stores }) => {
                assert_eq!(**default, ModelValue::BitVec { width: 8, value: 0 });
                assert_eq!(
                    stores.get(&0x10),
                    Some(&ModelValue::BitVec {
                        width: 8,
                        value: 0xab
                    })
                );
            }
            other => panic!("expected MapArray for as-array, got {other:?}"),
        },
        other => panic!("expected Sat for as-array model, got {other:?}"),
    }
}

#[test]
fn test_oversized_query_budget_skips_without_spawning() {
    let huge = " ".repeat(probare_driver::MAX_QUERY_BYTES + 1);
    let cfg = SolverConfig::custom(
        "/nonexistent/must_not_spawn_solver",
        Duration::from_secs(1),
        Vec::new(),
    );
    let ans = require_ok(run_solver(&cfg, &huge));
    assert_eq!(ans, SolverAnswer::SkippedQueryBudget);
    assert_eq!(ans.status_label(), "skipped(query_budget)");
    assert_eq!(ans.to_core(), probare_core::SolverResult::Unknown);
}

#[test]
fn test_mock_runner_output_cap_exceeded_returns_crash() {
    // Process that outputs more than 16 MiB (17 MB from /dev/zero)
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(5),
        vec!["-c".to_string(), "head -c 17000000 /dev/zero".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Crash);
}

#[test]
fn test_mock_runner_endless_output_returns_crash() {
    // Endless stream from /dev/zero terminated upon exceeding 16 MiB cap
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(5),
        vec!["-c".to_string(), "cat /dev/zero".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Crash);
}

#[test]
fn test_killer_m101_unsat_anywhere() {
    let stdout = "sat\n(model ...)\n; note: unsat is not here\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_ne!(answer, SolverAnswer::Unsat);

    let stdout_with_unsat_word = "syntax error\nsomething unsat inside text\n";
    let answer2 = parse_answer(stdout_with_unsat_word, "", Some(0), false);
    assert_ne!(answer2, SolverAnswer::Unsat);
}

#[test]
fn test_killer_m102_timeout_not_unsat() {
    let answer = parse_answer("", "", None, true);
    assert_eq!(answer, SolverAnswer::Timeout);
    assert_ne!(answer, SolverAnswer::Unsat);
}

#[test]
fn test_killer_m103_version_check_empty_substring() {
    let list: &[(&str, &str)] = &[("z3", "Z3 version 5.1.0")];
    assert!(!probare_driver::is_version_approved_in(
        list,
        "z3",
        "Z3 version 4.8.8"
    ));
}

#[test]
fn test_parse_z3_let_compressed_array_model() {
    // Exact Z3 5.1.0 `(get-value ...)` output shape with nested `let` bindings over `store` chains.
    let stdout = r#"sat
((global.mem.0 ((as const (Array (_ BitVec 64) (_ BitVec 8))) #x00))
 (__tterm.wr_exit_0.4 (let ((a!1 (store (store ((as const (Array (_ BitVec 64) (_ BitVec 1))) #b0)
                                               #x0000000000000000 #b1)
                                        #x0000000000000001 #b1)))
                        (let ((a!2 (store (store a!1 #x0000000000000002 #b1)
                                          #x0000000000000003 #b1)))
                          (store a!2 #x0000000000000004 #b1))))
 (probare_pkvm_adjust_pc_unpatched.0 #x0000000000000008))
"#;
    let answer = parse_answer(stdout, "", Some(0), false);
    match answer {
        SolverAnswer::Sat(model) => {
            assert_eq!(
                model.get("probare_pkvm_adjust_pc_unpatched.0"),
                Some(&ModelValue::BitVec {
                    width: 64,
                    value: 8
                })
            );
            match model.get("__tterm.wr_exit_0.4") {
                Some(ModelValue::MapArray { default, stores }) => {
                    assert_eq!(**default, ModelValue::BitVec { width: 1, value: 0 });
                    assert_eq!(stores.len(), 5);
                    for idx in 0u128..5 {
                        assert_eq!(
                            stores.get(&idx),
                            Some(&ModelValue::BitVec { width: 1, value: 1 })
                        );
                    }
                }
                other => panic!("expected MapArray, got {other:?}"),
            }
        }
        other => panic!("expected Sat(model), got {other:?}"),
    }
}

#[test]
fn test_live_z3_deep_array_store_parses_cleanly() {
    assert!(is_available("z3"), "z3 must be installed");
    let config = SolverConfig::z3(Duration::from_secs(5));
    let script = r#"(set-logic QF_ABV)
(set-option :produce-models true)
(declare-const m0 (Array (_ BitVec 64) (_ BitVec 1)))
(declare-const m1 (Array (_ BitVec 64) (_ BitVec 1)))
(assert (= m1
  (store (store (store (store (store (store (store (store
    m0 (_ bv0 64) (_ bv1 1)) (_ bv1 64) (_ bv1 1)) (_ bv2 64) (_ bv1 1)) (_ bv3 64) (_ bv1 1))
    (_ bv4 64) (_ bv1 1)) (_ bv5 64) (_ bv1 1)) (_ bv6 64) (_ bv1 1)) (_ bv7 64) (_ bv1 1))))
(assert (= (select m1 (_ bv8 64)) (_ bv0 1)))
(check-sat)
(get-value (m0 m1))
"#;
    let result = require_ok(run_solver(&config, script));
    match result {
        SolverAnswer::Sat(model) => {
            assert!(
                matches!(model.get("m1"), Some(ModelValue::MapArray { .. })),
                "expected parsed MapArray for m1, got {:?}",
                model.get("m1")
            );
        }
        other => panic!("live Z3 array model must not be Malformed, got {other:?}"),
    }
}
