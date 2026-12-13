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

fn json_opt_str(opt: Option<&str>) -> String {
    match opt {
        Some(s) => format!("\"{}\"", escape_json(s)),
        None => "null".to_string(),
    }
}

/// Emits a structured JSON report.
pub fn emit_json(report: &ReportData) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\n  \"schema_version\": \"{}\",\n  \"spec_version\": \"{}\",\n  \"outcome\": \"{}\",\n  \"reason\": {},\n  \"vacuous\": {},\n  \"solvers\": [\n",
        escape_json(&report.schema_version),
        escape_json(&report.spec_version),
        escape_json(&report.outcome),
        json_opt_str(report.reason.as_deref()),
        report.vacuous,
    );
    for (i, s) in report.solvers.iter().enumerate() {
        let comma = if i + 1 < report.solvers.len() {
            ","
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "    {{\n      \"name\": \"{}\",\n      \"version\": {},\n      \"approved\": {}\n    }}{comma}",
            escape_json(&s.name),
            json_opt_str(s.version.as_deref()),
            s.approved,
        );
    }
    out.push_str("  ],\n  \"functions\": [\n");
    for (i, func) in report.functions.iter().enumerate() {
        emit_function(&mut out, func, "    ");
        out.push_str(if i + 1 < report.functions.len() {
            ",\n"
        } else {
            "\n"
        });
    }
    out.push_str("  ]\n}");
    out
}

fn emit_function(out: &mut String, func: &FunctionData, indent: &str) {
    let _ = writeln!(
        out,
        "{indent}{{\n{indent}  \"name\": \"{}\",\n{indent}  \"outcome\": \"{}\",\n{indent}  \"vacuous\": {},\n{indent}  \"obligations\": [",
        escape_json(&func.name),
        escape_json(&func.outcome),
        func.vacuous,
    );
    let child_indent = format!("{indent}    ");
    for (j, ob) in func.obligations.iter().enumerate() {
        emit_obligation(out, ob, &child_indent);
        out.push_str(if j + 1 < func.obligations.len() {
            ",\n"
        } else {
            "\n"
        });
    }
    let _ = write!(out, "{indent}  ]\n{indent}}}");
}

fn emit_obligation(out: &mut String, ob: &ObligationData, indent: &str) {
    let defaulted: Vec<String> = ob
        .replay_defaulted_params
        .iter()
        .map(|p| format!("\"{}\"", escape_json(p)))
        .collect();
    let _ = write!(
        out,
        "{indent}{{\n\
         {indent}  \"id\": {},\n\
         {indent}  \"label\": \"{}\",\n\
         {indent}  \"span\": {{ \"start\": {}, \"end\": {} }},\n\
         {indent}  \"outcome\": \"{}\",\n\
         {indent}  \"reason\": {},\n\
         {indent}  \"z3_answer\": \"{}\",\n\
         {indent}  \"cvc5_answer\": \"{}\",\n\
         {indent}  \"replay_result\": \"{}\",\n\
         {indent}  \"solver_text\": \"{}\",\n\
         {indent}  \"solver_unsound_suspected\": {},\n\
         {indent}  \"replay_defaulted_params\": [{}]",
        ob.id,
        escape_json(&ob.label),
        ob.span_start,
        ob.span_end,
        escape_json(&ob.outcome),
        json_opt_str(ob.reason.as_deref()),
        escape_json(&ob.z3_answer),
        escape_json(&ob.cvc5_answer),
        escape_json(&ob.replay_result),
        escape_json(&ob.solver_text),
        ob.solver_unsound_suspected,
        defaulted.join(", "),
    );
    if let Some(ref m) = ob.model_json {
        let _ = writeln!(out, ",\n{indent}  \"model\": {m}");
    } else {
        out.push('\n');
    }
    let _ = write!(out, "{indent}}}");
}
