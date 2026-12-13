//! Subprocess runner, model parser, and solver manifest tests for probare-driver.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;
use std::time::Duration;

use probare_driver::{
    compute_file_sha256_hex, get_solver_version_info, is_available, is_version_approved,
    is_version_approved_in, parse_answer, parse_manifest_entries, run_solver, Model, ModelValue,
    SolverAnswer, SolverConfig, SolverKind, SOLVER_MANIFEST_ENV,
};

/// Coordinates tests that read or temporarily mutate `PROBARE_SOLVER_MANIFEST`.
static ENV_LOCK: RwLock<()> = RwLock::new(());
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn require_ok<T, E: std::fmt::Display>(res: Result<T, E>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e}"),
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "probare_driver_test_{tag}_{}_{id}",
            std::process::id()
        ));
        require_ok(fs::create_dir_all(&path));
        Self { path }
    }

    fn write_file(&self, name: &str, contents: &str) -> PathBuf {
        let p = self.path.join(name);
        require_ok(fs::write(&p, contents));
        p
    }

    fn write_exec_script(&self, name: &str, contents: &str) -> PathBuf {
        let p = self.write_file(name, contents);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = require_ok(fs::metadata(&p)).permissions();
            perms.set_mode(0o755);
            require_ok(fs::set_permissions(&p, perms));
        }
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct EnvGuard {
    prev: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set_manifest(path: &Path) -> Self {
        let prev = std::env::var_os(SOLVER_MANIFEST_ENV);
        std::env::set_var(SOLVER_MANIFEST_ENV, path);
        Self { prev }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var(SOLVER_MANIFEST_ENV, v),
            None => std::env::remove_var(SOLVER_MANIFEST_ENV),
        }
    }
}

fn mock_z3_script(version_banner: &str, answer_stdout: &str) -> String {
    format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo '{version_banner}'\n  exit 0\nfi\necho '{answer_stdout}'\n"
    )
}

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
    let answer = parse_answer("", "", None, true);
    assert_eq!(answer, SolverAnswer::Timeout);
    assert_ne!(answer, SolverAnswer::Unsat);
}

#[test]
fn test_parse_malformed_output() {
    let stdout = "(error \"unsupported logic\")\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_eq!(answer, SolverAnswer::Malformed);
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
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());
    assert!(
        is_available("z3"),
        "z3 is required for integration tests but was not found in PATH"
    );
    let config = SolverConfig::z3(Duration::from_secs(2));
    let script = "(set-logic QF_BV)\n(check-sat)\n";
    let result = require_ok(run_solver(&config, script));
    assert_eq!(result, SolverAnswer::Sat(Model::default()));
}

#[test]
fn test_real_cvc5_if_installed() {
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());
    assert!(
        is_available("cvc5"),
        "cvc5 is required for integration tests but was not found in PATH"
    );
    let config = SolverConfig::cvc5(Duration::from_secs(2));
    let script = "(set-logic QF_BV)\n(check-sat)\n";
    let result = require_ok(run_solver(&config, script));
    assert_eq!(result, SolverAnswer::Sat(Model::default()));
}

#[test]
fn test_approved_z3_and_cvc5_versions_and_rejections() {
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());

    // Approved upstream Linux x86-64 CI/Docker releases + local host versions
    for banner in [
        "Z3 version 4.13.3 - 64 bit",
        "Z3 version 4.13.4 - 64 bit",
        "Z3 version 4.14.0 - 64 bit",
        "Z3 version 4.14.1 - 64 bit",
        "Z3 version 5.1.0 - 64 bit",
    ] {
        assert!(
            is_version_approved("z3", banner),
            "expected z3 banner to be approved: {banner}"
        );
    }

    for banner in [
        "cvc5 1.2.0",
        "cvc5 1.2.1",
        "cvc5 1.4.2 [git 282d5e0 on branch HEAD]",
    ] {
        assert!(
            is_version_approved("cvc5", banner),
            "expected cvc5 banner to be approved: {banner}"
        );
    }

    // Unapproved versions must be refused by default
    assert!(!is_version_approved("z3", "Z3 version 4.8.12 - 64 bit"));
    assert!(!is_version_approved("z3", "Z3 version 4.12.2 - 64 bit"));
    assert!(!is_version_approved("cvc5", "cvc5 1.0.5"));
    assert!(!is_version_approved("unknown_solver", "1.0.0"));

    // Empty allowlist and empty version substring must refuse everything
    let empty_allowlist: &[(&str, &str)] = &[];
    assert!(!is_version_approved_in(
        empty_allowlist,
        "z3",
        "Z3 version 5.1.0 - 64 bit"
    ));
    let empty_sub_list: &[(&str, &str)] = &[("z3", "")];
    assert!(!is_version_approved_in(
        empty_sub_list,
        "z3",
        "Z3 version 5.1.0 - 64 bit"
    ));
}

#[test]
fn test_run_solver_rejects_unapproved_version_binary() {
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new("unapproved_z3");
    let fake_z3 =
        dir.write_exec_script("z3", &mock_z3_script("Z3 version 4.8.12 - 64 bit", "unsat"));

    let cfg = SolverConfig {
        kind: SolverKind::Z3,
        binary_path: fake_z3,
        timeout: Duration::from_secs(2),
        extra_args: Vec::new(),
    };
    let ans = require_ok(run_solver(&cfg, "(check-sat)"));
    assert_eq!(ans, SolverAnswer::UnapprovedVersion);
    assert_eq!(ans.to_core(), probare_core::SolverResult::UnapprovedVersion);
}

#[test]
fn test_run_solver_missing_binary_distinguished_from_unapproved() {
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());

    let missing_z3 = SolverConfig {
        kind: SolverKind::Z3,
        binary_path: PathBuf::from("/nonexistent/probare_missing_z3_bin"),
        timeout: Duration::from_secs(2),
        extra_args: Vec::new(),
    };
    let z3_ans = require_ok(run_solver(&missing_z3, "(check-sat)"));
    assert_eq!(z3_ans, SolverAnswer::Missing);
    assert_ne!(z3_ans, SolverAnswer::UnapprovedVersion);

    let missing_cvc5 = SolverConfig {
        kind: SolverKind::Cvc5,
        binary_path: PathBuf::from("/nonexistent/probare_missing_cvc5_bin"),
        timeout: Duration::from_secs(2),
        extra_args: Vec::new(),
    };
    assert_eq!(
        require_ok(run_solver(&missing_cvc5, "(check-sat)")),
        SolverAnswer::Missing
    );

    let missing_custom = SolverConfig::custom(
        "/nonexistent/probare_missing_custom_bin",
        Duration::from_secs(2),
        Vec::new(),
    );
    assert_eq!(
        require_ok(run_solver(&missing_custom, "(check-sat)")),
        SolverAnswer::Missing
    );

    assert_eq!(
        get_solver_version_info(Path::new("/nonexistent/probare_missing_z3_bin")),
        (None, false)
    );
}

#[test]
fn test_manifest_override_version_and_sha256() {
    let _guard = ENV_LOCK.write().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new("manifest_override");
    let fake_z3 =
        dir.write_exec_script("z3", &mock_z3_script("Z3 version 4.8.12 - 64 bit", "unsat"));
    let actual_sha = require_ok(compute_file_sha256_hex(&fake_z3));

    let cfg = SolverConfig {
        kind: SolverKind::Z3,
        binary_path: fake_z3.clone(),
        timeout: Duration::from_secs(2),
        extra_args: Vec::new(),
    };

    // 1. Version-only override approves the custom version and replaces built-in list.
    let version_manifest = dir.write_file(
        "version_only.manifest",
        "# custom solver manifest\n\nz3|Z3 version 4.8.12\n",
    );
    {
        let _env = EnvGuard::set_manifest(&version_manifest);
        assert!(is_version_approved("z3", "Z3 version 4.8.12 - 64 bit"));
        assert!(!is_version_approved("z3", "Z3 version 5.1.0 - 64 bit"));
        assert_eq!(
            require_ok(run_solver(&cfg, "(check-sat)")),
            SolverAnswer::Unsat
        );
        assert_eq!(
            get_solver_version_info(&fake_z3),
            (Some("Z3 version 4.8.12 - 64 bit".to_string()), true)
        );
    }

    // 2. Version + matching SHA-256 approves and executes.
    let sha_match_manifest = dir.write_file(
        "sha_match.manifest",
        &format!("z3|Z3 version 4.8.12|{actual_sha}\n"),
    );
    {
        let _env = EnvGuard::set_manifest(&sha_match_manifest);
        // Without a binary path, SHA-256-pinned entries fail closed in version-only check.
        assert!(!is_version_approved("z3", "Z3 version 4.8.12 - 64 bit"));
        assert_eq!(
            require_ok(run_solver(&cfg, "(check-sat)")),
            SolverAnswer::Unsat
        );
        assert_eq!(
            get_solver_version_info(&fake_z3),
            (Some("Z3 version 4.8.12 - 64 bit".to_string()), true)
        );
    }

    // 3. Version + mismatched SHA-256 fails closed as UnapprovedVersion.
    let wrong_sha = "0".repeat(64);
    let sha_mismatch_manifest = dir.write_file(
        "sha_mismatch.manifest",
        &format!("z3|Z3 version 4.8.12|{wrong_sha}\n"),
    );
    {
        let _env = EnvGuard::set_manifest(&sha_mismatch_manifest);
        assert_eq!(
            require_ok(run_solver(&cfg, "(check-sat)")),
            SolverAnswer::UnapprovedVersion
        );
        assert_eq!(
            get_solver_version_info(&fake_z3),
            (Some("Z3 version 4.8.12 - 64 bit".to_string()), false)
        );
    }
}

#[test]
fn test_manifest_override_fail_closed_on_missing_empty_or_invalid() {
    let _guard = ENV_LOCK.write().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new("manifest_fail_closed");
    let approved_mock_z3 =
        dir.write_exec_script("z3", &mock_z3_script("Z3 version 5.1.0 - 64 bit", "unsat"));

    let cfg = SolverConfig {
        kind: SolverKind::Z3,
        binary_path: approved_mock_z3,
        timeout: Duration::from_secs(2),
        extra_args: Vec::new(),
    };

    // Unreadable/missing manifest path fails closed (does NOT fall back to built-in list).
    {
        let _env = EnvGuard::set_manifest(Path::new("/nonexistent/probare_missing.manifest"));
        assert!(!is_version_approved("z3", "Z3 version 5.1.0 - 64 bit"));
        assert_eq!(
            require_ok(run_solver(&cfg, "(check-sat)")),
            SolverAnswer::UnapprovedVersion
        );
    }

    // Empty, comment-only, and malformed manifest files all fail closed.
    let invalid_manifests = [
        ("empty.manifest", ""),
        ("comments.manifest", "# comment only\n   \n"),
        ("missing_pipe.manifest", "z3 Z3 version 5.1.0\n"),
        ("empty_version.manifest", "z3|\n"),
        ("bad_sha.manifest", "z3|Z3 version 5.1.0|not_a_sha256\n"),
        ("too_many_fields.manifest", "z3|Z3 version 5.1.0|a|b\n"),
    ];
    for (filename, contents) in invalid_manifests {
        assert!(
            parse_manifest_entries(contents).is_err(),
            "expected parse error for {filename}"
        );
        let p = dir.write_file(filename, contents);
        let _env = EnvGuard::set_manifest(&p);
        assert!(
            !is_version_approved("z3", "Z3 version 5.1.0 - 64 bit"),
            "expected fail-closed is_version_approved for {filename}"
        );
        assert_eq!(
            require_ok(run_solver(&cfg, "(check-sat)")),
            SolverAnswer::UnapprovedVersion,
            "expected fail-closed run_solver for {filename}"
        );
    }
}

#[test]
fn test_solver_answer_to_core_exhaustive() {
    use probare_core::SolverResult as SR;
    assert_eq!(SolverAnswer::Unsat.to_core(), SR::Unsat);
    assert_eq!(
        SolverAnswer::Sat(Model::default()).to_core(),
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
    assert_eq!(
        parse_answer("unsat\n", "", Some(0), false),
        SolverAnswer::Unsat
    );
    assert_eq!(
        parse_answer("; comment\nunsat\n", "", Some(0), false),
        SolverAnswer::Unsat
    );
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
    let config = SolverConfig::custom(
        "/bin/sh",
        Duration::from_secs(5),
        vec!["-c".to_string(), "cat /dev/zero".to_string()],
    );
    let result = require_ok(run_solver(&config, "(check-sat)"));
    assert_eq!(result, SolverAnswer::Crash);
}

#[test]
fn test_unsat_substring_in_comments_or_errors_rejected() {
    let stdout = "sat\n(model ...)\n; note: unsat is not here\n";
    let answer = parse_answer(stdout, "", Some(0), false);
    assert_ne!(answer, SolverAnswer::Unsat);

    let stdout_with_unsat_word = "syntax error\nsomething unsat inside text\n";
    let answer2 = parse_answer(stdout_with_unsat_word, "", Some(0), false);
    assert_ne!(answer2, SolverAnswer::Unsat);
}

#[test]
fn test_version_check_rejects_mismatched_version() {
    let list: &[(&str, &str)] = &[("z3", "Z3 version 5.1.0")];
    assert!(!is_version_approved_in(list, "z3", "Z3 version 4.8.8"));
}

#[test]
fn test_parse_z3_let_compressed_array_model() {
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
    let _guard = ENV_LOCK.read().unwrap_or_else(|e| e.into_inner());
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
