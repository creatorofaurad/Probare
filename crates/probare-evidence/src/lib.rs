//! Content-addressed evidence generation, export, and verification.
//!
//! SPEC: T13.R001..T13.R041

pub mod canonical_json;
pub mod pch_bundle;
pub mod pch_v3;
pub mod sha256;
pub mod signer;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use canonical_json::{to_canonical_json, JsonValue};
use sha256::sha256_hex;

/// Error during evidence export or offline verification.
#[derive(Debug)]
pub enum EvidenceError {
    /// File system or I/O error.
    Io(std::io::Error),
    /// Hash mismatch in manifest or content files.
    HashMismatch {
        /// File path.
        path: String,
        /// Expected SHA-256 hash.
        expected: String,
        /// Actual computed SHA-256 hash.
        actual: String,
    },
    /// Missing required file in evidence directory.
    MissingFile(String),
    /// Tampered or unhygienic manifest.
    ManifestInvalid(String),
    /// Solver result discrepancy during replay.
    SolverDiscrepancy {
        /// Query file.
        query: String,
        /// Expected verdict from results.json.
        expected: String,
        /// Actual verdict from solver run.
        actual: String,
    },
}

impl From<std::io::Error> for EvidenceError {
    fn from(e: std::io::Error) -> Self {
        EvidenceError::Io(e)
    }
}

/// SMT Query Record for evidence pack.
#[derive(Debug, Clone)]
pub struct SmtRecord {
    /// Obligation or query label.
    pub label: String,
    /// SMT2 query script content.
    pub content: String,
    /// Solver outcome (e.g. "unsat", "sat", "unknown").
    pub outcome: String,
}

/// Verification Result Item for results.json.
#[derive(Debug, Clone)]
pub struct ResultItem {
    /// Function name.
    pub function: String,
    /// Obligation label.
    pub label: String,
    /// Verdict string (e.g. "proved", "refuted", "confirmed_bug", "possible_violation").
    pub verdict: String,
    /// Solver outcome.
    pub solver_outcome: String,
}

/// Content-addressed record for a sanitizer-confirmed reproducer bundle under `reproducers/`.
#[derive(Debug, Clone)]
pub struct ReproRecord {
    /// Target function name.
    pub function: String,
    /// Violated obligation canonical label.
    pub label: String,
    /// Relative path to `repro_<fn>.c` inside the evidence directory.
    pub repro_rel_path: String,
    /// Relative path to `run_repro.sh` inside the evidence directory.
    pub run_script_rel_path: String,
    /// Relative path to `crash.log` inside the evidence directory.
    pub crash_log_rel_path: String,
    /// Sanitizer classification (e.g. `"AddressSanitizer"`, `"UndefinedBehaviorSanitizer"`).
    pub sanitizer_kind: String,
}

/// Writes a hygienic, content-addressed `reproducers/reproducers.json` index into `out_dir`.
pub fn record_confirmed_reproducers(
    out_dir: &Path,
    reproducers: &[ReproRecord],
) -> Result<(), EvidenceError> {
    if reproducers.is_empty() {
        return Ok(());
    }
    let repro_dir = out_dir.join("reproducers");
    fs::create_dir_all(&repro_dir)?;

    let mut entries = Vec::with_capacity(reproducers.len());
    for r in reproducers {
        let mut obj = BTreeMap::new();
        obj.insert("function".to_string(), JsonValue::String(r.function.clone()));
        obj.insert("label".to_string(), JsonValue::String(r.label.clone()));
        obj.insert(
            "repro_path".to_string(),
            JsonValue::String(r.repro_rel_path.clone()),
        );
        obj.insert(
            "run_script_path".to_string(),
            JsonValue::String(r.run_script_rel_path.clone()),
        );
        obj.insert(
            "crash_log_path".to_string(),
            JsonValue::String(r.crash_log_rel_path.clone()),
        );
        obj.insert(
            "sanitizer_kind".to_string(),
            JsonValue::String(r.sanitizer_kind.clone()),
        );

        let full_repro = out_dir.join(&r.repro_rel_path);
        if let Ok(bytes) = fs::read(&full_repro) {
            obj.insert(
                "repro_sha256".to_string(),
                JsonValue::String(sha256_hex(&bytes)),
            );
        }
        let full_log = out_dir.join(&r.crash_log_rel_path);
        if let Ok(bytes) = fs::read(&full_log) {
            obj.insert(
                "crash_log_sha256".to_string(),
                JsonValue::String(sha256_hex(&bytes)),
            );
        }
        entries.push(JsonValue::Object(obj));
    }

    let mut root = BTreeMap::new();
    root.insert("confirmed_count".to_string(), JsonValue::Int(entries.len() as i64));
    root.insert("reproducers".to_string(), JsonValue::Array(entries));
    let json = to_canonical_json(&JsonValue::Object(root));
    fs::write(repro_dir.join("reproducers.json"), json.as_bytes())?;
    Ok(())
}

/// Exports verification evidence pack into target directory.
pub fn export_evidence(
    out_dir: &Path,
    source_path: &Path,
    source_content: &str,
    queries: &[SmtRecord],
    results: &[ResultItem],
    aggregate_verdict: &str,
) -> Result<(), EvidenceError> {
    fs::create_dir_all(out_dir)?;
    let inputs_dir = out_dir.join("inputs");
    let smt_dir = out_dir.join("smt");
    fs::create_dir_all(&inputs_dir)?;
    fs::create_dir_all(&smt_dir)?;

    // 1. Write input file named by sha256 hash
    let src_hash = sha256_hex(source_content.as_bytes());
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("prb");
    let input_rel_path = format!("inputs/{}.{}", src_hash, ext);
    fs::write(out_dir.join(&input_rel_path), source_content.as_bytes())?;

    // 2. Write SMT queries
    let mut file_entries: BTreeMap<String, String> = BTreeMap::new();
    file_entries.insert(input_rel_path, src_hash);

    for q in queries {
        let sanitized_label = q
            .label
            .replace(|c: char| !c.is_alphanumeric() && c != '_' && c != '-', "_");
        let smt_rel_path = format!("smt/{}.smt2", sanitized_label);
        fs::write(out_dir.join(&smt_rel_path), q.content.as_bytes())?;
        let q_hash = sha256_hex(q.content.as_bytes());
        file_entries.insert(smt_rel_path, q_hash);
    }

    // 3. Write results.json in canonical JSON
    let mut results_items = Vec::new();
    for r in results {
        let mut obj = BTreeMap::new();
        obj.insert(
            "function".to_string(),
            JsonValue::String(r.function.clone()),
        );
        obj.insert("label".to_string(), JsonValue::String(r.label.clone()));
        obj.insert(
            "solver_outcome".to_string(),
            JsonValue::String(r.solver_outcome.clone()),
        );
        obj.insert("verdict".to_string(), JsonValue::String(r.verdict.clone()));
        results_items.push(JsonValue::Object(obj));
    }
    let mut results_root = BTreeMap::new();
    results_root.insert(
        "aggregate_verdict".to_string(),
        JsonValue::String(aggregate_verdict.to_string()),
    );
    results_root.insert("obligations".to_string(), JsonValue::Array(results_items));
    let results_json = to_canonical_json(&JsonValue::Object(results_root));
    probare_core::mutant!(
        "M300",
        (), // buggy: skip writing results.json
        fs::write(out_dir.join("results.json"), results_json.as_bytes())?
    );

    let results_hash = sha256_hex(results_json.as_bytes());
    file_entries.insert("results.json".to_string(), results_hash.clone());

    // 4. Write manifest.json
    let mut files_arr = Vec::new();
    for (path_rel, hash) in file_entries {
        let mut f_obj = BTreeMap::new();
        f_obj.insert("path_relative".to_string(), JsonValue::String(path_rel));
        f_obj.insert("sha256".to_string(), JsonValue::String(hash));
        files_arr.push(JsonValue::Object(f_obj));
    }

    let mut manifest = BTreeMap::new();
    manifest.insert(
        "aggregate_verdict".to_string(),
        JsonValue::String(aggregate_verdict.to_string()),
    );
    manifest.insert(
        "canonical_json_sha256_of_results".to_string(),
        JsonValue::String(results_hash),
    );
    manifest.insert("files".to_string(), JsonValue::Array(files_arr));
    manifest.insert(
        "git_commit".to_string(),
        JsonValue::String("lane-base".to_string()),
    );
    manifest.insert(
        "obligations_count".to_string(),
        JsonValue::Int(results.len() as i64),
    );
    manifest.insert(
        "probare_version".to_string(),
        JsonValue::String("0.1.0".to_string()),
    );
    manifest.insert(
        "schema_version".to_string(),
        JsonValue::String("1.0.0".to_string()),
    );

    let manifest_json = to_canonical_json(&JsonValue::Object(manifest));
    fs::write(out_dir.join("manifest.json"), manifest_json.as_bytes())?;

    Ok(())
}

/// Offline verification of an evidence directory.
pub fn check_evidence(ev_dir: &Path) -> Result<(), EvidenceError> {
    let manifest_path = ev_dir.join("manifest.json");
    if !manifest_path.exists() {
        return Err(EvidenceError::MissingFile("manifest.json".to_string()));
    }
    let manifest_bytes = fs::read(&manifest_path)?;
    let manifest_str = String::from_utf8_lossy(&manifest_bytes);

    // SPEC: T13.R016: manifest must be valid canonical JSON without trailing bytes
    if manifest_str.ends_with(' ') || manifest_str.contains("  ") {
        return Err(EvidenceError::ManifestInvalid(
            "Manifest contains non-canonical whitespace".into(),
        ));
    }

    // Hygiene invariant: no absolute paths or timestamps
    if manifest_str.contains("/home/")
        || manifest_str.contains("/Users/")
        || manifest_str.contains("C:\\")
    {
        return Err(EvidenceError::ManifestInvalid(
            "Manifest contains absolute path".into(),
        ));
    }
    if manifest_str.contains("timestamp") || manifest_str.contains("date") {
        return Err(EvidenceError::ManifestInvalid(
            "Manifest contains timestamp".into(),
        ));
    }

    let results_path = ev_dir.join("results.json");
    if !results_path.exists() {
        return Err(EvidenceError::MissingFile("results.json".to_string()));
    }
    let results_bytes = fs::read(&results_path)?;
    let computed_results_hash = sha256_hex(&results_bytes);

    // Verify results hash
    if !manifest_str.contains(&computed_results_hash) {
        return Err(EvidenceError::HashMismatch {
            path: "results.json".into(),
            expected: "in_manifest".into(),
            actual: computed_results_hash,
        });
    }

    // Verify all files in inputs/ and smt/
    for sub in &["inputs", "smt"] {
        let d = ev_dir.join(sub);
        if d.exists() {
            for entry in fs::read_dir(d)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    let content = fs::read(&path)?;
                    let hash = sha256_hex(&content);
                    if !manifest_str.contains(&hash) {
                        return Err(EvidenceError::HashMismatch {
                            path: path.display().to_string(),
                            expected: "in_manifest".into(),
                            actual: hash,
                        });
                    }
                }
            }
        }
    }

    Ok(())
}
