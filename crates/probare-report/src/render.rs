//! Pure template-and-AST audit report compiler emitting structured SARIF 2.1.0, Markdown,
//! and plain-text audit packets. Strictly deterministic and LLM-free.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use probare_core::SPEC_VERSION;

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

/// Complete deterministic audit record for a single finding.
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
    /// Inter-procedural composed reachability steps (in execution order).
    pub composed_steps: Vec<String>,
    /// Optional path to the synthesized minimized regression unit test.
    pub regression_test_path: Option<String>,
    /// Optional inline text of the minimized regression unit test.
    pub regression_test_source: Option<String>,
    /// Optional live ASan/UBSan sanitizer log captured by the oracle.
    pub sanitizer_log: Option<String>,
}

/// Whole-audit deterministic packet compiled into SARIF, Markdown, and plain-text.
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
}

fn finding_status(confirmed: bool) -> &'static str {
    if confirmed {
        "ConfirmedDefect"
    } else {
        "RefutedCandidate"
    }
}

/// Compiles `packet` deterministically into a structured Markdown audit report.
pub fn render_markdown(packet: &AuditPacket) -> String {
    let confirmed = packet
        .findings
        .iter()
        .filter(|f| f.confirmed_defect)
        .count();
    let mut md = String::with_capacity(2048);
    let _ = write!(
        md,
        "# Probare Formal Verification Audit Packet\n\n\
         - **Engine Spec**: `{SPEC_VERSION}`\n\
         - **Target Root**: `{}`\n\
         - **Commit SHA**: `{}`\n\
         - **Flag Profile**: `{}`\n\
         - **Files Scanned**: {}\n\
         - **Skipped (Missing Headers)**: {}\n\
         - **Total Findings**: {} (`ConfirmedDefect`: {confirmed})\n\n",
        packet.target_root,
        packet.commit_sha,
        packet.profile,
        packet.files_scanned,
        packet.files_skipped_missing_headers,
        packet.findings.len(),
    );

    if packet.findings.is_empty() {
        md.push_str("## Summary\n\nNo invariant violations detected across scanned units.\n");
        return md;
    }

    md.push_str("## Findings Summary\n\n| ID | Function | Location | ObligationKind | Severity | Status |\n|---|---|---|---|---|---|\n");
    for f in &packet.findings {
        let _ = writeln!(
            md,
            "| `{}` | `{}` | `{}:{}` | `{}` | `{}` | `{}` |",
            f.id,
            f.function_name,
            f.file_path,
            f.line,
            f.obligation_kind,
            f.severity,
            finding_status(f.confirmed_defect),
        );
    }

    md.push_str("\n## Detailed Findings\n\n");
    for f in &packet.findings {
        let _ = write!(
            md,
            "### {} — `{}` ({})\n\n\
             - **File / Line**: `{}:{}`\n\
             - **Commit SHA**: `{}`\n\
             - **Obligation Label**: `{}`\n\
             - **ObligationKind**: `{}`\n\
             - **Status**: `{}`\n\
             - **Root Cause**: {}\n",
            f.id,
            f.function_name,
            f.obligation_kind,
            f.file_path,
            f.line,
            f.commit_sha,
            f.obligation_label,
            f.obligation_kind,
            finding_status(f.confirmed_defect),
            f.root_cause,
        );
        if !f.composed_steps.is_empty() {
            md.push_str("\n#### Composed Reachability Trace\n\n");
            for (idx, step) in f.composed_steps.iter().enumerate() {
                let _ = writeln!(md, "{}. {step}", idx + 1);
            }
        }
        if let Some(ref src) = f.regression_test_source {
            let name = f.regression_test_path.as_deref().unwrap_or("test_repro.c");
            let _ = writeln!(
                md,
                "\n#### Minimized Regression Unit Test (`{name}`)\n\n```c\n{}\n```",
                src.trim_end()
            );
        }
        if let Some(ref log) = f.sanitizer_log {
            let _ = writeln!(
                md,
                "\n#### Live ASan/UBSan Sanitizer Log\n\n```text\n{}\n```",
                log.trim_end()
            );
        }
        md.push('\n');
    }
    md
}

/// Compiles `packet` deterministically into a structured plain-text audit packet.
pub fn render_text(packet: &AuditPacket) -> String {
    let mut txt = String::with_capacity(2048);
    let _ = write!(
        txt,
        "========================================================================\n\
         PROBARE FORMAL VERIFICATION AUDIT PACKET (DETERMINISTIC / LLM-FREE)\n\
         ========================================================================\n\
         Spec Version            : {SPEC_VERSION}\n\
         Target Root             : {}\n\
         Commit SHA              : {}\n\
         Flag Profile            : {}\n\
         Files Scanned           : {}\n\
         Skipped Missing Headers : {}\n\
         Total Findings          : {}\n\
         ------------------------------------------------------------------------\n\n",
        packet.target_root,
        packet.commit_sha,
        packet.profile,
        packet.files_scanned,
        packet.files_skipped_missing_headers,
        packet.findings.len(),
    );

    if packet.findings.is_empty() {
        txt.push_str("RESULT: CLEAN (0 findings)\n");
        return txt;
    }

    for f in &packet.findings {
        let _ = write!(
            txt,
            "[{}] {} ({})\n  File/Line       : {}:{}\n  Commit SHA      : {}\n  Obligation      : {}\n  ObligationKind  : {}\n  Severity        : {}\n  Root Cause      : {}\n",
            f.id, f.function_name, finding_status(f.confirmed_defect), f.file_path, f.line,
            f.commit_sha, f.obligation_label, f.obligation_kind, f.severity, f.root_cause,
        );
        if !f.composed_steps.is_empty() {
            txt.push_str("  Composed Trace  :\n");
            for (idx, step) in f.composed_steps.iter().enumerate() {
                let _ = writeln!(txt, "    Step {}: {step}", idx + 1);
            }
        }
        if let Some(ref src) = f.regression_test_source {
            txt.push_str("  Regression Test :\n");
            for line in src.lines() {
                let _ = writeln!(txt, "    | {line}");
            }
        }
        if let Some(ref log) = f.sanitizer_log {
            txt.push_str("  Sanitizer Log   :\n");
            for line in log.lines() {
                let _ = writeln!(txt, "    > {line}");
            }
        }
        txt.push('\n');
    }
    txt
}

/// Compiles `packet` deterministically into a valid SARIF 2.1.0 JSON audit packet.
pub fn render_sarif(packet: &AuditPacket) -> String {
    let mut out = String::with_capacity(2048);
    let _ = write!(
        out,
        "{{\n  \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\",\n  \"version\": \"2.1.0\",\n  \"runs\": [\n    {{\n      \"tool\": {{\n        \"driver\": {{\n          \"name\": \"probare\",\n          \"version\": \"{}\",\n          \"informationUri\": \"https://github.com/creatorofaurad/Probare\"\n        }}\n      }},\n      \"properties\": {{\n        \"targetRoot\": \"{}\",\n        \"commitSha\": \"{}\",\n        \"flagProfile\": \"{}\",\n        \"filesScanned\": {},\n        \"filesSkippedMissingHeaders\": {}\n      }},\n      \"results\": [\n",
        escape_json(SPEC_VERSION),
        escape_json(&packet.target_root),
        escape_json(&packet.commit_sha),
        escape_json(&packet.profile),
        packet.files_scanned,
        packet.files_skipped_missing_headers,
    );

    let mut results = Vec::with_capacity(packet.findings.len());
    for f in &packet.findings {
        let level = if f.confirmed_defect || f.severity == "critical" || f.severity == "high" {
            "error"
        } else {
            "warning"
        };
        let mut r = String::new();
        let _ = write!(
            r,
            "        {{\n          \"ruleId\": \"probare.{}\",\n          \"level\": \"{level}\",\n          \"message\": {{ \"text\": \"{}\" }},\n          \"locations\": [{{\n            \"physicalLocation\": {{\n              \"artifactLocation\": {{ \"uri\": \"{}\" }},\n              \"region\": {{ \"startLine\": {} }}\n            }}\n          }}],\n",
            escape_json(&f.obligation_kind), escape_json(&f.root_cause), escape_json(&f.file_path), f.line.max(1),
        );
        if !f.composed_steps.is_empty() {
            let locs: Vec<String> = f.composed_steps.iter().map(|step| format!(
                "                {{ \"location\": {{ \"physicalLocation\": {{ \"artifactLocation\": {{ \"uri\": \"{}\" }} }}, \"message\": {{ \"text\": \"{}\" }} }} }}",
                escape_json(&f.file_path), escape_json(step)
            )).collect();
            let _ = write!(
                r,
                "          \"codeFlows\": [{{\n            \"threadFlows\": [{{\n              \"locations\": [\n{}\n              ]\n            }}]\n          }}],\n",
                locs.join(",\n"),
            );
        }
        let _ = write!(
            r,
            "          \"properties\": {{\n            \"id\": \"{}\",\n            \"commitSha\": \"{}\",\n            \"function\": \"{}\",\n            \"obligationLabel\": \"{}\",\n            \"obligationKind\": \"{}\",\n            \"confirmedDefect\": {},\n            \"regressionTestPath\": \"{}\",\n            \"sanitizerLog\": \"{}\"\n          }}\n        }}",
            escape_json(&f.id), escape_json(&f.commit_sha), escape_json(&f.function_name),
            escape_json(&f.obligation_label), escape_json(&f.obligation_kind), f.confirmed_defect,
            escape_json(f.regression_test_path.as_deref().unwrap_or("")),
            escape_json(f.sanitizer_log.as_deref().unwrap_or("")),
        );
        results.push(r);
    }

    out.push_str(&results.join(",\n"));
    if !results.is_empty() {
        out.push('\n');
    }
    out.push_str("      ]\n    }\n  ]\n}\n");
    out
}

/// Emits structured SARIF 2.1.0, Markdown, and plain-text audit packets into `out_dir`.
pub fn emit_audit_bundle(
    packet: &AuditPacket,
    out_dir: &Path,
    primary_format: ReportFormat,
) -> Result<EmittedAuditBundle, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create report dir '{}': {e}", out_dir.display()))?;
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dedup::deduplicate_findings;

    fn sample_finding(confirmed_defect: bool) -> AuditFinding {
        AuditFinding {
            id: "PRB-0001".to_string(),
            file_path: "src/packet.c".to_string(),
            line: 42,
            commit_sha: "deadbeef1234567890".to_string(),
            function_name: "fill_packet".to_string(),
            obligation_label: "fill_packet:store:Oob".to_string(),
            obligation_kind: "Oob".to_string(),
            severity: "critical".to_string(),
            confirmed_defect,
            root_cause: "Heap out-of-bounds write past wrapped allocation".to_string(),
            composed_steps: vec![
                "parse_hdr -> fill_packet (unbounded length)".to_string(),
                "fill_packet:store:Oob".to_string(),
            ],
            regression_test_path: Some("test_repro_fill_packet.c".to_string()),
            regression_test_source: Some("int main(void) { return 0; }\n".to_string()),
            sanitizer_log: Some("ERROR: AddressSanitizer: heap-buffer-overflow".to_string()),
        }
    }

    #[test]
    fn test_report_format_parsing() {
        assert_eq!(ReportFormat::from_cli_str("sarif"), Ok(ReportFormat::Sarif));
        assert_eq!(ReportFormat::from_cli_str("md"), Ok(ReportFormat::Markdown));
        assert_eq!(ReportFormat::from_cli_str("TXT"), Ok(ReportFormat::Text));
        assert!(ReportFormat::from_cli_str("xml").is_err());
        assert_eq!(ReportFormat::Markdown.as_str(), "markdown");
        assert_eq!(ReportFormat::Markdown.extension(), "md");
    }

    #[test]
    fn test_emit_audit_bundle_sarif_markdown_and_text() {
        let dir =
            std::env::temp_dir().join(format!("probare_report_bundle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let packet = AuditPacket {
            target_root: "/tmp/demo_repo".to_string(),
            commit_sha: "deadbeef1234567890".to_string(),
            profile: "generic-make".to_string(),
            files_scanned: 12,
            files_skipped_missing_headers: 1,
            findings: deduplicate_findings(vec![sample_finding(false), sample_finding(true)]),
        };
        assert_eq!(packet.findings.len(), 1);
        assert!(packet.findings[0].confirmed_defect);

        let bundle = match emit_audit_bundle(&packet, &dir, ReportFormat::Sarif) {
            Ok(b) => b,
            Err(e) => panic!("emit_audit_bundle failed: {e}"),
        };
        assert_eq!(bundle.primary_report_path, bundle.sarif_path);
        assert!(
            bundle.sarif_path.is_file()
                && bundle.markdown_path.is_file()
                && bundle.text_path.is_file()
        );

        let sarif = fs::read_to_string(&bundle.sarif_path).unwrap_or_default();
        assert!(sarif.contains("\"version\": \"2.1.0\"") && sarif.contains(SPEC_VERSION));
        assert!(sarif.contains("\"confirmedDefect\": true") && sarif.contains("\"codeFlows\""));
        assert!(sarif.contains("heap-buffer-overflow"));

        let md = fs::read_to_string(&bundle.markdown_path).unwrap_or_default();
        assert!(
            md.contains("ConfirmedDefect")
                && md.contains("fill_packet")
                && md.contains("Composed Reachability Trace")
        );

        let txt = fs::read_to_string(&bundle.text_path).unwrap_or_default();
        assert!(
            txt.contains("PRB-0001")
                && txt.contains("ObligationKind  : Oob")
                && txt.contains("Step 1: parse_hdr")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
