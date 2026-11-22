//! Primitive 1 conformance & mutation killer suite: Hostile Shared-Memory
//! Double-Fetch (TOCTOU) across all 10 `conformance-c/double_fetch/` C targets.

use std::path::{Path, PathBuf};
use std::process::Command;

use probare_llvm::{classify_regions, parse_module, verify_ll, RegionClass};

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
fn test_double_fetch_conformance_all_10_cases() {
    let dir = workspace_root().join("conformance-c").join("double_fetch");
    let expected_cases: &[(&str, &str)] = &[
        ("001_volatile_double_read.c", "refuted"),
        ("002_user_ptr_double_read.c", "refuted"),
        ("003_read_once_double_fetch.c", "refuted"),
        ("004_dma_ring_double_read.c", "refuted"),
        ("005_copy_once_fix.c", "proved"),
        ("006_mmio_register_double_read.c", "refuted"),
        ("007_smp_load_acquire.c", "refuted"),
        ("008_implicit_user_cast.c", "refuted"),
        ("009_locked_shared_region.c", "proved"),
        ("010_mixed_shared_private.c", "refuted"),
    ];

    for &(file_name, expected) in expected_cases {
        let c_file = dir.join(file_name);
        assert!(c_file.is_file(), "missing {}", c_file.display());
        let ll_ir = compile_c_to_ll(&c_file);
        let rep = verify_ll(&ll_ir);
        assert_eq!(
            rep.outcome.code(),
            expected,
            "double_fetch case '{file_name}' expected '{expected}', got '{}' ({rep:#?})",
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
                "double_fetch case '{file_name}' refutation must be replay-confirmed: {rep:#?}"
            );
        }
    }
}

#[test]
fn test_classify_regions_identifies_all_shared_classes() {
    let dir = workspace_root().join("conformance-c").join("double_fetch");
    let check_class: &[(&str, RegionClass)] = &[
        ("001_volatile_double_read.c", RegionClass::Volatile),
        ("002_user_ptr_double_read.c", RegionClass::User),
        ("004_dma_ring_double_read.c", RegionClass::Dma),
        ("006_mmio_register_double_read.c", RegionClass::Mmio),
        ("008_implicit_user_cast.c", RegionClass::User),
    ];

    for &(fname, expected_cls) in check_class {
        let ll = compile_c_to_ll(&dir.join(fname));
        let module = match parse_module(&ll) {
            Ok(m) => m,
            Err(e) => panic!("parse_module failed for {fname}: {e}"),
        };
        let rmap = classify_regions(&module);
        assert!(
            rmap.regions.iter().any(|(_, c)| *c == expected_cls),
            "expected {expected_cls:?} in classify_regions({fname}), got {:?}",
            rmap.regions
        );
    }
}
