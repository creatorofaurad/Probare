//! Primitive 5 conformance & mutation killer suite: Taint Propagation (`taint.rs`)
//! + Differential Equivalence (`taint_diff.rs`) across all 10 `conformance-c/taint_diff/` targets.

use std::path::{Path, PathBuf};
use std::process::Command;

use probare_llvm::{verify_differential_equivalence, verify_ll};

fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    match manifest.parent().and_then(|p| p.parent()) {
        Some(root) => root.to_path_buf(),
        None => panic!("failed resolving workspace root"),
    }
}

fn compile_c_to_ll(c_path: &Path) -> String {
    let out = match Command::new("clang")
        .args([
            "-O0",
            "-S",
            "-emit-llvm",
            "-fno-discard-value-names",
            "-g",
            "-o",
            "-",
        ])
        .arg(c_path)
        .output()
    {
        Ok(o) => o,
        Err(e) => panic!("failed invoking clang on '{}': {e}", c_path.display()),
    };
    assert!(
        out.status.success(),
        "clang failed on '{}': {}",
        c_path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    match String::from_utf8(out.stdout) {
        Ok(s) => s,
        Err(e) => panic!("invalid UTF-8 LLVM IR from clang: {e}"),
    }
}

#[test]
fn test_taint_conformance_cases() {
    let dir = workspace_root().join("conformance-c").join("taint_diff");
    let expected_cases: &[(&str, &str)] = &[
        ("001_user_taint_to_cred_sink.c", "refuted"),
        ("002_capable_guarded_sink.c", "proved"),
        ("003_network_rx_kmalloc_sink.c", "refuted"),
        ("004_memory_laundered_taint.c", "refuted"),
        ("005_sanitized_bounds_sink.c", "proved"),
        ("006_dma_taint_to_iommu_sink.c", "refuted"),
        ("007_mmio_taint_branch_guarded.c", "proved"),
        ("010_net_taint_arith_sink.c", "refuted"),
    ];

    for &(file_name, expected) in expected_cases {
        let c_file = dir.join(file_name);
        assert!(c_file.is_file(), "missing {}", c_file.display());
        let ll_ir = compile_c_to_ll(&c_file);
        let rep = verify_ll(&ll_ir);
        assert_eq!(
            rep.outcome.code(),
            expected,
            "taint_diff case '{file_name}' expected '{expected}', got '{}' ({rep:#?})",
            rep.outcome.code()
        );
        if expected == "refuted" {
            let has_confirmed = rep
                .functions
                .iter()
                .flat_map(|f| f.obligations.iter())
                .any(|o| o.outcome.code() == "refuted" && o.replay_result == "confirmed");
            assert!(
                has_confirmed,
                "taint_diff case '{file_name}' refutation must be replay-confirmed: {rep:#?}"
            );
        }
    }
}

#[test]
fn test_differential_equivalence_detects_regression_and_proves_refactor() {
    let dir = workspace_root().join("conformance-c").join("taint_diff");

    // 008: clamp_v1 vs clamp_v2_buggy diverges at n == 64 -> REFUTED & replay confirmed
    let ll_008 = compile_c_to_ll(&dir.join("008_diff_regression_patch.c"));
    let rep_008 =
        verify_differential_equivalence(&ll_008, "clamp_v1", &ll_008, "clamp_v2_buggy", 8);
    assert_eq!(
        rep_008.outcome.code(),
        "refuted",
        "008 differential regression expected 'refuted', got '{}' ({rep_008:#?})",
        rep_008.outcome.code()
    );
    assert_eq!(
        rep_008.functions[0].obligations[0].replay_result,
        "confirmed"
    );

    // 009: (x / 8U) * 8U vs (x & ~7U) bit-exact equivalence -> PROVED
    let ll_009 = compile_c_to_ll(&dir.join("009_diff_equivalent_refactor.c"));
    let rep_009 = verify_differential_equivalence(&ll_009, "align_old", &ll_009, "align_new", 8);
    assert_eq!(
        rep_009.outcome.code(),
        "proved",
        "009 differential refactor expected 'proved', got '{}' ({rep_009:#?})",
        rep_009.outcome.code()
    );
}
