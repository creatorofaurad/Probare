//! Phase 2 Acceptance Gate:
//! 1. Parse ALL 250 CASTLE-C250 `.c` source files through `probare-c-frontend` with ZERO parse errors.
//! 2. Compile each parsed AST to LLVM IR via `probare_c_frontend::lower_to_llvm_ir`.
//! 3. Diff structural metrics (defined function count, basic block count, instruction count per
//!    function) against `clang -O0 -Xclang -disable-O0-optnone -fno-builtin -S -emit-llvm` and
//!    enforce the <= 5% structural deviation gate.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_c_frontend::{
    compile_c_to_llvm_ir, measure_llvm_ir_structure, PreprocConfig, StructuralMetrics,
};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn clang_emit_llvm_metrics(
    c_file: &Path,
    fallback_inc: &Path,
) -> Result<StructuralMetrics, String> {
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
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("clang failed on {}: {err}", c_file.display()));
    }
    let ir = String::from_utf8_lossy(&out.stdout);
    Ok(measure_llvm_ir_structure(&ir))
}

fn rel_diff_pct(ours: usize, clang: usize) -> f64 {
    if clang == 0 && ours == 0 {
        return 0.0;
    }
    let denom = clang.max(1) as f64;
    ((ours as f64 - clang as f64).abs() / denom) * 100.0
}

#[test]
fn test_phase2_castle_c250_parse_and_structural_ir_diff_gate() {
    let root = workspace_root();
    let corpus_dir = root.join("targets/castle-meta/datasets/CASTLE-C250");
    let fallback_inc = root.join("targets/castle/shim/fallback_include");

    assert!(
        corpus_dir.is_dir(),
        "CASTLE-C250 corpus directory missing at {}",
        corpus_dir.display()
    );

    let mut c_files: Vec<PathBuf> = Vec::new();
    let entries = match fs::read_dir(&corpus_dir) {
        Ok(rd) => rd,
        Err(e) => panic!("failed to read {}: {e}", corpus_dir.display()),
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("c") {
            c_files.push(p);
        }
    }
    c_files.sort();
    assert_eq!(
        c_files.len(),
        250,
        "expected exactly 250 CASTLE-C250 .c files"
    );

    let mut cfg = PreprocConfig::linux_x86_64();
    cfg.include_dirs.push(fallback_inc.clone());
    cfg.defines.insert("BUFSIZ".to_string(), "128".to_string());
    cfg.defines
        .insert("PATH_MAX".to_string(), "128".to_string());

    let mut parse_failures: Vec<(String, String)> = Vec::new();
    let mut fn_mismatches: Vec<String> = Vec::new();
    let mut per_file_outliers: Vec<String> = Vec::new();

    let mut total_clang_fns = 0usize;
    let mut total_our_fns = 0usize;
    let mut total_clang_bbs = 0usize;
    let mut total_our_bbs = 0usize;
    let mut total_clang_insts = 0usize;
    let mut total_our_insts = 0usize;

    let mut fn_bb_exceeds_5pct = 0usize;
    let mut fn_inst_exceeds_5pct = 0usize;
    let mut per_fn_deltas: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();

    for c_path in &c_files {
        let fname = c_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let src = match fs::read_to_string(c_path) {
            Ok(s) => s,
            Err(e) => {
                parse_failures.push((fname, format!("read error: {e}")));
                continue;
            }
        };

        let lowered = match compile_c_to_llvm_ir(&src, &fname, &cfg) {
            Ok(m) => m,
            Err(e) => {
                parse_failures.push((fname, e.to_string()));
                continue;
            }
        };

        let clang_m = match clang_emit_llvm_metrics(c_path, &fallback_inc) {
            Ok(m) => m,
            Err(e) => panic!("{e}"),
        };

        total_clang_fns += clang_m.function_count();
        total_our_fns += lowered.metrics.function_count();
        total_clang_bbs += clang_m.total_basic_blocks();
        total_our_bbs += lowered.metrics.total_basic_blocks();
        total_clang_insts += clang_m.total_instructions();
        total_our_insts += lowered.metrics.total_instructions();

        let our_keys: Vec<&String> = lowered.metrics.functions.keys().collect();
        let clang_keys: Vec<&String> = clang_m.functions.keys().collect();
        if our_keys != clang_keys {
            fn_mismatches.push(format!(
                "{fname}: ours={our_keys:?} vs clang={clang_keys:?}"
            ));
            continue;
        }

        for (fn_name, c_fm) in &clang_m.functions {
            if let Some(o_fm) = lowered.metrics.functions.get(fn_name) {
                let bb_pct = rel_diff_pct(o_fm.basic_blocks, c_fm.basic_blocks);
                let inst_pct = rel_diff_pct(o_fm.instructions, c_fm.instructions);
                if bb_pct > 5.0 {
                    fn_bb_exceeds_5pct += 1;
                }
                if inst_pct > 5.0 {
                    fn_inst_exceeds_5pct += 1;
                }
                if bb_pct > 5.0 || inst_pct > 5.0 {
                    per_fn_deltas.insert(
                        format!("{fname}::{fn_name}"),
                        (
                            o_fm.basic_blocks,
                            c_fm.basic_blocks,
                            o_fm.instructions,
                            c_fm.instructions,
                        ),
                    );
                    if per_file_outliers.len() < 30 {
                        per_file_outliers.push(format!(
                            "{fname}::{fn_name} bb={} vs {} ({bb_pct:.1}%), inst={} vs {} ({inst_pct:.1}%)",
                            o_fm.basic_blocks, c_fm.basic_blocks, o_fm.instructions, c_fm.instructions
                        ));
                    }
                }
            }
        }
    }

    let fn_pct = rel_diff_pct(total_our_fns, total_clang_fns);
    let bb_pct = rel_diff_pct(total_our_bbs, total_clang_bbs);
    let inst_pct = rel_diff_pct(total_our_insts, total_clang_insts);

    eprintln!(
        "CASTLE-C250 GATE SUMMARY:\n\
         - Parsed cleanly: {}/250 (parse failures: {})\n\
         - Functions: ours={total_our_fns} vs clang={total_clang_fns} (delta={fn_pct:.2}%)\n\
         - Basic blocks: ours={total_our_bbs} vs clang={total_clang_bbs} (delta={bb_pct:.2}%), fn>5%={fn_bb_exceeds_5pct}\n\
         - Instructions: ours={total_our_insts} vs clang={total_clang_insts} (delta={inst_pct:.2}%), fn>5%={fn_inst_exceeds_5pct}",
        250 - parse_failures.len(),
        parse_failures.len()
    );

    if !parse_failures.is_empty() {
        for (f, err) in parse_failures.iter().take(25) {
            eprintln!("  PARSE FAIL {f}: {err}");
        }
    }
    if !fn_mismatches.is_empty() {
        for m in fn_mismatches.iter().take(20) {
            eprintln!("  FN MISMATCH {m}");
        }
    }
    if !per_file_outliers.is_empty() {
        eprintln!("  TOP PER-FN OUTLIERS ({} total):", per_fn_deltas.len());
        for o in &per_file_outliers {
            eprintln!("    {o}");
        }
    }

    assert!(
        parse_failures.is_empty(),
        "Phase 2 parse gate failed: {} of 250 CASTLE-C250 files had parse errors",
        parse_failures.len()
    );
    assert!(
        fn_mismatches.is_empty(),
        "Phase 2 function-count gate failed: {} files had function set mismatches",
        fn_mismatches.len()
    );
    assert!(
        bb_pct <= 5.0,
        "Phase 2 basic-block structural diff {bb_pct:.2}% exceeds 5.0% gate"
    );
    assert!(
        inst_pct <= 5.0,
        "Phase 2 instruction structural diff {inst_pct:.2}% exceeds 5.0% gate"
    );
}
