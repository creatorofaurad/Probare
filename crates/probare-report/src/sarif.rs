//! SARIF 2.1.0 report emitter for static analysis tooling integration.

use crate::json::escape_json;
use crate::ReportData;

/// Emits SARIF 2.1.0 output mapping non-Proved obligations to their source spans.
pub fn emit_sarif(report: &ReportData, artifact_uri: &str) -> String {
    let mut out = String::new();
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
        escape_json(&report.spec_version)
    ));
    out.push_str("          \"informationUri\": \"https://github.com/creatorofaurad/Probare\"\n");
    out.push_str("        }\n");
    out.push_str("      },\n");
    out.push_str("      \"results\": [\n");

    let mut results = Vec::new();
    for func in &report.functions {
        for ob in &func.obligations {
            if ob.outcome != "proved" {
                let level = match ob.outcome.as_str() {
                    "refuted" | "error" | "unsupported" | "solver_disagreement" => "error",
                    _ => "warning",
                };

                let byte_length = if ob.span_end >= ob.span_start {
                    ob.span_end - ob.span_start
                } else {
                    0
                };

                let mut res = String::new();
                res.push_str("        {\n");
                res.push_str(&format!(
                    "          \"ruleId\": \"{}\",\n",
                    escape_json(&ob.label)
                ));
                res.push_str(&format!("          \"level\": \"{level}\",\n"));
                res.push_str(&format!(
                    "          \"message\": {{ \"text\": \"Obligation '{}' {}: {}\" }},\n",
                    escape_json(&ob.label),
                    escape_json(&ob.outcome),
                    escape_json(ob.reason.as_deref().unwrap_or("no details"))
                ));
                res.push_str("          \"locations\": [\n");
                res.push_str("            {\n");
                res.push_str("              \"physicalLocation\": {\n");
                res.push_str(&format!(
                    "                \"artifactLocation\": {{ \"uri\": \"{}\" }},\n",
                    escape_json(artifact_uri)
                ));
                res.push_str("                \"region\": {\n");
                res.push_str(&format!(
                    "                  \"byteOffset\": {},\n",
                    ob.span_start
                ));
                res.push_str(&format!(
                    "                  \"byteLength\": {byte_length}\n"
                ));
                res.push_str("                }\n");
                res.push_str("              }\n");
                res.push_str("            }\n");
                res.push_str("          ]\n");
                res.push_str("        }");
                results.push(res);
            }
        }
    }

    out.push_str(&results.join(",\n"));
    if !results.is_empty() {
        out.push('\n');
    }
    out.push_str("      ]\n");
    out.push_str("    }\n");
    out.push_str("  ]\n");
    out.push('}');
    out
}
