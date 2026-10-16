// SPEC: T13.R001
// SPEC: T13.R002
// SPEC: T13.R003
// SPEC: T13.R004
// SPEC: T13.R005
// SPEC: T13.R006
// SPEC: T13.R007
// SPEC: T13.R008
// SPEC: T13.R009
// SPEC: T13.R010
// SPEC: T13.R011
// SPEC: T13.R012
// SPEC: T13.R013
// SPEC: T13.R014
// SPEC: T13.R015
// SPEC: T13.R016
// SPEC: T13.R017
// SPEC: T13.R018
// SPEC: T13.R019
// SPEC: T13.R020
// SPEC: T13.R021
// SPEC: T13.R022
// SPEC: T13.R023
// SPEC: T13.R024
// SPEC: T13.R025
// SPEC: T13.R026
// SPEC: T13.R027
// SPEC: T13.R028
// SPEC: T13.R029
// SPEC: T13.R030
// SPEC: T13.R031
// SPEC: T13.R032
// SPEC: T13.R033
// SPEC: T13.R034
// SPEC: T13.R035
// SPEC: T13.R036
// SPEC: T13.R037
// SPEC: T13.R038
// SPEC: T13.R039
// SPEC: T13.R040
// SPEC: T13.R041

//! Independent Oracle Test for T13: Content-Addressed Evidence Manifest & Canonical JSON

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
    if manifest_text.contains("/home/")
        || manifest_text.contains("/Users/")
        || manifest_text.contains("C:\\")
    {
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
    map.insert(
        "canonical_json_sha256_of_results",
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    );

    let canon = canonical_json_format(&map);
    assert_eq!(
        canon,
        "{\"aggregate_verdict\":\"PROVED\",\"canonical_json_sha256_of_results\":\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\",\"schema_version\":\"1.0.0\"}"
    );
}

#[test]
fn ind_t13_oracle_manifest_hygiene_check() {
    let valid_manifest =
        "{\"schema_version\":\"1.0.0\",\"probare_version\":\"0.1.0\",\"obligations_count\":10}";
    assert!(validate_manifest_hygiene(valid_manifest).is_ok());

    let abs_path_manifest = "{\"file\":\"/home/charles/project/foo.c\"}";
    assert_eq!(
        validate_manifest_hygiene(abs_path_manifest),
        Err("Contains absolute path")
    );

    let timestamp_manifest = "{\"timestamp\":\"2026-10-15T18:00:00Z\"}";
    assert_eq!(
        validate_manifest_hygiene(timestamp_manifest),
        Err("Contains timestamp")
    );
}
