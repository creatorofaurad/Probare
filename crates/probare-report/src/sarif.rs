//! SARIF 2.1.0 report emitter for static analysis tooling integration.

use std::fmt::Write;

use crate::json::escape_json;
use crate::ReportData;

/// Emits SARIF 2.1.0 output mapping non-Proved obligations to their source spans.
pub fn emit_sarif(report: &ReportData, artifact_uri: &str) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\n  \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\",\n  \"version\": \"2.1.0\",\n  \"runs\": [\n    {{\n      \"tool\": {{\n        \"driver\": {{\n          \"name\": \"probare\",\n          \"version\": \"{}\",\n          \"informationUri\": \"https://github.com/creatorofaurad/Probare\"\n        }}\n      }},\n      \"results\": [\n",
        escape_json(&report.spec_version),
    );

    let mut results = Vec::new();
    for func in &report.functions {
        for ob in &func.obligations {
            if ob.outcome == "proved" {
                continue;
            }
            let level = match ob.outcome.as_str() {
                "refuted" | "error" | "unsupported" | "solver_disagreement" => "error",
                _ => "warning",
            };
            let byte_length = ob.span_end.saturating_sub(ob.span_start);
            results.push(format!(
                "        {{\n\
                 \x20         \"ruleId\": \"{}\",\n\
                 \x20         \"level\": \"{level}\",\n\
                 \x20         \"message\": {{ \"text\": \"Obligation '{}' {}: {}\" }},\n\
                 \x20         \"locations\": [\n\
                 \x20           {{\n\
                 \x20             \"physicalLocation\": {{\n\
                 \x20               \"artifactLocation\": {{ \"uri\": \"{}\" }},\n\
                 \x20               \"region\": {{\n\
                 \x20                 \"byteOffset\": {},\n\
                 \x20                 \"byteLength\": {byte_length}\n\
                 \x20               }}\n\
                 \x20             }}\n\
                 \x20           }}\n\
                 \x20         ]\n\
                 \x20       }}",
                escape_json(&ob.label),
                escape_json(&ob.label),
                escape_json(&ob.outcome),
                escape_json(ob.reason.as_deref().unwrap_or("no details")),
                escape_json(artifact_uri),
                ob.span_start,
            ));
        }
    }

    out.push_str(&results.join(",\n"));
    if !results.is_empty() {
        out.push('\n');
    }
    out.push_str("      ]\n    }\n  ]\n}");
    out
}
