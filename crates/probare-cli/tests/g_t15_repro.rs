//! Task T15: Reproduction bundle generation and validation.
//! SPEC: T15.R001..T15.R009

#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_cli::repro::{generate_repro_bundle, ReproBundleConfig, ReproError};
use std::fs;

#[test]
fn test_t15_repro_bundle_end_to_end_success() {
    let out_dir = std::env::temp_dir().join(format!("repro_bundle_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);

    let source_c = r#"
        int add_overflow(int a, int b) {
            return a + b;
        }
    "#;

    let harness_c = r#"
        #include <limits.h>
        int add_overflow(int a, int b);
        int main(void) {
            add_overflow(INT_MAX, 1);
            return 0;
        }
    "#;

    let config = ReproBundleConfig {
        label: "add_overflow:entry:1:AddNsw",
        kind: "AddNsw",
        source_c,
        harness_c,
        expected_msg: "signed integer overflow",
        is_confirmed: true,
    };

    let res = generate_repro_bundle(&config, &out_dir);
    assert!(
        res.is_ok(),
        "Reproduction bundle generation failed: {:?}",
        res
    );

    assert!(out_dir.join("README.md").exists());
    assert!(out_dir.join("source.c").exists());
    assert!(out_dir.join("harness.c").exists());
    assert!(out_dir.join("run.sh").exists());
    assert!(out_dir.join("expected.txt").exists());

    let exp_content =
        fs::read_to_string(out_dir.join("expected.txt")).expect("read expected.txt failed");
    assert_eq!(exp_content.trim(), "signed integer overflow");

    let _ = fs::remove_dir_all(&out_dir);
}

#[test]
fn test_t15_repro_refuses_unconfirmed_finding() {
    let out_dir =
        std::env::temp_dir().join(format!("repro_bundle_unconfirmed_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);

    let config = ReproBundleConfig {
        label: "func:entry:1:AddNsw",
        kind: "AddNsw",
        source_c: "int f() { return 0; }",
        harness_c: "int f(); int main() { return f(); }",
        expected_msg: "signed integer overflow",
        is_confirmed: false,
    };

    let res = generate_repro_bundle(&config, &out_dir);
    assert!(matches!(res, Err(ReproError::NotRefutedConfirmed(_))));
    assert!(!out_dir.exists());
}
