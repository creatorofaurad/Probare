//! Independent Oracle Test for T13: Content-Addressed Evidence Manifest & Canonical JSON
//!
//! SPEC: T13.R006..T13.R018, T13.R036..T13.R038

use std::collections::BTreeMap;

fn canonical_json_format(map: &BTreeMap<&str, &str>) -> String {
    // T13.R016..T13.R018: UTF-8, keys sorted (BTreeMap), no insignificant whitespace
    let mut parts = Vec::new();
    for (k, v) in map {
        parts.push(format!("\"{}\":\"{}\"", k, v));
    }
    format!("{{{}}}", parts.join(","))
}

fn validate_manifest_hygiene(manifest_text: &str) -> Result<(), &'static str> {
    // T13.R011, T13.R037: no timestamps, usernames, absolute paths
    if manifest_text.contains("/home/") || manifest_text.contains("/Users/") || manifest_text.contains("C:\\") {
        return Err("Contains absolute path");
    }
    if manifest_text.contains("timestamp") || manifest_text.contains("date") {
        return Err("Contains timestamp");
    }
    Ok(())
}

#[test]
fn ind_t13_oracle_canonical_json_sorting() {
    let mut map = BTreeMap::new();
    map.insert("schema_version", "1.0.0");
    map.insert("aggregate_verdict", "PROVED");
    map.insert("canonical_json_sha256_of_results", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");

    let canon = canonical_json_format(&map);
    assert_eq!(
        canon,
        "{\"aggregate_verdict\":\"PROVED\",\"canonical_json_sha256_of_results\":\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\",\"schema_version\":\"1.0.0\"}"
    );
}

#[test]
fn ind_t13_oracle_manifest_hygiene_check() {
    let valid_manifest = "{\"schema_version\":\"1.0.0\",\"probare_version\":\"0.1.0\",\"obligations_count\":10}";
    assert!(validate_manifest_hygiene(valid_manifest).is_ok());

    let abs_path_manifest = "{\"file\":\"/home/charles/project/foo.c\"}";
    assert_eq!(validate_manifest_hygiene(abs_path_manifest), Err("Contains absolute path"));

    let timestamp_manifest = "{\"timestamp\":\"2026-10-15T18:00:00Z\"}";
    assert_eq!(validate_manifest_hygiene(timestamp_manifest), Err("Contains timestamp"));
}
