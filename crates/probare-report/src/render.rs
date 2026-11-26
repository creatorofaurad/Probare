//! Pure template-and-AST audit report compiler emitting structured SARIF 2.1.0, Markdown,
//! and plain-text audit packets bundled with Ed25519-signed `.pch` v3 proof certificates.
//!
//! Strictly deterministic and LLM-free.

use std::fs;
use std::path::{Path, PathBuf};

use probare_compose::ComposedTrace;
use probare_core::pch::DEFAULT_DEV_SIGNING_SEED;
use probare_core::{encode_hex_32, sha256, VECTOR_B_SPEC_VERSION};
use probare_evidence::pch_v3::{emit_signed_header, PchV3Header};

use crate::json::escape_json;

/// Supported primary audit report output formats (`--report-format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReportFormat {
    /// SARIF 2.1.0 JSON (`report.sarif`).
    Sarif,
    /// Structured Markdown audit packet (`report.md`).
    Markdown,
    /// Structured plain-text audit packet (`report.txt`).
    Text,
}

impl ReportFormat {
    /// Parses CLI `--report-format` value (`sarif`, `markdown`, `text`).
    pub fn from_cli_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sarif" => Ok(Self::Sarif),
            "markdown" | "md" => Ok(Self::Markdown),
            "text" | "txt" => Ok(Self::Text),
            other => Err(format!(
                "unsupported report format '{other}'; expected sarif, markdown, or text"
            )),
        }
    }

    /// Canonical format name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sarif => "sarif",
            Self::Markdown => "markdown",
            Self::Text => "text",
        }
    }

    /// Canonical filename extension.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Sarif => "sarif",
            Self::Markdown => "md",
            Self::Text => "txt",
        }
    }
}

/// Complete deterministic audit record for a single finding (or composed trace).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditFinding {
    /// Unique deterministic finding ID.
    pub id: String,
    /// Source file path.
    pub file_path: String,
    /// 1-based source line number (`1` when line debuginfo unavailable).
    pub line: u32,
    /// Exact git commit SHA audited.
    pub commit_sha: String,
    /// Enclosing function name.
    pub function_name: String,
    /// Canonical violated obligation label.
    pub obligation_label: String,
    /// Violated `ObligationKind` string (e.g. `"Oob"`, `"ModularCancellation"`, `"UseAfterFree"`).
    pub obligation_kind: String,
    /// Severity tier (`"critical"`, `"high"`, `"medium"`, `"low"`).
    pub severity: String,
    /// Whether live ASan/UBSan empirically confirmed this finding as `ConfirmedDefect`.
    pub confirmed_defect: bool,
    /// Deterministic formal root-cause explanation.
    pub root_cause: String,
    /// Optional inter-procedural composed reachability trace.
    pub composed_trace: Option<ComposedTrace>,
    /// Optional path to the synthesized minimized regression unit test.
    pub regression_test_path: Option<String>,
    /// Optional inline text of the minimized regression unit test.
    pub regression_test_source: Option<String>,
    /// Optional live ASan/UBSan sanitizer log captured by the oracle.
    pub sanitizer_log: Option<String>,
    /// Optional path to the bundled Ed25519-signed `.pch` v3 proof certificate.
    pub pch_v3_path: Option<String>,
    /// Optional SHA-256 hex digest of the `.pch` v3 proof certificate.
    pub pch_v3_sha256: Option<String>,
}

/// Whole-audit deterministic packet compiled into SARIF, Markdown, plain-text, and `.pch` v3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditPacket {
    /// Root repository or directory audited.
    pub target_root: String,
    /// Exact git commit SHA of the audited tree.
    pub commit_sha: String,
    /// Compiler normalization profile used (`kbuild`, `generic-make`, `darwin-clang`).
    pub profile: String,
    /// Number of files scanned.
    pub files_scanned: usize,
    /// Number of C translation units skipped due to unresolvable headers.
    pub files_skipped_missing_headers: usize,
    /// Deduplicated ordered audit findings.
    pub findings: Vec<AuditFinding>,
    /// 512-byte Ed25519-signed `.pch` v3 proof certificate sealing this audit packet.
    pub pch_v3_bytes: Vec<u8>,
}

/// File paths written by [`emit_audit_bundle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedAuditBundle {
    /// Path to the requested primary report file (`report.sarif`, `report.md`, or `report.txt`).
    pub primary_report_path: PathBuf,
    /// Path to emitted SARIF 2.1.0 report (`report.sarif`).
    pub sarif_path: PathBuf,
    /// Path to emitted Markdown audit packet (`report.md`).
    pub markdown_path: PathBuf,
    /// Path to emitted plain-text audit packet (`report.txt`).
    pub text_path: PathBuf,
    /// Path to emitted 512-byte Ed25519-signed `.pch` v3 certificate (`audit_proof.pch`).
    pub pch_v3_path: PathBuf,
    /// SHA-256 hex digest of `audit_proof.pch`.
    pub pch_v3_sha256: String,
}

/// Cryptographically seals `packet` with a 512-byte Ed25519-signed `.pch` v3 proof certificate
/// verified offline by `probare-verify`, storing the bytes in `packet.pch_v3_bytes`.
pub fn seal_audit_packet_pch_v3(
    packet: &mut AuditPacket,
    signing_seed: Option<[u8; 32]>,
) -> [u8; 32] {
    let mut canonical_payload = String::new();
    canonical_payload.push_str(&packet.target_root);
    canonical_payload.push('\n');
    canonical_payload.push_str(&packet.commit_sha);
    canonical_payload.push('\n');
    for f in &packet.findings {
        canonical_payload.push_str(&format!(
            "{}|{}|{}|{}|{}|{}\n",
            f.id, f.file_path, f.line, f.function_name, f.obligation_kind, f.confirmed_defect
        ));
    }

    let hdr = PchV3Header {
        magic: *b"LPCHv3\0\0",
        version: 3,
        refinement_chain_hash: sha256(canonical_payload.as_bytes()),
        isa_semantics_version: 2,
        policy_toml_hash: sha256(packet.profile.as_bytes()),
        kernel_module_dag_hash: sha256(
            format!(
                "root={};scanned={};skipped={}",
                packet.target_root, packet.files_scanned, packet.files_skipped_missing_headers
            )
            .as_bytes(),
        ),
        incremental_metadata_hash: sha256(packet.commit_sha.as_bytes()),
    };

    let seed = signing_seed.unwrap_or(DEFAULT_DEV_SIGNING_SEED);
    let signed = emit_signed_header(&hdr, &seed);
    let digest = sha256(&signed);
    packet.pch_v3_bytes = signed;
    digest
}

/// Compiles `packet` deterministically into a structured Markdown audit report.
pub fn render_markdown(packet: &AuditPacket) -> String {
    let pch_hex = if packet.pch_v3_bytes.is_empty() {
        "unsealed".to_string()
    } else {
        encode_hex_32(&sha256(&packet.pch_v3_bytes))
    };
    let confirmed_cnt = packet.findings.iter().filter(|f| f.confirmed_defect).count();

    let mut md = String::with_capacity(4096);
    md.push_str("# Probare Formal Verification Audit Packet\n\n");
    md.push_str(&format!("- **Engine Spec**: `{VECTOR_B_SPEC_VERSION}`\n"));
    md.push_str(&format!("- **Target Root**: `{}`\n", packet.target_root));
    md.push_str(&format!("- **Commit SHA**: `{}`\n", packet.commit_sha));
    md.push_str(&format!("- **Flag Profile**: `{}`\n", packet.profile));
    md.push_str(&format!("- **Files Scanned**: {}\n", packet.files_scanned));
    md.push_str(&format!(
        "- **Skipped (Missing Headers)**: {}\n",
        packet.files_skipped_missing_headers
    ));
    md.push_str(&format!(
        "- **Total Findings**: {} (`ConfirmedDefect`: {confirmed_cnt})\n",
        packet.findings.len()
    ));
    md.push_str(&format!("- **Proof Certificate (`.pch` v3 SHA-256)**: `{pch_hex}`\n\n"));

    if packet.findings.is_empty() {
        md.push_str("## Summary\n\nNo invariant violations detected across scanned units.\n");
        return md;
    }

    md.push_str("## Findings Summary\n\n");
    md.push_str("| ID | Function | Location | ObligationKind | Severity | Status |\n");
    md.push_str("|---|---|---|---|---|---|\n");
    for f in &packet.findings {
        let status = if f.confirmed_defect {
            "ConfirmedDefect"
        } else {
            "RefutedCandidate"
        };
        md.push_str(&format!(
            "| `{}` | `{}` | `{}:{}` | `{}` | `{}` | `{}` |\n",
            f.id, f.function_name, f.file_path, f.line, f.obligation_kind, f.severity, status
        ));
    }
    md.push('\n');

    md.push_str("## Detailed Findings\n\n");
    for f in &packet.findings {
        let status = if f.confirmed_defect {
            "ConfirmedDefect"
        } else {
            "RefutedCandidate"
        };
        md.push_str(&format!("### {} — `{}` ({})\n\n", f.id, f.function_name, f.obligation_kind));
        md.push_str(&format!("- **File / Line**: `{}:{}`\n", f.file_path, f.line));
        md.push_str(&format!("- **Commit SHA**: `{}`\n", f.commit_sha));
        md.push_str(&format!("- **Obligation Label**: `{}`\n", f.obligation_label));
        md.push_str(&format!("- **ObligationKind**: `{}`\n", f.obligation_kind));
        md.push_str(&format!("- **Status**: `{status}`\n"));
        md.push_str(&format!("- **Root Cause**: {}\n", f.root_cause));
        if let Some(ref p) = f.pch_v3_path {
            md.push_str(&format!(
                "- **Proof Bundle (`.pch` v3)**: `{p}` (SHA-256: `{}`)\n",
                f.pch_v3_sha256.as_deref().unwrap_or(&pch_hex)
            ));
        }

        if let Some(ref trace) = f.composed_trace {
            md.push_str("\n#### Composed Reachability Trace\n\n");
            for (idx, step) in trace.steps.iter().enumerate() {
                md.push_str(&format!(
                    "{}. `{}` (`{}`) — `{}` [scope: `{}`]\n",
                    idx + 1,
                    step.func_name,
                    step.defect_id,
                    step.obligation_kind,
                    step.scope.describe()
                ));
            }
        }

        if let Some(ref test_src) = f.regression_test_source {
            let test_name = f
                .regression_test_path
                .as_deref()
                .unwrap_or("test_repro.c");
            md.push_str(&format!(
                "\n#### Minimized Regression Unit Test (`{test_name}`)\n\n```c\n{}\n```\n",
                test_src.trim_end()
            ));
        }

        if let Some(ref log) = f.sanitizer_log {
            md.push_str(&format!(
                "\n#### Live ASan/UBSan Sanitizer Log\n\n```text\n{}\n```\n",
                log.trim_end()
            ));
        }
        md.push('\n');
    }

    md
}

/// Compiles `packet` deterministically into a structured plain-text audit packet.
pub fn render_text(packet: &AuditPacket) -> String {
    let pch_hex = if packet.pch_v3_bytes.is_empty() {
        "unsealed".to_string()
    } else {
        encode_hex_32(&sha256(&packet.pch_v3_bytes))
    };

    let mut txt = String::with_capacity(4096);
    txt.push_str("========================================================================\n");
    txt.push_str("PROBARE FORMAL VERIFICATION AUDIT PACKET (DETERMINISTIC / LLM-FREE)\n");
    txt.push_str("========================================================================\n");
    txt.push_str(&format!("Spec Version            : {VECTOR_B_SPEC_VERSION}\n"));
    txt.push_str(&format!("Target Root             : {}\n", packet.target_root));
    txt.push_str(&format!("Commit SHA              : {}\n", packet.commit_sha));
    txt.push_str(&format!("Flag Profile            : {}\n", packet.profile));
    txt.push_str(&format!("Files Scanned           : {}\n", packet.files_scanned));
    txt.push_str(&format!(
        "Skipped Missing Headers : {}\n",
        packet.files_skipped_missing_headers
    ));
    txt.push_str(&format!("Total Findings          : {}\n", packet.findings.len()));
    txt.push_str(&format!("PCH v3 SHA-256          : {pch_hex}\n"));
    txt.push_str("------------------------------------------------------------------------\n\n");

    if packet.findings.is_empty() {
        txt.push_str("RESULT: CLEAN (0 findings)\n");
        return txt;
    }

    for f in &packet.findings {
        let status = if f.confirmed_defect {
            "ConfirmedDefect"
        } else {
            "RefutedCandidate"
        };
        txt.push_str(&format!("[{}] {} ({})\n", f.id, f.function_name, status));
        txt.push_str(&format!("  File/Line       : {}:{}\n", f.file_path, f.line));
        txt.push_str(&format!("  Commit SHA      : {}\n", f.commit_sha));
        txt.push_str(&format!("  Obligation      : {}\n", f.obligation_label));
        txt.push_str(&format!("  ObligationKind  : {}\n", f.obligation_kind));
        txt.push_str(&format!("  Severity        : {}\n", f.severity));
        txt.push_str(&format!("  Root Cause      : {}\n", f.root_cause));
        if let Some(ref p) = f.pch_v3_path {
            txt.push_str(&format!(
                "  PCH v3 Bundle   : {} (sha256={})\n",
                p,
                f.pch_v3_sha256.as_deref().unwrap_or(&pch_hex)
            ));
        }
        if let Some(ref trace) = f.composed_trace {
            txt.push_str("  Composed Trace  :\n");
            for (idx, step) in trace.steps.iter().enumerate() {
                txt.push_str(&format!(
                    "    Step {}: {} ({}) [{}]\n",
                    idx + 1,
                    step.func_name,
                    step.obligation_kind,
                    step.scope.describe()
                ));
            }
        }
        if let Some(ref test_src) = f.regression_test_source {
            txt.push_str("  Regression Test :\n");
            for line in test_src.lines() {
                txt.push_str(&format!("    | {line}\n"));
            }
        }
        if let Some(ref log) = f.sanitizer_log {
            txt.push_str("  Sanitizer Log   :\n");
            for line in log.lines() {
                txt.push_str(&format!("    > {line}\n"));
            }
        }
        txt.push('\n');
    }

    txt
}

/// Compiles `packet` deterministically into a valid SARIF 2.1.0 JSON audit packet.
pub fn render_sarif(packet: &AuditPacket) -> String {
    let pch_hex = if packet.pch_v3_bytes.is_empty() {
        "unsealed".to_string()
    } else {
        encode_hex_32(&sha256(&packet.pch_v3_bytes))
    };

    let mut out = String::with_capacity(4096);
    out.push_str("{\n");
    out.push_str("  \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\",\n");
    out.push_str("  \"version\": \"2.1.0\",\n");
    out.push_str("  \"runs\": [\n");
    out.push_str("    {\n");
    out.push_str("      \"tool\": {\n");
    out.push_str("        \"driver\": {\n");
    out.push_str("          \"name\": \"probare\",\n");
    out.push_str(&format!(
        "          \"version\": \"{}\",\n",
        escape_json(VECTOR_B_SPEC_VERSION)
    ));
    out.push_str(
        "          \"informationUri\": \"https://github.com/creatorofaurad/Probare\"\n",
    );
    out.push_str("        }\n");
    out.push_str("      },\n");
    out.push_str("      \"properties\": {\n");
    out.push_str(&format!(
        "        \"targetRoot\": \"{}\",\n",
        escape_json(&packet.target_root)
    ));
    out.push_str(&format!(
        "        \"commitSha\": \"{}\",\n",
        escape_json(&packet.commit_sha)
    ));
    out.push_str(&format!(
        "        \"flagProfile\": \"{}\",\n",
        escape_json(&packet.profile)
    ));
    out.push_str(&format!(
        "        \"filesScanned\": {},\n",
        packet.files_scanned
    ));
    out.push_str(&format!(
        "        \"filesSkippedMissingHeaders\": {},\n",
        packet.files_skipped_missing_headers
    ));
    out.push_str(&format!(
        "        \"pchV3Sha256\": \"{}\"\n",
        escape_json(&pch_hex)
    ));
    out.push_str("      },\n");
    out.push_str("      \"results\": [\n");

    let mut rendered_results = Vec::with_capacity(packet.findings.len());
    for f in &packet.findings {
        let level = if f.confirmed_defect || f.severity == "critical" || f.severity == "high" {
            "error"
        } else {
            "warning"
        };
        let start_line = f.line.max(1);
        let mut r = String::new();
        r.push_str("        {\n");
        r.push_str(&format!(
            "          \"ruleId\": \"probare.{}\",\n",
            escape_json(&f.obligation_kind)
        ));
        r.push_str(&format!("          \"level\": \"{level}\",\n"));
        r.push_str(&format!(
            "          \"message\": {{ \"text\": \"{}\" }},\n",
            escape_json(&f.root_cause)
        ));
        r.push_str("          \"locations\": [\n");
        r.push_str("            {\n");
        r.push_str("              \"physicalLocation\": {\n");
        r.push_str(&format!(
            "                \"artifactLocation\": {{ \"uri\": \"{}\" }},\n",
            escape_json(&f.file_path)
        ));
        r.push_str(&format!(
            "                \"region\": {{ \"startLine\": {start_line} }}\n"
        ));
        r.push_str("              }\n");
        r.push_str("            }\n");
        r.push_str("          ],\n");

        if let Some(ref trace) = f.composed_trace {
            r.push_str("          \"codeFlows\": [{\n");
            r.push_str("            \"threadFlows\": [{\n");
            r.push_str("              \"locations\": [\n");
            let mut locs = Vec::with_capacity(trace.steps.len());
            for step in &trace.steps {
                locs.push(format!(
                    "                {{ \"location\": {{ \"physicalLocation\": {{ \"artifactLocation\": {{ \"uri\": \"{}\" }} }}, \"message\": {{ \"text\": \"{} ({})\" }} }} }}",
                    escape_json(&step.source_file),
                    escape_json(&step.func_name),
                    escape_json(&step.obligation_kind)
                ));
            }
            r.push_str(&locs.join(",\n"));
            r.push_str("\n              ]\n");
            r.push_str("            }]\n");
            r.push_str("          }],\n");
        }

        r.push_str("          \"properties\": {\n");
        r.push_str(&format!("            \"id\": \"{}\",\n", escape_json(&f.id)));
        r.push_str(&format!(
            "            \"commitSha\": \"{}\",\n",
            escape_json(&f.commit_sha)
        ));
        r.push_str(&format!(
            "            \"function\": \"{}\",\n",
            escape_json(&f.function_name)
        ));
        r.push_str(&format!(
            "            \"obligationLabel\": \"{}\",\n",
            escape_json(&f.obligation_label)
        ));
        r.push_str(&format!(
            "            \"obligationKind\": \"{}\",\n",
            escape_json(&f.obligation_kind)
        ));
        r.push_str(&format!(
            "            \"confirmedDefect\": {},\n",
            f.confirmed_defect
        ));
        r.push_str(&format!(
            "            \"regressionTestPath\": \"{}\",\n",
            escape_json(f.regression_test_path.as_deref().unwrap_or(""))
        ));
        r.push_str(&format!(
            "            \"sanitizerLog\": \"{}\",\n",
            escape_json(f.sanitizer_log.as_deref().unwrap_or(""))
        ));
        r.push_str(&format!(
            "            \"pchV3Path\": \"{}\",\n",
            escape_json(f.pch_v3_path.as_deref().unwrap_or("audit_proof.pch"))
        ));
        r.push_str(&format!(
            "            \"pchV3Sha256\": \"{}\"\n",
            escape_json(f.pch_v3_sha256.as_deref().unwrap_or(&pch_hex))
        ));
        r.push_str("          }\n");
        r.push_str("        }");
        rendered_results.push(r);
    }

    out.push_str(&rendered_results.join(",\n"));
    if !rendered_results.is_empty() {
        out.push('\n');
    }
    out.push_str("      ]\n");
    out.push_str("    }\n");
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

/// Seals `packet` with an Ed25519-signed `.pch` v3 proof certificate (`audit_proof.pch`) and
/// emits structured SARIF 2.1.0, Markdown, and plain-text audit packets into `out_dir`.
pub fn emit_audit_bundle(
    packet: &mut AuditPacket,
    out_dir: &Path,
    primary_format: ReportFormat,
) -> Result<EmittedAuditBundle, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create report dir '{}': {e}", out_dir.display()))?;

    let digest = if packet.pch_v3_bytes.len() == 512 {
        sha256(&packet.pch_v3_bytes)
    } else {
        seal_audit_packet_pch_v3(packet, None)
    };
    let pch_hex = encode_hex_32(&digest);

    let pch_v3_path = out_dir.join("audit_proof.pch");
    fs::write(&pch_v3_path, &packet.pch_v3_bytes)
        .map_err(|e| format!("failed writing '{}': {e}", pch_v3_path.display()))?;

    for f in &mut packet.findings {
        if f.pch_v3_path.is_none() {
            f.pch_v3_path = Some("audit_proof.pch".to_string());
        }
        if f.pch_v3_sha256.is_none() {
            f.pch_v3_sha256 = Some(pch_hex.clone());
        }
    }

    let sarif_path = out_dir.join("report.sarif");
    let markdown_path = out_dir.join("report.md");
    let text_path = out_dir.join("report.txt");

    fs::write(&sarif_path, render_sarif(packet))
        .map_err(|e| format!("failed writing '{}': {e}", sarif_path.display()))?;
    fs::write(&markdown_path, render_markdown(packet))
        .map_err(|e| format!("failed writing '{}': {e}", markdown_path.display()))?;
    fs::write(&text_path, render_text(packet))
        .map_err(|e| format!("failed writing '{}': {e}", text_path.display()))?;

    let primary_report_path = match primary_format {
        ReportFormat::Sarif => sarif_path.clone(),
        ReportFormat::Markdown => markdown_path.clone(),
        ReportFormat::Text => text_path.clone(),
    };

    Ok(EmittedAuditBundle {
        primary_report_path,
        sarif_path,
        markdown_path,
        text_path,
        pch_v3_path,
        pch_v3_sha256: pch_hex,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_emit_audit_bundle_sarif_markdown_text_and_pch_v3() {
        let dir = std::env::temp_dir().join(format!("probare_report_bundle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut packet = AuditPacket {
            target_root: "/tmp/demo_repo".to_string(),
            commit_sha: "deadbeef1234567890".to_string(),
            profile: "generic-make".to_string(),
            files_scanned: 12,
            files_skipped_missing_headers: 1,
            findings: vec![AuditFinding {
                id: "PRB-0001".to_string(),
                file_path: "src/packet.c".to_string(),
                line: 42,
                commit_sha: "deadbeef1234567890".to_string(),
                function_name: "fill_packet".to_string(),
                obligation_label: "fill_packet:store:Oob".to_string(),
                obligation_kind: "Oob".to_string(),
                severity: "critical".to_string(),
                confirmed_defect: true,
                root_cause: "Heap out-of-bounds write past wrapped allocation".to_string(),
                composed_trace: None,
                regression_test_path: Some("test_repro_fill_packet.c".to_string()),
                regression_test_source: Some("int main(void) { return 0; }\n".to_string()),
                sanitizer_log: Some("ERROR: AddressSanitizer: heap-buffer-overflow".to_string()),
                pch_v3_path: None,
                pch_v3_sha256: None,
            }],
            pch_v3_bytes: Vec::new(),
        };

        let bundle = match emit_audit_bundle(&mut packet, &dir, ReportFormat::Sarif) {
            Ok(b) => b,
            Err(e) => panic!("emit_audit_bundle failed: {e}"),
        };

        assert_eq!(packet.pch_v3_bytes.len(), 512);
        assert_eq!(&packet.pch_v3_bytes[0..8], b"LPCHv3\0\0");
        assert!(bundle.sarif_path.is_file());
        assert!(bundle.markdown_path.is_file());
        assert!(bundle.text_path.is_file());
        assert!(bundle.pch_v3_path.is_file());

        let sarif = fs::read_to_string(&bundle.sarif_path).unwrap_or_default();
        assert!(sarif.contains("\"version\": \"2.1.0\""));
        assert!(sarif.contains("\"confirmedDefect\": true"));
        assert!(sarif.contains("heap-buffer-overflow"));

        let md = fs::read_to_string(&bundle.markdown_path).unwrap_or_default();
        assert!(md.contains("ConfirmedDefect"));
        assert!(md.contains("fill_packet"));

        let txt = fs::read_to_string(&bundle.text_path).unwrap_or_default();
        assert!(txt.contains("PRB-0001"));
        assert!(txt.contains("ObligationKind  : Oob"));

        let _ = fs::remove_dir_all(&dir);
    }
}
