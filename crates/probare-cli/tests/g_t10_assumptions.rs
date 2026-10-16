//! Red tests for T10: Environment Assumptions CLI integration
//!
//! SPEC: T10.R001..T10.R042

use std::process::Command;
use std::env;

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
