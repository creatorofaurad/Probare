//! C-path conformance test (playbook T5): the ten spike functions.
//!
//! Iterates `conformance-c/cases/` and verifies each `program.ll` against its
//! `expected` one-word verdict and, when present, its `check` obligation kind.
//! Runs against the REAL solvers (z3 and cvc5).

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

use probare_driver::is_available;

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

#[test]
// SPEC: T5.R019
// SPEC: T5.R010
fn test_c_path_conformance_cases() {
    for solver in ["z3", "cvc5"] {
        assert!(
            is_available(solver),
            "required solver '{solver}' is not available in PATH"
        );
    }

    let cases_dir = workspace_root().join("conformance-c").join("cases");
    assert!(cases_dir.is_dir(), "missing {}", cases_dir.display());

    let mut entries: Vec<PathBuf> = fs::read_dir(&cases_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();

    assert!(!entries.is_empty(), "no conformance-c cases found");

    let mut failures = Vec::new();

    for case in &entries {
        let name = case.file_name().unwrap().to_string_lossy().to_string();
        let ll_file = case.join("program.ll");
        let expected_file = case.join("expected");
        let check_file = case.join("check");

        let ll_src = match fs::read_to_string(&ll_file) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("{name}: cannot read program.ll: {e}"));
                continue;
            }
        };
        let expected = match fs::read_to_string(&expected_file) {
            Ok(s) => s.trim().to_string(),
            Err(e) => {
                failures.push(format!("{name}: cannot read expected: {e}"));
                continue;
            }
        };
        let expected_kind = match fs::read_to_string(&check_file) {
            Ok(s) => {
                let t = s.trim().to_string();
                if t.is_empty() {
                    None
                } else {
                    Some(t)
                }
            }
            Err(_) => None,
        };

        // Run twice for determinism.
        let r1 = probare_llvm::verify_ll(&ll_src);
        let r2 = probare_llvm::verify_ll(&ll_src);
        if r1 != r2 {
            failures.push(format!("{name}: non-deterministic report between runs"));
        }

        let actual = r1.outcome.code();
        if actual != expected {
            failures.push(format!(
                "{name}: expected outcome '{expected}', got '{actual}'"
            ));
        }

        if let Some(kind) = &expected_kind {
            let has_kind = r1
                .functions
                .iter()
                .flat_map(|f| f.obligations.iter())
                .any(|o| o.kind == *kind);
            if !has_kind {
                failures.push(format!("{name}: expected an obligation of kind '{kind}'"));
            }
        }
    }

    if !failures.is_empty() {
        panic!(
            "C-path conformance failed with {} error(s):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
