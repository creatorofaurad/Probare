//! Unit & integration tests for `probare_fuzz::seeds`.

use std::path::{Path, PathBuf};

use probare_fuzz::map::{build_map, BlockVerdict, ProbareMap, VerdictStatus};
use probare_fuzz::seeds::{
    extract_input_array_bytes, parse_smt_u128, synthesize_seeds, synthesize_seeds_mut,
    MIN_SEED_BYTES,
};

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn test_extract_input_array_bytes_and_smt_literals() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(parse_smt_u128("#x41"), Some(0x41));
    assert_eq!(parse_smt_u128("#b1010"), Some(10));
    assert_eq!(parse_smt_u128("(_ bv255 8)"), Some(255));
    assert_eq!(parse_smt_u128("true"), Some(1));

    let bracket_model = "((input [0] #x41) (input [1] #x42) (input [3] #x7f))";
    let extracted = extract_input_array_bytes(bracket_model).ok_or("expected extracted bytes")?;
    assert!(extracted.len() >= MIN_SEED_BYTES);
    assert_eq!(extracted[0], 0x41);
    assert_eq!(extracted[1], 0x42);
    assert_eq!(extracted[2], 0x00);
    assert_eq!(extracted[3], 0x7f);

    let store_model = "(model (define-fun input () (Array (_ BitVec 8) (_ BitVec 8)) (store (store ((as const (Array (_ BitVec 8) (_ BitVec 8))) #x00) #x00 #xde) #x01 #xad)))";
    let store_bytes = extract_input_array_bytes(store_model).ok_or("expected store bytes")?;
    assert_eq!(store_bytes[0], 0xde);
    assert_eq!(store_bytes[1], 0xad);
    Ok(())
}

#[tokio::test]
async fn test_seeds_synthesize_for_unknown_blocks_and_upgrade_unsat(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let target = fixture_path("oob_and_ext.ll");
    let mut map = build_map(&target.to_string_lossy(), "vulnerable_with_ext", 2).await?;

    // Inject a synthetic UNKNOWN block whose constraint is actually UNSAT (simulating race condition)
    let race_block_id = 999u32;
    map.unknown_block_ids.push(race_block_id);
    map.blocks.push(BlockVerdict {
        block_id: race_block_id,
        block_label: "synthetic_unsat_race".to_string(),
        func_name: "vulnerable_with_ext".to_string(),
        line_hint: None,
        verdict: VerdictStatus::Unknown,
        reason: "race_test".to_string(),
        is_terminal: true,
        path_constraint: Some("(set-logic QF_ABV)\n(assert false)\n(check-sat)\n".to_string()),
        counterexample: None,
        guard_description: None,
    });
    map.total_blocks = map.blocks.len();

    let seeds_dir = dir.path().join("seeds");
    let seeds = synthesize_seeds_mut(&mut map, &seeds_dir).await?;
    assert!(!seeds.is_empty());
    assert!(seeds_dir.join("seeds_manifest.json").is_file());

    for s in &seeds {
        let p = seeds_dir.join(format!("seed_{:04}.bin", s.block_id));
        assert!(
            p.is_file(),
            "expected 4-digit padded seed file {}",
            p.display()
        );
    }

    assert!(
        !map.unknown_block_ids.contains(&race_block_id)
            && map.pruned_block_ids.contains(&race_block_id),
        "UNSAT path discovered during seed synthesis must upgrade from UNKNOWN to PROVED"
    );

    // Verify fallback seed generation when a map has zero UNKNOWN blocks
    let empty_map = ProbareMap {
        target_file: "empty.ll".to_string(),
        resolved_ll_path: "empty.ll".to_string(),
        function: "empty_fn".to_string(),
        k_bound: 1,
        params: Vec::new(),
        symbolic_vars: Vec::new(),
        total_blocks: 0,
        pruned_block_ids: Vec::new(),
        unknown_block_ids: Vec::new(),
        refuted_block_ids: Vec::new(),
        blocks: Vec::new(),
    };
    let fb_dir = dir.path().join("fallback_seeds");
    let fb_seeds = synthesize_seeds(&empty_map, &fb_dir).await?;
    assert_eq!(fb_seeds.len(), 1);
    assert!(fb_dir.join("seed_0000.bin").is_file());
    Ok(())
}
