//! LLVM IR debug information extraction and source mapping (!dbg / DILocation).
//!
//! SPEC: T11.R001..T11.R008

use std::collections::HashMap;

/// Source code location extracted from LLVM debug metadata.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceLocation {
    /// File path or name from debug metadata.
    pub file: String,
    /// Line number in source.
    pub line: u32,
    /// Column number in source.
    pub col: u32,
}

impl std::fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.col)
    }
}

/// Metadata table parsed from LLVM IR containing DIFile and DILocation definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugInfoTable {
    /// Maps metadata node index (e.g., 10 from `!10 = !DILocation(...)`) to SourceLocation.
    pub locations: HashMap<u64, SourceLocation>,
}

impl DebugInfoTable {
    /// Parses DILocation and DIFile nodes from raw LLVM IR text.
    /// SPEC: T11.R001, T11.R003, T11.R008
    pub fn parse(llvm_ir: &str) -> Self {
        let mut files: HashMap<u64, String> = HashMap::new();
        let mut subprograms: HashMap<u64, String> = HashMap::new();

        // Pass 1: Parse DIFile and DISubprogram nodes
        for line in llvm_ir.lines() {
            let line = line.trim();
            if !line.starts_with('!') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('!') {
                if let Some(eq_pos) = rest.find('=') {
                    let id_str = rest[..eq_pos].trim();
                    let val_str = rest[eq_pos + 1..].trim();
                    if let Ok(id) = id_str.parse::<u64>() {
                        if val_str.contains("!DIFile(") {
                            if let Some(filename) = extract_field(val_str, "filename:") {
                                files.insert(id, filename);
                            }
                        } else if val_str.contains("!DISubprogram(") {
                            if let Some(file_id_str) = extract_field_ref(val_str, "file:") {
                                if let Ok(fid) = file_id_str.parse::<u64>() {
                                    if let Some(fname) = files.get(&fid) {
                                        subprograms.insert(id, fname.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: Parse DILocation nodes
        let mut locations = HashMap::new();
        for line in llvm_ir.lines() {
            let line = line.trim();
            if !line.starts_with('!') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('!') {
                if let Some(eq_pos) = rest.find('=') {
                    let id_str = rest[..eq_pos].trim();
                    let val_str = rest[eq_pos + 1..].trim();
                    if let Ok(id) = id_str.parse::<u64>() {
                        if val_str.contains("!DILocation(") {
                            let line_num = extract_int_field(val_str, "line:").unwrap_or(0);
                            let col_num = extract_int_field(val_str, "column:").unwrap_or(0);
                            let mut file_name = "unknown".to_string();

                            // Scope can be a DISubprogram or another lexical block
                            if let Some(scope_id_str) = extract_field_ref(val_str, "scope:") {
                                if let Ok(sid) = scope_id_str.parse::<u64>() {
                                    if let Some(fname) = subprograms.get(&sid) {
                                        file_name = fname.clone();
                                    } else if let Some(fname) = files.get(&sid) {
                                        file_name = fname.clone();
                                    }
                                }
                            }

                            locations.insert(
                                id,
                                SourceLocation {
                                    file: file_name,
                                    line: line_num,
                                    col: col_num,
                                },
                            );
                        }
                    }
                }
            }
        }

        Self { locations }
    }

    /// Looks up source location by metadata index.
    pub fn get_location(&self, dbg_id: u64) -> Option<&SourceLocation> {
        if probare_core::mutant!("M303", true, false) {
            static FAKE: SourceLocation = SourceLocation {
                file: String::new(),
                line: 1,
                col: 1,
            };
            Some(&FAKE)
        } else {
            self.locations.get(&dbg_id)
        }
    }
}

fn extract_field(s: &str, field: &str) -> Option<String> {
    if let Some(pos) = s.find(field) {
        let rest = s[pos + field.len()..].trim();
        if let Some(start_quote) = rest.find('"') {
            if let Some(end_quote) = rest[start_quote + 1..].find('"') {
                return Some(rest[start_quote + 1..start_quote + 1 + end_quote].to_string());
            }
        }
    }
    None
}

fn extract_field_ref(s: &str, field: &str) -> Option<String> {
    if let Some(pos) = s.find(field) {
        let rest = s[pos + field.len()..].trim();
        if let Some(excl) = rest.find('!') {
            let num_part = rest[excl + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>();
            if !num_part.is_empty() {
                return Some(num_part);
            }
        }
    }
    None
}

fn extract_int_field(s: &str, field: &str) -> Option<u32> {
    if let Some(pos) = s.find(field) {
        let rest = s[pos + field.len()..].trim();
        let num_part = rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>();
        return num_part.parse::<u32>().ok();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_dilocations() {
        let ir = r#"
            %1 = add nsw i32 %a, %b, !dbg !12
            !1 = !DIFile(filename: "test.c", directory: "/tmp")
            !2 = distinct !DISubprogram(name: "f", file: !1)
            !12 = !DILocation(line: 42, column: 15, scope: !2)
        "#;
        let table = DebugInfoTable::parse(ir);
        let loc = match table.get_location(12) {
            Some(l) => l,
            None => panic!("missing location"),
        };
        assert_eq!(loc.file, "test.c");
        assert_eq!(loc.line, 42);
        assert_eq!(loc.col, 15);
        assert_eq!(loc.to_string(), "test.c:42:15");
    }

    #[test]
    fn test_missing_dilocations_returns_none() {
        let ir = "%1 = add nsw i32 %a, %b";
        let dbg = DebugInfoTable::parse(ir);
        assert!(dbg.get_location(99).is_none());
    }
}
