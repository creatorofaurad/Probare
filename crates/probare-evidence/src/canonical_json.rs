//! Canonical JSON serialization: sorted keys, no whitespace, LF line endings,
//! integer or string numbers only (no floats).
//!
//! SPEC: T13.R016..T13.R018

use std::collections::BTreeMap;

/// Value representation for canonical JSON formatting without floats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonValue {
    /// Null literal
    Null,
    /// Boolean literal
    Bool(bool),
    /// Integer number
    Int(i64),
    /// String literal
    String(String),
    /// Array of items
    Array(Vec<JsonValue>),
    /// Object with sorted keys
    Object(BTreeMap<String, JsonValue>),
}

/// Serializes a JsonValue to canonical JSON string.
pub fn to_canonical_json(val: &JsonValue) -> String {
    match val {
        JsonValue::Null => "null".to_string(),
        JsonValue::Bool(b) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        JsonValue::Int(n) => n.to_string(),
        JsonValue::String(s) => escape_string(s),
        JsonValue::Array(arr) => {
            let items: Vec<String> = arr.iter().map(to_canonical_json).collect();
            format!("[{}]", items.join(","))
        }
        JsonValue::Object(map) => {
            let mut entries: Vec<String> = Vec::new();
            for (k, v) in map {
                entries.push(format!("{}:{}", escape_string(k), to_canonical_json(v)));
            }
            format!("{{{}}}", entries.join(","))
        }
    }
}

fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_json_sorting() {
        let mut map = BTreeMap::new();
        map.insert("z".to_string(), JsonValue::Int(1));
        map.insert("a".to_string(), JsonValue::String("foo".to_string()));
        let s = to_canonical_json(&JsonValue::Object(map));
        assert_eq!(s, "{\"a\":\"foo\",\"z\":1}");
    }
}
