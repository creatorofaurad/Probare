//! JSON report emitter for machine-readable verification outputs.

use std::fmt::Write;

use crate::{FunctionData, ObligationData, ReportData};

/// Escapes a string for JSON emission according to RFC 8259.
pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Emits a structured JSON report.
pub fn emit_json(report: &ReportData) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"schema_version\": \"{}\",\n",
        escape_json(&report.schema_version)
    ));
    out.push_str(&format!(
        "  \"spec_version\": \"{}\",\n",
        escape_json(&report.spec_version)
    ));
    out.push_str(&format!(
        "  \"outcome\": \"{}\",\n",
        escape_json(&report.outcome)
    ));

    if let Some(ref reason) = report.reason {
        out.push_str(&format!("  \"reason\": \"{}\",\n", escape_json(reason)));
    } else {
        out.push_str("  \"reason\": null,\n");
    }
    out.push_str(&format!("  \"vacuous\": {},\n", report.vacuous));

    out.push_str("  \"solvers\": [\n");
    for (i, s) in report.solvers.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"name\": \"{}\",\n", escape_json(&s.name)));
        if let Some(ref v) = s.version {
            out.push_str(&format!("      \"version\": \"{}\",\n", escape_json(v)));
        } else {
            out.push_str("      \"version\": null,\n");
        }
        out.push_str(&format!("      \"approved\": {}\n", s.approved));
        out.push_str("    }");
        if i + 1 < report.solvers.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ],\n");

    out.push_str("  \"functions\": [\n");
    for (i, func) in report.functions.iter().enumerate() {
        emit_function(&mut out, func, "    ");
        if i + 1 < report.functions.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n");
    out.push('}');
    out
}

fn emit_function(out: &mut String, func: &FunctionData, indent: &str) {
    out.push_str(indent);
    out.push_str("{\n");
    out.push_str(&format!(
        "{indent}  \"name\": \"{}\",\n",
        escape_json(&func.name)
    ));
    out.push_str(&format!(
        "{indent}  \"outcome\": \"{}\",\n",
        escape_json(&func.outcome)
    ));
    out.push_str(&format!("{indent}  \"vacuous\": {},\n", func.vacuous));
    out.push_str(&format!("{indent}  \"obligations\": [\n"));

    for (j, ob) in func.obligations.iter().enumerate() {
        emit_obligation(out, ob, &format!("{indent}    "));
        if j + 1 < func.obligations.len() {
            out.push(',');
        }
        out.push('\n');
    }

    out.push_str(&format!("{indent}  ]\n"));
    out.push_str(indent);
    out.push('}');
}

fn emit_obligation(out: &mut String, ob: &ObligationData, indent: &str) {
    out.push_str(indent);
    out.push_str("{\n");
    out.push_str(&format!("{indent}  \"id\": {},\n", ob.id));
    out.push_str(&format!(
        "{indent}  \"label\": \"{}\",\n",
        escape_json(&ob.label)
    ));
    out.push_str(&format!(
        "{indent}  \"span\": {{ \"start\": {}, \"end\": {} }},\n",
        ob.span_start, ob.span_end
    ));
    out.push_str(&format!(
        "{indent}  \"outcome\": \"{}\",\n",
        escape_json(&ob.outcome)
    ));

    if let Some(ref r) = ob.reason {
        out.push_str(&format!("{indent}  \"reason\": \"{}\",\n", escape_json(r)));
    } else {
        out.push_str(&format!("{indent}  \"reason\": null,\n"));
    }

    out.push_str(&format!(
        "{indent}  \"z3_answer\": \"{}\",\n",
        escape_json(&ob.z3_answer)
    ));
    out.push_str(&format!(
        "{indent}  \"cvc5_answer\": \"{}\",\n",
        escape_json(&ob.cvc5_answer)
    ));
    out.push_str(&format!(
        "{indent}  \"replay_result\": \"{}\",\n",
        escape_json(&ob.replay_result)
    ));
    out.push_str(&format!(
        "{indent}  \"solver_text\": \"{}\",\n",
        escape_json(&ob.solver_text)
    ));
    out.push_str(&format!(
        "{indent}  \"solver_unsound_suspected\": {},\n",
        ob.solver_unsound_suspected
    ));

    let defaulted_strs: Vec<String> = ob
        .replay_defaulted_params
        .iter()
        .map(|p| format!("\"{}\"", escape_json(p)))
        .collect();
    out.push_str(&format!(
        "{indent}  \"replay_defaulted_params\": [{}]",
        defaulted_strs.join(", ")
    ));

    if let Some(ref m) = ob.model_json {
        out.push_str(",\n");
        out.push_str(&format!("{indent}  \"model\": {m}\n"));
    } else {
        out.push('\n');
    }

    out.push_str(indent);
    out.push('}');
}
