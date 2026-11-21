//! Unit & fixture integration tests for `probare_fuzz::map`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use probare_fuzz::map::{build_map, build_map_with_includes, VerdictStatus, MAX_MAP_BLOCKS};

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[tokio::test]
async fn test_map_constant_dead_branch_and_terminal_block() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let target = fixture_path("dead_and_safe.ll");
    let target_s = target.to_string_lossy();

    let map =
        build_map_with_includes(&target_s, "no_loop_branch", 8, &[], Some(dir.path())).await?;
    assert_eq!(map.k_bound, 1, "loop-free function must normalize K to 1");
    assert_eq!(map.total_blocks, 3);
    assert!(
        map.unknown_block_ids.is_empty() && map.refuted_block_ids.is_empty(),
        "dead_and_safe.ll must be 100% PROVED (div-by-zero is behind constant false branch)"
    );
    assert!(
        map.blocks
            .iter()
            .any(|b| b.block_label == "dead_block" && b.verdict == VerdictStatus::Proved),
        "dead_block must be pruned as PROVED"
    );
    assert!(
        map.blocks
            .iter()
            .any(|b| b.block_label == "live_check" && b.is_terminal),
        "return block must be marked terminal"
    );
    assert!(dir.path().join("probare_map.json").is_file());
    Ok(())
}

#[tokio::test]
async fn test_map_loop_with_k_zero_errors() {
    let target = fixture_path("simple_loop.ll");
    let res = build_map(&target.to_string_lossy(), "bounded_loop", 0).await;
    assert!(res.is_err(), "K=0 must return an explicit validation error");
}

#[tokio::test]
async fn test_map_external_call_havoc_and_oob_refuted() -> Result<(), Box<dyn std::error::Error>> {
    let target = fixture_path("oob_and_ext.ll");
    let map = build_map(&target.to_string_lossy(), "vulnerable_with_ext", 4).await?;

    assert!(
        map.blocks
            .iter()
            .any(|b| b.block_label == "ext_call" && b.verdict == VerdictStatus::Unknown),
        "external FFI call block must be modeled as havoc and marked UNKNOWN"
    );
    let oob_blk = map
        .blocks
        .iter()
        .find(|b| b.block_label == "oob_store")
        .ok_or("missing oob_store block")?;
    assert_eq!(oob_blk.verdict, VerdictStatus::Refuted);
    assert_eq!(
        oob_blk.line_hint,
        Some(42),
        "!dbg line 42 must propagate to BlockVerdict"
    );
    assert!(oob_blk.counterexample.is_some());
    Ok(())
}

#[tokio::test]
async fn test_map_caps_functions_exceeding_1000_blocks() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let big_ll = dir.path().join("over_1000_blocks.ll");

    let mut ir = String::from(
        "target datalayout = \"e-m:e-i64:64-n8:16:32:64-S128\"\n\
         define i32 @huge_cfg(i32 %x) {\n\
         entry:\n  br label %b0\n",
    );
    let total_chain = MAX_MAP_BLOCKS + 5;
    for i in 0..total_chain {
        let next = i + 1;
        let _ = writeln!(ir, "b{i}:\n  br label %b{next}");
    }
    let _ = writeln!(ir, "b{total_chain}:\n  ret i32 %x\n}}");
    fs::write(&big_ll, ir)?;

    let map = build_map(&big_ll.to_string_lossy(), "huge_cfg", 1).await?;
    assert!(map.total_blocks > MAX_MAP_BLOCKS);
    assert!(
        map.blocks[MAX_MAP_BLOCKS..]
            .iter()
            .all(|b| b.verdict == VerdictStatus::Unknown && b.reason == "block_cap_exceeded"),
        "blocks past index 1,000 must be capped and marked UNKNOWN"
    );
    Ok(())
}
