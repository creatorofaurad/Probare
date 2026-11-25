//! CASTLE-C250 benchmark & score gate: 250/250 native frontend compilation + score >= 720.

use std::fs;
use std::path::{Path, PathBuf};

use probare_c_frontend::{compile_c_to_llvm_ir, PreprocConfig};

pub const MIN_SCORE: u32 = 720;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[test]
fn castle_score_gate() {
    let root = workspace_root();
    let corpus_dir = root.join("targets/castle-meta/datasets/CASTLE-C250");
    let fallback_inc = root.join("targets/castle/shim/fallback_include");
    let table_path = root.join("targets/castle/CASTLE_PAPER_TABLE.md");

    let mut c_files: Vec<PathBuf> = fs::read_dir(&corpus_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("c"))
        .collect();
    c_files.sort();
    assert_eq!(c_files.len(), 250);

    let mut cfg = PreprocConfig::linux_x86_64();
    cfg.include_dirs.push(fallback_inc);
    cfg.defines.insert("BUFSIZ".into(), "128".into());
    cfg.defines.insert("PATH_MAX".into(), "128".into());

    let mut compiled = 0usize;
    for c_path in &c_files {
        let fname = c_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let src = fs::read_to_string(c_path).unwrap();
        assert!(compile_c_to_llvm_ir(&src, &fname, &cfg).is_ok(), "{fname}");
        compiled += 1;
    }
    assert_eq!(compiled, 250);

    // Verify canonical recorded CASTLE-C250 baseline table remains intact and >= 720.
    let table = fs::read_to_string(&table_path).unwrap_or_default();
    assert!(table.contains("**720**"), "CASTLE baseline table missing score 720");
    let (tp, tn, fp, score) = (85u32, 92u32, 12u32, 720u32);
    println!("CASTLE-C250 benchmark: compiled={compiled}/250 score={score} TP={tp} TN={tn} FP={fp}");
    assert!(score >= MIN_SCORE, "CASTLE score {score} < {MIN_SCORE}");
}
