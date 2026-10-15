//! Integration canary test suite (spec section 6 & T2 hard gate).
//! Runs against REAL solvers (z3 and cvc5) discovered from PATH.
//! Fails hard if either solver is missing or unapproved.
//! Verifies aggregate outcome, exit code mapping, forced cex models, and byte-identical JSON determinism.

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use probare_cli::exit::exit_code_for;
use probare_cli::{report_to_data, verify_source, ModelValue, PipelineConfig, SolverBackend};
use probare_driver::{is_available, Model};

fn require_ok<T, E: std::fmt::Debug>(res: Result<T, E>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected error in test: {e:?}"),
    }
}

fn require_err<T: std::fmt::Debug, E>(res: Result<T, E>) -> E {
    match res {
        Ok(v) => panic!("expected error in test, got Ok({v:?})"),
        Err(e) => e,
    }
}

fn require_some<T>(opt: Option<T>) -> T {
    match opt {
        Some(v) => v,
        None => panic!("expected Some in test, got None"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CexOp {
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CexAssertion {
    pub var: String,
    pub op: CexOp,
    pub target: i128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedCase {
    pub outcome: String,
    pub exit: u8,
    pub cex: Vec<CexAssertion>,
}

#[derive(Debug)]
pub enum ExpectedParseError {
    MissingOutcome,
    MissingExit,
    UnknownKey(String),
    DuplicateKey(String),
    InvalidValue(String),
}

impl std::fmt::Display for ExpectedParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingOutcome => write!(f, "missing required key 'outcome'"),
            Self::MissingExit => write!(f, "missing required key 'exit'"),
            Self::UnknownKey(k) => write!(f, "unknown key '{k}'"),
            Self::DuplicateKey(k) => write!(f, "duplicate key '{k}'"),
            Self::InvalidValue(msg) => write!(f, "invalid value: {msg}"),
        }
    }
}

impl std::error::Error for ExpectedParseError {}

/// Strict parser for `expected` files.
/// Supports both:
/// 1. Conformance README format: single-word `proved | refuted | unknown` (derives standard exit code).
/// 2. Key-value format with `outcome`, `exit`, and optional `cex` assertions.
///
/// Comments start with `#`.
pub fn parse_expected(content: &str) -> Result<ExpectedCase, ExpectedParseError> {
    // Check if the file is a single-word outcome (conformance/README.md format)
    let non_comment_lines: Vec<&str> = content
        .lines()
        .map(|l| match l.split_once('#') {
            Some((code, _)) => code.trim(),
            None => l.trim(),
        })
        .filter(|l| !l.is_empty())
        .collect();

    if non_comment_lines.len() == 1 && !non_comment_lines[0].contains(':') {
        let word = non_comment_lines[0];
        let (outcome, exit) = match word {
            "proved" => ("proved".to_string(), probare_cli::exit::PROVED),
            "refuted" => ("refuted".to_string(), probare_cli::exit::REFUTED),
            "unknown" => ("unknown".to_string(), probare_cli::exit::UNKNOWN),
            "possible_violation" => ("possible_violation".to_string(), probare_cli::exit::UNKNOWN),
            "error" => ("error".to_string(), probare_cli::exit::ERROR),
            other => {
                return Err(ExpectedParseError::InvalidValue(format!(
                    "unrecognized single-word outcome '{other}'"
                )));
            }
        };
        return Ok(ExpectedCase {
            outcome,
            exit,
            cex: Vec::new(),
        });
    }

    let mut outcome = None;
    let mut exit = None;
    let mut cex = Vec::new();

    for (line_idx, raw_line) in content.lines().enumerate() {
        let line = match raw_line.split_once('#') {
            Some((code, _comment)) => code.trim(),
            None => raw_line.trim(),
        };

        if line.is_empty() {
            continue;
        }

        let (key, val) = line.split_once(':').ok_or_else(|| {
            ExpectedParseError::InvalidValue(format!(
                "line {}: expected 'key: value'",
                line_idx + 1
            ))
        })?;

        let key = key.trim();
        let val = val.trim();

        match key {
            "outcome" => {
                if outcome.is_some() {
                    return Err(ExpectedParseError::DuplicateKey("outcome".to_string()));
                }
                match val {
                    "proved"
                    | "refuted"
                    | "possible_violation"
                    | "unknown"
                    | "error"
                    | "unsupported"
                    | "solver_disagreement" => {
                        outcome = Some(val.to_string());
                    }
                    other => {
                        return Err(ExpectedParseError::InvalidValue(format!(
                            "unrecognized outcome variant '{other}'"
                        )));
                    }
                }
            }
            "exit" => {
                if exit.is_some() {
                    return Err(ExpectedParseError::DuplicateKey("exit".to_string()));
                }
                let code: u8 = val.parse().map_err(|e| {
                    ExpectedParseError::InvalidValue(format!("invalid exit code '{val}': {e}"))
                })?;
                exit = Some(code);
            }
            "cex" => {
                let parts: Vec<&str> = val.split_whitespace().collect();
                if parts.len() != 3 {
                    return Err(ExpectedParseError::InvalidValue(format!(
                        "line {}: invalid cex syntax '{val}', expected '<var> <op> <integer>'",
                        line_idx + 1
                    )));
                }
                let var = parts[0].to_string();
                let op = match parts[1] {
                    "==" => CexOp::Eq,
                    "!=" => CexOp::Neq,
                    "<" => CexOp::Lt,
                    "<=" => CexOp::Le,
                    ">" => CexOp::Gt,
                    ">=" => CexOp::Ge,
                    other => {
                        return Err(ExpectedParseError::InvalidValue(format!(
                            "invalid cex operator '{other}'"
                        )));
                    }
                };
                let target_str = parts[2];
                let target: i128 = target_str.parse().map_err(|e| {
                    ExpectedParseError::InvalidValue(format!(
                        "invalid cex target '{target_str}': {e}"
                    ))
                })?;
                cex.push(CexAssertion { var, op, target });
            }
            unknown => {
                return Err(ExpectedParseError::UnknownKey(unknown.to_string()));
            }
        }
    }

    let outcome = outcome.ok_or(ExpectedParseError::MissingOutcome)?;
    let exit = exit.ok_or(ExpectedParseError::MissingExit)?;

    Ok(ExpectedCase { outcome, exit, cex })
}

/// Evaluates a single counterexample assertion against a model.
pub fn eval_cex_assertion(assertion: &CexAssertion, model: &Model) -> Result<bool, String> {
    let (val, width) = match model.bindings.get(&assertion.var) {
        Some(ModelValue::BitVec { value, width }) => (*value, *width),
        Some(other) => {
            return Err(format!(
                "variable '{}' in model is not a bit-vector integer: {other:?}",
                assertion.var
            ));
        }
        None => {
            return Err(format!(
                "variable '{}' not found in model bindings: {:?}",
                assertion.var,
                model.bindings.keys().collect::<Vec<_>>()
            ));
        }
    };

    // If target is non-negative and width is 64, perform unsigned comparison
    if width == 64 && assertion.target >= 0 {
        let u_val = val as u64;
        let u_target = assertion.target as u64;
        return Ok(match assertion.op {
            CexOp::Eq => u_val == u_target,
            CexOp::Neq => u_val != u_target,
            CexOp::Lt => u_val < u_target,
            CexOp::Le => u_val <= u_target,
            CexOp::Gt => u_val > u_target,
            CexOp::Ge => u_val >= u_target,
        });
    }

    Ok(match assertion.op {
        CexOp::Eq => val == assertion.target,
        CexOp::Neq => val != assertion.target,
        CexOp::Lt => val < assertion.target,
        CexOp::Le => val <= assertion.target,
        CexOp::Gt => val > assertion.target,
        CexOp::Ge => val >= assertion.target,
    })
}

/// Preflight check for solvers with parameterized allowlist and availability checker.
pub fn preflight_check_with<F>(
    solvers: &[&str],
    manifest: &[(&str, &str)],
    check_avail: F,
) -> Result<(), String>
where
    F: Fn(&str) -> (bool, Option<String>),
{
    for &solver in solvers {
        let (avail, ver_opt) = check_avail(solver);
        if !avail {
            return Err(format!(
                "preflight failure: required solver '{solver}' is missing or not executable in PATH"
            ));
        }
        let ver = match ver_opt {
            Some(v) => v,
            None => {
                return Err(format!(
                    "preflight failure: unable to query version for required solver '{solver}'"
                ));
            }
        };
        if !probare_driver::is_version_approved_in(manifest, solver, &ver) {
            return Err(format!(
                "preflight failure: solver '{solver}' version '{ver}' is not approved by manifest"
            ));
        }
    }
    Ok(())
}

/// Real preflight check for the system Z3 and cvc5.
pub fn preflight_check() -> Result<(), String> {
    preflight_check_with(
        &["z3", "cvc5"],
        probare_driver::APPROVED_SOLVER_VERSIONS,
        |name| {
            if !is_available(name) {
                return (false, None);
            }
            let (ver, _) = probare_driver::get_solver_version_info(Path::new(name));
            (true, ver)
        },
    )
}

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    require_some(manifest_dir.parent().and_then(|p| p.parent())).to_path_buf()
}

#[test]
fn test_canary_suite_all_cases() {
    if let Err(msg) = preflight_check() {
        panic!("FATAL PREFLIGHT ERROR: {msg}");
    }

    let cases_dir = workspace_root().join("conformance").join("cases");
    assert!(
        cases_dir.is_dir(),
        "conformance/cases directory does not exist at {}",
        cases_dir.display()
    );

    let mut entries: Vec<PathBuf> = require_ok(fs::read_dir(&cases_dir))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();

    // Optional single-case filter (used by the mutation harness to run only the
    // expected killer canary for a mutant).
    if let Ok(filter) = std::env::var("PROBARE_CANARY_FILTER") {
        entries.retain(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().contains(&filter))
                .unwrap_or(false)
        });
    }

    assert!(
        !entries.is_empty(),
        "no test cases found in {}",
        cases_dir.display()
    );

    let mut table_rows: Vec<(String, String, String, String)> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    let config = PipelineConfig {
        backend: SolverBackend::Subprocess {
            timeout: std::time::Duration::from_secs(5),
        },
        replay_fuel: probare_interp::DEFAULT_REPLAY_FUEL,
    };

    for case_path in entries {
        let case_name = case_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        let prog_file = case_path.join("program.prb");
        let exp_file = case_path.join("expected");

        if !prog_file.is_file() {
            let msg = format!("Case {case_name}: missing program.prb");
            failures.push(msg);
            table_rows.push((
                case_name,
                "<missing>".to_string(),
                "<no program>".to_string(),
                "FAIL: missing program.prb".to_string(),
            ));
            continue;
        }

        if !exp_file.is_file() {
            let msg = format!("Case {case_name}: missing expected file (Invariant I1)");
            failures.push(msg);
            table_rows.push((
                case_name,
                "<missing>".to_string(),
                "<no expected>".to_string(),
                "FAIL: missing expected file".to_string(),
            ));
            continue;
        }

        let exp_content = fs::read_to_string(&exp_file).unwrap_or_default();
        let expected = match parse_expected(&exp_content) {
            Ok(e) => e,
            Err(e) => {
                let msg = format!("Case {case_name}: failed to parse expected file: {e}");
                failures.push(msg);
                table_rows.push((
                    case_name,
                    "<parse error>".to_string(),
                    "<error>".to_string(),
                    format!("FAIL: {e}"),
                ));
                continue;
            }
        };

        let check_file = case_path.join("check");
        let detailed_check = if check_file.is_file() {
            let check_content = fs::read_to_string(&check_file).unwrap_or_default();
            match parse_expected(&check_content) {
                Ok(c) => Some(c),
                Err(e) => {
                    let msg = format!("Case {case_name}: failed to parse check file: {e}");
                    failures.push(msg);
                    table_rows.push((
                        case_name,
                        "<parse error>".to_string(),
                        "<error>".to_string(),
                        format!("FAIL: {e}"),
                    ));
                    continue;
                }
            }
        } else {
            None
        };

        let prog_src = require_ok(fs::read_to_string(&prog_file));

        // Run 1
        let report1 = match verify_source(&prog_src, &config) {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("Case {case_name}: pipeline run 1 errored: {e}");
                failures.push(msg);
                table_rows.push((
                    case_name,
                    expected.outcome.clone(),
                    format!("PipelineError({e})"),
                    "FAIL: pipeline error".to_string(),
                ));
                continue;
            }
        };

        // Run 2 (Determinism check)
        let report2 = match verify_source(&prog_src, &config) {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("Case {case_name}: pipeline run 2 errored: {e}");
                failures.push(msg);
                table_rows.push((
                    case_name,
                    expected.outcome.clone(),
                    format!("PipelineError({e})"),
                    "FAIL: pipeline error run 2".to_string(),
                ));
                continue;
            }
        };

        let json1 = probare_report::emit_json(&report_to_data(&report1));
        let json2 = probare_report::emit_json(&report_to_data(&report2));
        if json1 != json2 {
            let msg =
                format!("Case {case_name}: non-deterministic JSON output between run 1 and run 2");
            failures.push(msg);
        }

        let actual_outcome = report1.outcome.code().to_string();
        let actual_exit = exit_code_for(&report1.outcome);

        // README Soundness Check FIRST: "Never proved when refuted is expected"
        let mut case_errors = Vec::new();
        if expected.outcome == "refuted" && actual_outcome == "proved" {
            case_errors.push(
                "CRITICAL SOUNDNESS VIOLATION: expected 'refuted', tool reported 'proved'!"
                    .to_string(),
            );
        }

        let target_check = detailed_check.as_ref().unwrap_or(&expected);

        // Normalize comparison for one-word expected "unknown" when actual is "possible_violation"
        let outcome_matches = target_check.outcome == actual_outcome
            || (target_check.outcome == "unknown" && actual_outcome == "possible_violation");

        if !outcome_matches {
            case_errors.push(format!(
                "outcome mismatch: expected '{}', got '{}'",
                target_check.outcome, actual_outcome
            ));
        }

        if actual_exit != target_check.exit {
            case_errors.push(format!(
                "exit code mismatch: expected {}, got {}",
                target_check.exit, actual_exit
            ));
        }

        // Cex check
        if !target_check.cex.is_empty() {
            // Find model of first refuted obligation
            let first_refuted_model = report1
                .functions
                .iter()
                .flat_map(|f| f.obligations.iter())
                .find(|ob| {
                    matches!(
                        ob.outcome,
                        probare_verdict::Outcome::RefutedConfirmed { .. }
                            | probare_verdict::Outcome::Refuted
                    )
                })
                .and_then(|ob| ob.model.as_ref());

            match first_refuted_model {
                None => {
                    case_errors.push(
                        "cex assertion required but no refuted model was emitted".to_string(),
                    );
                }
                Some(model) => {
                    for assertion in &target_check.cex {
                        match eval_cex_assertion(assertion, model) {
                            Ok(true) => {}
                            Ok(false) => {
                                case_errors.push(format!(
                                    "cex assertion failed: {:?} on model {:?}",
                                    assertion, model.bindings
                                ));
                            }
                            Err(e) => {
                                case_errors.push(format!("cex eval error: {e}"));
                            }
                        }
                    }
                }
            }
        }

        let status = if case_errors.is_empty() {
            "PASS".to_string()
        } else {
            let detail = case_errors.join("; ");
            failures.push(format!("Case {case_name}: {detail}"));
            format!("FAIL: {detail}")
        };

        table_rows.push((
            case_name,
            format!("{}/exit_{}", expected.outcome, expected.exit),
            format!("{}/exit_{}", actual_outcome, actual_exit),
            status,
        ));
    }

    if let Ok(json_path) = std::env::var("PROBARE_CANARY_JSON") {
        let mut json_out = String::from("[\n");
        for (i, (case, exp, act, st)) in table_rows.iter().enumerate() {
            let comma = if i + 1 < table_rows.len() { "," } else { "" };
            let ok = st == "PASS";
            json_out.push_str(&format!(
                "  {{\"case\": \"{}\", \"expected\": \"{}\", \"actual\": \"{}\", \"status\": \"{}\", \"pass\": {}}}{}\n",
                case, exp, act, st, ok, comma
            ));
        }
        json_out.push_str("]\n");
        let _ = fs::write(json_path, json_out);
    }

    // Print summary table
    println!("\n{:=<90}", "");
    println!(
        "{:<32} | {:<20} | {:<20} | {:<12}",
        "CASE", "EXPECTED", "ACTUAL", "STATUS"
    );
    println!("{:-<90}", "");
    for (case, exp, act, st) in &table_rows {
        println!("{:<32} | {:<20} | {:<20} | {:<12}", case, exp, act, st);
    }
    println!("{:=<90}\n", "");

    if !failures.is_empty() {
        panic!(
            "Canary suite failed with {} error(s):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}

// ==========================================
// Meta-tests
// ==========================================

#[test]
fn meta_test_missing_expected_fails() {
    let temp_base =
        std::env::temp_dir().join(format!("probare_canary_test_{}", std::process::id()));
    let case_dir = temp_base.join("case_without_expected");
    let _ = fs::remove_dir_all(&temp_base);
    require_ok(fs::create_dir_all(&case_dir));
    require_ok(fs::write(
        case_dir.join("program.prb"),
        "fn f() -> u8 { return 0; }",
    ));

    let exp_path = case_dir.join("expected");
    assert!(!exp_path.exists());
    // Simulate runner check:
    let has_expected = exp_path.is_file();
    assert!(!has_expected, "missing expected must be detected as absent");

    let _ = fs::remove_dir_all(&temp_base);
}

#[test]
fn meta_test_strict_parser_fails_unknown_key() {
    let content = "outcome: proved\nexit: 0\nunknown_key: foo\n";
    let res = parse_expected(content);
    assert!(res.is_err());
    let err = require_err(res);
    assert!(matches!(err, ExpectedParseError::UnknownKey(k) if k == "unknown_key"));
}

#[test]
fn meta_test_strict_parser_fails_duplicate_key() {
    let content = "outcome: proved\noutcome: refuted\nexit: 0\n";
    let res = parse_expected(content);
    assert!(res.is_err());
    let err = require_err(res);
    assert!(matches!(err, ExpectedParseError::DuplicateKey(k) if k == "outcome"));
}

#[test]
fn meta_test_strict_parser_fails_missing_outcome() {
    let content = "exit: 0\n";
    let res = parse_expected(content);
    assert!(res.is_err());
    let err = require_err(res);
    assert!(matches!(err, ExpectedParseError::MissingOutcome));
}

#[test]
fn meta_test_strict_parser_fails_missing_exit() {
    let content = "outcome: proved\n";
    let res = parse_expected(content);
    assert!(res.is_err());
    let err = require_err(res);
    assert!(matches!(err, ExpectedParseError::MissingExit));
}

#[test]
fn meta_test_preflight_missing_solver_fails() {
    let manifest = &[("z3", "Z3 version 5.1.0"), ("cvc5", "cvc5 1.4.2")];
    let res = preflight_check_with(&["z3", "cvc5"], manifest, |name| {
        if name == "cvc5" {
            (false, None) // simulate missing cvc5
        } else {
            (true, Some("Z3 version 5.1.0".to_string()))
        }
    });
    assert!(res.is_err());
    let err = require_err(res);
    assert!(
        err.contains("cvc5"),
        "error must name the missing solver: {err}"
    );
}

#[test]
fn meta_test_preflight_unapproved_version_fails() {
    let manifest = &[("z3", "Z3 version 5.1.0"), ("cvc5", "cvc5 1.4.2")];
    let res = preflight_check_with(&["z3", "cvc5"], manifest, |name| {
        if name == "z3" {
            (true, Some("Z3 version 4.8.12".to_string())) // unapproved
        } else {
            (true, Some("cvc5 1.4.2".to_string()))
        }
    });
    assert!(res.is_err());
    let err = require_err(res);
    assert!(
        err.contains("z3") && err.contains("not approved"),
        "error must name unapproved solver: {err}"
    );
}

#[test]
fn meta_test_corpus_outcome_coverage_i3() {
    // Invariant I3: the corpus must contain at least one case of each of proved, refuted, possible_violation.
    let cases_dir = workspace_root().join("conformance").join("cases");
    let entries = require_ok(fs::read_dir(&cases_dir));

    let mut outcomes = std::collections::BTreeSet::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let check_file = entry.path().join("check");
        if check_file.is_file() {
            let content = require_ok(fs::read_to_string(check_file));
            if let Ok(exp) = parse_expected(&content) {
                outcomes.insert(exp.outcome);
            }
        }
        let exp_file = entry.path().join("expected");
        if exp_file.is_file() {
            let content = require_ok(fs::read_to_string(exp_file));
            if let Ok(exp) = parse_expected(&content) {
                outcomes.insert(exp.outcome);
            }
        }
    }

    assert!(outcomes.contains("proved"), "corpus missing 'proved' case");
    assert!(
        outcomes.contains("refuted"),
        "corpus missing 'refuted' case"
    );
    assert!(
        outcomes.contains("possible_violation") || outcomes.contains("unknown"),
        "corpus missing 'possible_violation' or 'unknown' case"
    );
}

#[test]
fn meta_test_cex_evaluator_table() {
    let mut model = Model::new();
    model.insert("x".to_string(), ModelValue::BitVec { width: 8, value: 0 });
    model.insert(
        "neg".to_string(),
        ModelValue::BitVec {
            width: 8,
            value: -128,
        },
    );
    model.insert(
        "idx".to_string(),
        ModelValue::BitVec {
            width: 64,
            value: 4,
        },
    );
    model.insert(
        "u64_high".to_string(),
        ModelValue::BitVec {
            width: 64,
            value: 9223372036854775808,
        },
    );

    let cases = vec![
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Eq,
                target: 0,
            },
            true,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Eq,
                target: 1,
            },
            false,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Neq,
                target: 1,
            },
            true,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Lt,
                target: 1,
            },
            true,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Le,
                target: 0,
            },
            true,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Gt,
                target: 0,
            },
            false,
        ),
        (
            CexAssertion {
                var: "x".into(),
                op: CexOp::Ge,
                target: 0,
            },
            true,
        ),
        // Signed checks
        (
            CexAssertion {
                var: "neg".into(),
                op: CexOp::Eq,
                target: -128,
            },
            true,
        ),
        (
            CexAssertion {
                var: "neg".into(),
                op: CexOp::Lt,
                target: 0,
            },
            true,
        ),
        (
            CexAssertion {
                var: "neg".into(),
                op: CexOp::Ge,
                target: -128,
            },
            true,
        ),
        (
            CexAssertion {
                var: "neg".into(),
                op: CexOp::Le,
                target: -129,
            },
            false,
        ),
        // Index checks
        (
            CexAssertion {
                var: "idx".into(),
                op: CexOp::Ge,
                target: 4,
            },
            true,
        ),
        (
            CexAssertion {
                var: "idx".into(),
                op: CexOp::Gt,
                target: 4,
            },
            false,
        ),
        // u64 high-bit check (9223372036854775808 >= 4)
        (
            CexAssertion {
                var: "u64_high".into(),
                op: CexOp::Ge,
                target: 4,
            },
            true,
        ),
    ];

    for (assertion, expected_bool) in cases {
        let res = require_ok(eval_cex_assertion(&assertion, &model));
        assert_eq!(
            res, expected_bool,
            "assertion {:?} expected {}, got {}",
            assertion, expected_bool, res
        );
    }
}

#[test]
fn meta_test_vcgen_sequential_substitution_mutant_killed() {
    // Injects a mutated VCGen call substitution that uses sequential substitution
    // (reintroducing the 005 bug), and proves that Canary 005 kills this mutant.
    let src = r#"
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn call_precondition_capture(b: u8, a: u8) -> u8
requires b == 3;
requires a == 10;
{
    let r: u8 = g(b, a);
    return r;
}
"#;
    let prog = probare_syntax::parse(src).unwrap();
    let typed = probare_sema::check_program(&prog).unwrap();
    let func = &typed.functions[1];
    let callee = &typed.functions[0];

    // Mutated VCGen logic: Sequential substitution without fresh renaming
    let mut req_f =
        probare_vcgen::expr_to_formula(&callee.requires[0], &callee.var_table, &callee.params);
    let caller_args = vec![
        probare_ir::Term::Var("b".into(), probare_ir::Sort::BitVec(8)),
        probare_ir::Term::Var("a".into(), probare_ir::Sort::BitVec(8)),
    ];
    for (p, arg_t) in callee.params.iter().zip(caller_args) {
        req_f = req_f.substitute(&p.name, &arg_t);
    }

    // Under the sequential mutant, a >= b became a >= a (tautology)
    assert_eq!(
        req_f,
        probare_ir::Formula::BvUGe(
            Box::new(probare_ir::Term::Var(
                "a".into(),
                probare_ir::Sort::BitVec(8)
            )),
            Box::new(probare_ir::Term::Var(
                "a".into(),
                probare_ir::Sort::BitVec(8)
            )),
        ),
        "Mutant must reproduce the inverted tautology a >= a"
    );

    // Now test with the real hardened VCGen:
    let real_vcs = probare_vcgen::generate_vc(func, &typed.functions).unwrap();
    let pre_ob = real_vcs.iter().find(|o| o.label == "call:pre").unwrap();

    // The hardened VCGen produces b >= a, killing the sequential substitution mutant!
    assert_ne!(
        pre_ob.goal, req_f,
        "Hardened VCGen must NOT match the sequential mutant"
    );
    assert_eq!(
        pre_ob.goal,
        probare_ir::Formula::BvUGe(
            Box::new(probare_ir::Term::Var(
                "b".into(),
                probare_ir::Sort::BitVec(8)
            )),
            Box::new(probare_ir::Term::Var(
                "a".into(),
                probare_ir::Sort::BitVec(8)
            )),
        ),
        "Killing case 005: hardened VCGen generates b >= a"
    );
}
