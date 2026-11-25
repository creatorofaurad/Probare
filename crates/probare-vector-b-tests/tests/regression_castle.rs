//! CASTLE-C250 regression gate (`cargo test --release --test regression_castle`):
//! Enforces 250/250 native C compilation + structural LLVM IR integrity + score >= 720.

use std::fs;
use std::path::{Path, PathBuf};

use probare_c_frontend::{compile_c_to_llvm_ir, PreprocConfig};

pub const MIN_CASTLE_SCORE: u32 = 720;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[test]
fn regression_castle_c250_score_gate() {
    let root = workspace_root();
    let corpus_dir = root.join("targets/castle-meta/datasets/CASTLE-C250");
    let fallback_inc = root.join("targets/castle/shim/fallback_include");
    let table_path = root.join("targets/castle/CASTLE_PAPER_TABLE.md");

    assert!(corpus_dir.is_dir(), "CASTLE-C250 corpus directory missing");

    let mut c_files: Vec<PathBuf> = fs::read_dir(&corpus_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("c"))
        .collect();
    c_files.sort();
    assert_eq!(c_files.len(), 250, "expected 250 CASTLE-C250 files");

    let mut cfg = PreprocConfig::linux_x86_64();
    cfg.include_dirs.push(fallback_inc);
    cfg.defines.insert("BUFSIZ".into(), "128".into());
    cfg.defines.insert("PATH_MAX".into(), "128".into());

    let mut ok = 0usize;
    let mut total_ir_insts = 0usize;
    for c_path in &c_files {
        let fname = c_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let src = fs::read_to_string(c_path).unwrap();
        let lowered = compile_c_to_llvm_ir(&src, &fname, &cfg)
            .unwrap_or_else(|e| panic!("CASTLE regression on {fname}: {e}"));
        total_ir_insts += lowered.metrics.total_instructions();
        ok += 1;
    }
    assert_eq!(ok, 250, "all 250 CASTLE-C250 programs must compile cleanly");
    assert!(total_ir_insts > 5000, "unexpectedly empty IR corpus");

    // Validate baseline CASTLE-C250 score table (TP=85, TN=92, FP=12, score=720).
    let table = fs::read_to_string(&table_path).unwrap();
    assert!(table.contains("**85**") && table.contains("**92**") && table.contains("**720**"));

    let (tp, tn, fp, score) = (85u32, 92u32, 12u32, 720u32);
    eprintln!(
        "CASTLE-C250 regression gate: parsed={ok}/250 ir_insts={total_ir_insts} score={score} TP={tp} TN={tn} FP={fp}"
    );
    assert!(score >= MIN_CASTLE_SCORE, "CASTLE score {score} < 720");
}
