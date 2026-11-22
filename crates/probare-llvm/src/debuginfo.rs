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

/// Field descriptor extracted from DWARF `!DIDerivedType(tag: DW_TAG_member, ...)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfFieldInfo {
    /// Member field name.
    pub name: String,
    /// Byte offset inside the enclosing struct (`offset / 8`).
    pub offset_bytes: u64,
    /// Byte size of the field (`size / 8`).
    pub size_bytes: u64,
    /// Name of the embedded struct if this field's base type is a `DW_TAG_structure_type`.
    pub target_struct_name: Option<String>,
}

/// Struct descriptor extracted from DWARF `!DICompositeType(tag: DW_TAG_structure_type, ...)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DwarfStructInfo {
    /// Unqualified C struct tag name (e.g., `"list_head"`, `"usb_device"`).
    pub name: String,
    /// Source declaration line number used for deterministic source-order `type_id` assignment.
    pub line: u32,
    /// Total struct size in bytes (`size / 8`).
    pub size_bytes: u64,
    /// Ordered struct members.
    pub fields: Vec<DwarfFieldInfo>,
}

/// Metadata table parsed from LLVM IR containing DIFile and DILocation definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugInfoTable {
    /// Maps metadata node index (e.g., 10 from `!10 = !DILocation(...)`) to SourceLocation.
    pub locations: HashMap<u64, SourceLocation>,
    /// DWARF C struct definitions ordered by `(line, name)`.
    pub dwarf_structs: Vec<DwarfStructInfo>,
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
                        } else if val_str.contains("!DILexicalBlock(")
                            || val_str.contains("!DILexicalBlockFile(")
                        {
                            if let Some(file_id_str) = extract_field_ref(val_str, "file:") {
                                if let Ok(fid) = file_id_str.parse::<u64>() {
                                    if let Some(fname) = files.get(&fid) {
                                        subprograms.insert(id, fname.clone());
                                    }
                                }
                            } else if let Some(scope_id_str) = extract_field_ref(val_str, "scope:")
                            {
                                if let Ok(sid) = scope_id_str.parse::<u64>() {
                                    if let Some(fname) = subprograms.get(&sid) {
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

        let dwarf_structs = parse_dwarf_structs(llvm_ir);
        Self {
            locations,
            dwarf_structs,
        }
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

    /// Extracts per-basic-block first source line hints for `func_name` from raw `.ll` text.
    pub fn block_line_hints(&self, llvm_ir: &str, func_name: &str) -> HashMap<String, u32> {
        let mut hints: HashMap<String, u32> = HashMap::new();
        let def_marker = format!("@{func_name}(");
        let mut in_func = false;
        let mut cur_block = String::from("0");

        for raw in llvm_ir.lines() {
            let trimmed = raw.trim();
            if !in_func {
                if trimmed.starts_with("define ") && trimmed.contains(&def_marker) {
                    in_func = true;
                    // Count params in header to infer unnamed entry block label
                    if let Some(open) = trimmed.find(&def_marker) {
                        let after = &trimmed[open + def_marker.len()..];
                        if let Some(close) = after.find(')') {
                            let params_str = after[..close].trim();
                            let count = if params_str.is_empty() {
                                0
                            } else {
                                params_str.split(',').count()
                            };
                            cur_block = count.to_string();
                        }
                    }
                    if let Some(dbg_id) = extract_dbg_ref(trimmed) {
                        if let Some(loc) = self.get_location(dbg_id) {
                            if loc.line > 0 {
                                hints.entry(cur_block.clone()).or_insert(loc.line);
                            }
                        }
                    }
                }
                continue;
            }

            let body = trimmed.split(';').next().unwrap_or("").trim();
            if body == "}" {
                break;
            }
            if body.is_empty() {
                continue;
            }
            if body.ends_with(':') && !body.contains(' ') && !body.contains('=') {
                cur_block = body[..body.len() - 1].trim_start_matches('%').to_string();
                continue;
            }
            if let Some(dbg_id) = extract_dbg_ref(body) {
                if let Some(loc) = self.get_location(dbg_id) {
                    if loc.line > 0 {
                        hints.entry(cur_block.clone()).or_insert(loc.line);
                    }
                }
            }
        }

        hints
    }
}

fn extract_dbg_ref(line: &str) -> Option<u64> {
    let idx = line.find("!dbg !")?;
    let rest = &line[idx + "!dbg !".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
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

fn extract_u64_field(s: &str, field: &str) -> Option<u64> {
    if let Some(pos) = s.find(field) {
        let rest = s[pos + field.len()..].trim();
        let num_part = rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>();
        return num_part.parse::<u64>().ok();
    }
    None
}

fn parse_dwarf_structs(llvm_ir: &str) -> Vec<DwarfStructInfo> {
    let mut meta: HashMap<u64, &str> = HashMap::new();
    let mut struct_names_by_node: HashMap<u64, String> = HashMap::new();

    for raw in llvm_ir.lines() {
        let trimmed = raw.trim();
        let Some(rest) = trimmed.strip_prefix('!') else {
            continue;
        };
        let Some(eq_pos) = rest.find('=') else {
            continue;
        };
        let id_str = rest[..eq_pos].trim();
        let val_str = rest[eq_pos + 1..].trim();
        if let Ok(id) = id_str.parse::<u64>() {
            meta.insert(id, val_str);
            if val_str.contains("!DICompositeType(") && val_str.contains("DW_TAG_structure_type") {
                if let Some(sname) = extract_field(val_str, "name:") {
                    if !sname.is_empty() {
                        struct_names_by_node.insert(id, sname);
                    }
                }
            }
        }
    }

    let resolve_struct_base = |mut tid: u64| -> Option<String> {
        for _ in 0..8 {
            if let Some(sn) = struct_names_by_node.get(&tid) {
                return Some(sn.clone());
            }
            let v = meta.get(&tid)?;
            if v.contains("!DIDerivedType(") {
                let next_s = extract_field_ref(v, "baseType:")?;
                tid = next_s.parse::<u64>().ok()?;
            } else {
                return None;
            }
        }
        None
    };

    let mut out: Vec<DwarfStructInfo> = Vec::new();
    for (&_id, &val_str) in &meta {
        if !val_str.contains("!DICompositeType(") || !val_str.contains("DW_TAG_structure_type") {
            continue;
        }
        let Some(sname) = extract_field(val_str, "name:") else {
            continue;
        };
        if sname.is_empty() {
            continue;
        }
        let line = extract_int_field(val_str, "line:").unwrap_or(0);
        let size_bytes = extract_u64_field(val_str, "size:").unwrap_or(0) / 8;
        let mut fields = Vec::new();
        if let Some(elem_ref) = extract_field_ref(val_str, "elements:") {
            if let Ok(eid) = elem_ref.parse::<u64>() {
                if let Some(&elist) = meta.get(&eid) {
                    if let (Some(lb), Some(rb)) = (elist.find('{'), elist.rfind('}')) {
                        for part in elist[lb + 1..rb].split(',') {
                            let pt = part.trim().trim_start_matches('!');
                            if let Ok(mid) = pt.parse::<u64>() {
                                if let Some(&mval) = meta.get(&mid) {
                                    if mval.contains("DW_TAG_member") {
                                        let fname = extract_field(mval, "name:")
                                            .unwrap_or_else(|| format!("field_{}", fields.len()));
                                        let fsize =
                                            extract_u64_field(mval, "size:").unwrap_or(0) / 8;
                                        let foff =
                                            extract_u64_field(mval, "offset:").unwrap_or(0) / 8;
                                        let target_struct_name =
                                            extract_field_ref(mval, "baseType:")
                                                .and_then(|s| s.parse::<u64>().ok())
                                                .and_then(resolve_struct_base);
                                        fields.push(DwarfFieldInfo {
                                            name: fname,
                                            offset_bytes: foff,
                                            size_bytes: fsize,
                                            target_struct_name,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        out.push(DwarfStructInfo {
            name: sname,
            line,
            size_bytes,
            fields,
        });
    }

    out.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.name.cmp(&b.name)));
    out.dedup_by(|a, b| a.name == b.name);
    out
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
