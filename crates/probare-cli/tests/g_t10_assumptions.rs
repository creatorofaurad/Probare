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
