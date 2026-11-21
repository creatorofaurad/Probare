//! `.pch` v2 cryptographic certificate emission and verification for `probare-fuzz`.
//!
//! Delegates to `probare_evidence::pch_bundle` and `probare_core::pch::PchHeaderV2`,
//! guaranteeing an identical 256-byte `LPCH` v2 binary header + `tar.gz` attachment
//! layout across `probare-evidence`, `probare-fuzz`, `probare-cli`, and `probare-verify`.

use std::path::Path;

use anyhow::Result;
use probare_core::pch::{PchBugType, PchHeaderV2, PchVerdict};
use probare_evidence::pch_bundle::{verify_pch_v2_bundle, write_pch_v2_bundle, PchBundleSpec};
use serde::{Deserialize, Serialize};

/// Input bundle parameters for sealing a `.pch` v2 certificate from `probare-fuzz`.
#[derive(Debug, Clone)]
pub struct FuzzPchRequest<'a> {
    /// Target source/IR filename.
    pub target_name: &'a str,
    /// Target function name.
    pub func_name: &'a str,
    /// Verification verdict (`Proved`, `Refuted`, or `Unknown`).
    pub verdict: PchVerdict,
    /// Bug classification string (`"NONE"` when `Proved` or `Unknown`).
    pub bug_label: &'a str,
    /// Source line number, if known.
    pub line: Option<u32>,
    /// Loop unrolling bound `K`.
    pub k_bound: u32,
    /// Textual LLVM IR (`target.ll`).
    pub ir_source: &'a str,
    /// SMT-LIB2 trace (`smt_trace.smt2`).
    pub smt_trace: &'a str,
    /// JSON report payload (`results.json`).
    pub results_json: &'a str,
    /// Standalone C crash reproducer (`exploit.c`), if `Refuted`.
    pub exploit_c_source: Option<&'a str>,
    /// Optional Ed25519 signing key file or hex hint.
    pub signing_key_hint: Option<&'a str>,
}

/// Summary returned after verifying a `.pch` v2 certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PchFuzzSummary {
    /// Path to the verified `.pch` file.
    pub pch_path: String,
    /// Exact `LPCH` v2 binary header size (`256` bytes).
    pub header_bytes: usize,
    /// Target source/IR name.
    pub target: String,
    /// Verified function name.
    pub function: String,
    /// Verdict string (`"PROVED"`, `"REFUTED"`, or `"UNKNOWN"`).
    pub verdict: String,
    /// Canonical bug type string (`"NONE"`, `"OOB_WRITE"`, `"DUP_FREE"`, etc.).
    pub bug_type: String,
    /// Source line (`0` if unknown).
    pub line: u32,
    /// Loop unrolling bound `K`.
    pub k_bound: u32,
    /// Hex-encoded Ed25519 verifying key.
    pub public_key_hex: String,
}

/// Emits a `.pch` v2 bundle (`256-byte LPCH header` + `tar.gz`) for any verdict.
pub fn emit_verdict_pch(req: &FuzzPchRequest<'_>, pch_path: &Path) -> Result<PchHeaderV2> {
    let bug_type = match req.verdict {
        PchVerdict::Proved | PchVerdict::Unknown => PchBugType::None,
        PchVerdict::Refuted => PchBugType::classify(req.bug_label),
    };

    let spec = PchBundleSpec {
        target_name: req.target_name,
        function_name: req.func_name,
        verdict: req.verdict,
        bug_type,
        line: req.line.unwrap_or(0),
        k_bound: req.k_bound,
        solver1: "z3-5.1.0",
        solver2: "cvc5-1.4.2",
        ll_bytes: req.ir_source.as_bytes(),
        smt_bytes: req.smt_trace.as_bytes(),
        results_json_bytes: req.results_json.as_bytes(),
        exploit_c_bytes: req.exploit_c_source.map(str::as_bytes),
        timestamp_override: None,
        signing_key_hint: req.signing_key_hint,
    };

    write_pch_v2_bundle(&spec, pch_path).map_err(|e| anyhow::anyhow!(e))
}

/// Emits a `REFUTED` `.pch` v2 certificate for a fuzz-confirmed crash finding.
pub fn emit_fuzz_pch(
    ir_source: &str,
    repro_c_source: &str,
    func_name: &str,
    bug_type: &str,
    line: Option<u32>,
    minimized_witness: &[u8],
    pch_path: &Path,
) -> Result<PchHeaderV2> {
    let req = FuzzPchRequest {
        target_name: func_name,
        func_name,
        verdict: PchVerdict::Refuted,
        bug_label: bug_type,
        line,
        k_bound: 8,
        ir_source,
        smt_trace: "; fuzz-confirmed concrete replay trace\n(check-sat)\n",
        results_json: "{}",
        exploit_c_source: Some(repro_c_source),
        signing_key_hint: None,
    };
    emit_fuzz_pch_full(&req, minimized_witness, pch_path)
}

pub(crate) fn emit_fuzz_pch_full(
    req: &FuzzPchRequest<'_>,
    minimized_witness: &[u8],
    pch_path: &Path,
) -> Result<PchHeaderV2> {
    let results_payload = serde_json::json!({
        "schema_version": "2.0",
        "target": req.target_name,
        "function": req.func_name,
        "verdict": "REFUTED",
        "bug_type": req.bug_label,
        "line": req.line.unwrap_or(0),
        "k_bound": req.k_bound,
        "minimized_witness_hex": hex::encode(minimized_witness),
    });
    let results_json = serde_json::to_string_pretty(&results_payload)?;
    let full_req = FuzzPchRequest {
        results_json: &results_json,
        ..req.clone()
    };
    emit_verdict_pch(&full_req, pch_path)
}

/// Verifies a `.pch` v2 certificate bundle offline using `key_arg` (or default dev key).
pub fn verify_fuzz_pch(pch_path: &Path, key_arg: Option<&str>) -> Result<PchFuzzSummary> {
    let bundle = verify_pch_v2_bundle(pch_path, key_arg).map_err(|e| anyhow::anyhow!(e))?;
    let verdict = bundle
        .header
        .verdict_enum()
        .map_err(|e| anyhow::anyhow!(e))?;
    let bug = bundle
        .header
        .bug_type_enum()
        .map_err(|e| anyhow::anyhow!(e))?;

    Ok(PchFuzzSummary {
        pch_path: pch_path.display().to_string(),
        header_bytes: PchHeaderV2::SIZE,
        target: bundle.target_name,
        function: bundle.function_name,
        verdict: verdict.as_str().to_string(),
        bug_type: bug.as_str().to_string(),
        line: bundle.header.line,
        k_bound: bundle.header.k_bound,
        public_key_hex: bundle.public_key_hex,
    })
}
