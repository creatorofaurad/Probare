//! CASTLE-C250 C frontend acceptance gate: 250/250 parse + structural IR parity vs clang.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_c_frontend::{
    compile_c_to_llvm_ir, measure_llvm_ir_structure, PreprocConfig, StructuralMetrics,
};

pub const CASTLE_FILES: usize = 250;
pub const MAX_IR_DELTA_PCT: f64 = 0.48;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn clang_metrics(c_file: &Path, fallback_inc: &Path) -> Result<StructuralMetrics, String> {
    let out = Command::new("clang")
        .args([
            "-O0",
            "-Xclang",
            "-disable-O0-optnone",
            "-fno-builtin",
            "-fno-discard-value-names",
            "-Wno-error",
            "-Wno-implicit-function-declaration",
            "-Wno-int-conversion",
            "-Wno-incompatible-pointer-types",
            "-DBUFSIZ=128",
            "-DPATH_MAX=128",
            "-isystem",
            &fallback_inc.to_string_lossy(),
            "-S",
            "-emit-llvm",
            &c_file.to_string_lossy(),
            "-o",
            "-",
        ])
        .output()
        .map_err(|e| format!("failed to invoke clang: {e}"))?;
    if !out.status.success() {
        return Err(format!("clang failed on {}", c_file.display()));
    }
    Ok(measure_llvm_ir_structure(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

#[test]
fn castle_c250_gate() {
    let root = workspace_root();
    let corpus_dir = root.join("targets/castle-meta/datasets/CASTLE-C250");
    let fallback_inc = root.join("targets/castle/shim/fallback_include");
    assert!(corpus_dir.is_dir(), "CASTLE-C250 corpus missing");

    let mut c_files: Vec<PathBuf> = fs::read_dir(&corpus_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("c"))
        .collect();
    c_files.sort();
    assert_eq!(c_files.len(), CASTLE_FILES, "250 CASTLE files required");

    let mut cfg = PreprocConfig::linux_x86_64();
    cfg.include_dirs.push(fallback_inc.clone());
    cfg.defines.insert("BUFSIZ".into(), "128".into());
    cfg.defines.insert("PATH_MAX".into(), "128".into());

    let mut parsed = 0usize;
    let mut our_fns = 0usize;
    let mut clang_fns = 0usize;
    let mut our_bbs = 0usize;
    let mut clang_bbs = 0usize;
    let mut our_insts = 0usize;
    let mut clang_insts = 0usize;

    for c_path in &c_files {
        let fname = c_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let src = fs::read_to_string(c_path).unwrap();
        let lowered = compile_c_to_llvm_ir(&src, &fname, &cfg)
            .unwrap_or_else(|e| panic!("parse/lower failed on {fname}: {e}"));
        let cm = clang_metrics(c_path, &fallback_inc).unwrap();

        parsed += 1;
        our_fns += lowered.metrics.function_count();
        clang_fns += cm.function_count();
        our_bbs += lowered.metrics.total_basic_blocks();
        clang_bbs += cm.total_basic_blocks();
        our_insts += lowered.metrics.total_instructions();
        clang_insts += cm.total_instructions();
    }

    assert_eq!(parsed, CASTLE_FILES, "250/250 must parse");
    assert_eq!(our_fns, clang_fns, "function count must match clang 100%");
    let fn_delta = ((our_fns as f64 - clang_fns as f64).abs() / clang_fns.max(1) as f64) * 100.0;
    let bb_delta = ((our_bbs as f64 - clang_bbs as f64).abs() / clang_bbs.max(1) as f64) * 100.0;
    let inst_delta =
        ((our_insts as f64 - clang_insts as f64).abs() / clang_insts.max(1) as f64) * 100.0;
    assert!(fn_delta <= MAX_IR_DELTA_PCT, "fn delta {fn_delta:.2}% > {MAX_IR_DELTA_PCT}%");
    assert!(bb_delta <= 5.0, "bb delta {bb_delta:.2}% > 5.0%");
    assert!(inst_delta <= 5.0, "inst delta {inst_delta:.2}% > 5.0%");
}
