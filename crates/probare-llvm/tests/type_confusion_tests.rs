//! Primitive 3 conformance & mutation killer suite: Type Confusion + CFI
//! (`type_graph.rs`) across all 10 `conformance-c/type_confusion/` C targets.

use std::path::{Path, PathBuf};
use std::process::Command;

use probare_llvm::{build_type_graph, parse_module, verify_ll};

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
fn test_type_confusion_conformance_all_10_cases() {
    let dir = workspace_root()
        .join("conformance-c")
        .join("type_confusion");
    let expected_cases: &[(&str, &str)] = &[
        ("001_container_of_wrong_type.c", "refuted"),
        ("002_list_head_confusion.c", "refuted"),
        ("003_union_type_confusion.c", "refuted"),
        ("004_vtable_corruption.c", "refuted"),
        ("005_mach_port_kotype.c", "refuted"),
        ("006_fn_ptr_cast.c", "refuted"),
        ("007_computed_offset.c", "unknown"),
        ("008_correct_container_of.c", "proved"),
        ("009_nested_container.c", "refuted"),
        ("010_usb_device_confusion.c", "refuted"),
    ];

    for &(file_name, expected) in expected_cases {
        let c_file = dir.join(file_name);
        assert!(c_file.is_file(), "missing {}", c_file.display());
        let ll_ir = compile_c_to_ll(&c_file);
        let rep = verify_ll(&ll_ir);
        assert_eq!(
            rep.outcome.code(),
            expected,
            "type_confusion case '{file_name}' expected '{expected}', got '{}' ({rep:#?})",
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
                "type_confusion case '{file_name}' refutation must be replay-confirmed: {rep:#?}"
            );
        }
    }
}

#[test]
fn test_build_type_graph_extracts_struct_hierarchy_and_field_index() {
    let dir = workspace_root()
        .join("conformance-c")
        .join("type_confusion");
    let ll = compile_c_to_ll(&dir.join("001_container_of_wrong_type.c"));
    let module = match parse_module(&ll) {
        Ok(m) => m,
        Err(e) => panic!("parse_module failed: {e}"),
    };
    let tg = build_type_graph(&module);
    assert!(
        tg.types.len() >= 3,
        "expected >= 3 structs, got {:?}",
        tg.types
    );
    assert_eq!(tg.resolve_struct_id("list_head"), Some(1));
    assert_eq!(tg.resolve_struct_id("type_a"), Some(2));
    assert_eq!(tg.resolve_struct_id("type_b"), Some(3));
}
