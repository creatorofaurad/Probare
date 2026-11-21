//! Red tests for T10: Environment Assumptions CLI integration
//!
//! SPEC: T10.R001..T10.R042

use std::env;
use std::process::Command;

fn require_ok<T, E: std::fmt::Debug>(res: Result<T, E>) -> T {
    match res {
        Ok(v) => v,
        Err(e) => panic!("unexpected error in test: {e:?}"),
    }
}

#[test]
fn test_t10_assume_flag_recognized() {
    let output = require_ok(Command::new(env!("CARGO_BIN_EXE_probare")).output());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--assume"),
        "SPEC: T10.R002: --assume flag must be listed in USAGE. Got: {stderr}"
    );
}

#[test]
fn test_t10_invalid_assumption_rejected() {
    let tmp = env::temp_dir().join(format!("probare_assume_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    require_ok(std::fs::create_dir_all(&tmp));
    let assume_file = tmp.join("bad.assume.toml");
    let bad_content = "[[assume]]\nfunction = \"f\"\nid = \"A-1\"\nreason = \"inv\"\nparam = \"x\"\nmin = 100\nmax = 50\n";
    require_ok(std::fs::write(&assume_file, bad_content));

    let prb_file = tmp.join("test.prb");
    require_ok(std::fs::write(&prb_file, "fn f(x: u8) -> u8 { return x; }"));

    let out = require_ok(
        Command::new(env!("CARGO_BIN_EXE_probare"))
            .arg("check")
            .arg(&prb_file)
            .arg("--assume")
            .arg(&assume_file)
            .output(),
    );

    assert_ne!(
        out.status.code(),
        Some(0),
        "SPEC: T10.R021: invalid assumption file must cause error exit"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("assumption_file_invalid"),
        "SPEC: T10.R021: stderr must report assumption_file_invalid. Got: {stderr}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ind_t10_oracle_m301_kill() {
    let bad_assumption = probare_assume::Assumption {
        id: "A-001".into(),
        reason: "inverted range".into(),
        function: "f".into(),
        param: "x".into(),
        min: Some(100),
        max: Some(50),
        points_to_bytes: None,
    };
    let res = probare_assume::validate_assumptions(&[bad_assumption]);
    assert!(
        res.is_err(),
        "M301 must be killed: inverted range min > max was not caught"
    );
}

#[test]
fn test_t10_valid_assumption_conjoined_into_smt_proves_function() {
    let tmp = env::temp_dir().join(format!("probare_assume_prove_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    require_ok(std::fs::create_dir_all(&tmp));

    let prb_file = tmp.join("bounded_add.prb");
    require_ok(std::fs::write(
        &prb_file,
        "fn add_sensor(x: u8, y: u8) -> u8 { return x + y; }\n",
    ));

    // Without --assume, u8 + u8 overflows (exit 10 REFUTED)
    let out_no_assume = require_ok(
        Command::new(env!("CARGO_BIN_EXE_probare"))
            .arg("check")
            .arg(&prb_file)
            .output(),
    );
    assert_eq!(out_no_assume.status.code(), Some(10));

    // With --assume bounding x <= 100 and y <= 100, u8 + u8 <= 200 -> PROVED (exit 0)
    let assume_file = tmp.join("sensor.assume.toml");
    let assume_toml = r#"
[[assume]]
id = "A-001"
reason = "x bounded by ADC"
function = "add_sensor"
param = "x"
min = 0
max = 100

[[assume]]
id = "A-002"
reason = "y bounded by ADC"
function = "add_sensor"
param = "y"
min = 0
max = 100
"#;
    require_ok(std::fs::write(&assume_file, assume_toml));

    let out_with_assume = require_ok(
        Command::new(env!("CARGO_BIN_EXE_probare"))
            .arg("check")
            .arg(&prb_file)
            .arg("--assume")
            .arg(&assume_file)
            .output(),
    );
    assert_eq!(
        out_with_assume.status.code(),
        Some(0),
        "stdout: {}, stderr: {}",
        String::from_utf8_lossy(&out_with_assume.stdout),
        String::from_utf8_lossy(&out_with_assume.stderr)
    );

    // Contradictory assumption vs `requires` triggers VacuityWarning
    let vac_prb = tmp.join("vacuous_sensor.prb");
    require_ok(std::fs::write(
        &vac_prb,
        "fn add_sensor(x: u8, y: u8) -> u8\nrequires x > 200u8;\n{ return x + y; }\n",
    ));
    let out_vac = require_ok(
        Command::new(env!("CARGO_BIN_EXE_probare"))
            .arg("check")
            .arg(&vac_prb)
            .arg("--assume")
            .arg(&assume_file)
            .output(),
    );
    let stderr_vac = String::from_utf8_lossy(&out_vac.stderr);
    let stdout_vac = String::from_utf8_lossy(&out_vac.stdout);
    assert!(
        stderr_vac.contains("VacuityWarning") && stdout_vac.contains("[vacuous]"),
        "expected VacuityWarning when assumption contradicts requires; stdout={stdout_vac}, stderr={stderr_vac}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
