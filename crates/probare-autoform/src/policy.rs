//! Hand-written Policy TOML parser (zero external crates).
//! Sections: `memory_safety`, `concurrency`, `side_channels`, `isolation`,
//! `type_safety`, `information_flow`, `kernel_specific`.

use std::collections::HashMap;

/// Policy parse/validation error.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum PolicyError {
    Syntax { line: usize, why: String },
    UnknownSection(String),
    Conflict { a: String, b: String },
    UnknownFunction(String),
    InvalidSmt(String),
}

/// One assumption: function/param/constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assumption {
    /// Target function name.
    pub function: String,
    /// Parameter name.
    pub param: String,
    /// SMT-LIB2 constraint S-expression.
    pub constraint: String,
}

/// One target glob pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Glob pattern (supports `*` and `?`).
    pub pattern: String,
}

/// A policy section's toggles, assumptions, targets, and optional nested subtable toggles.
#[derive(Debug, Clone, Default)]
pub struct Section {
    /// Property toggle map (`name -> enabled`).
    pub enabled: HashMap<String, bool>,
    /// Scoped assumptions.
    pub assumptions: Vec<Assumption>,
    /// Function/path target globs.
    pub targets: Vec<Target>,
}

/// Full policy AST across all 7 normative sections.
#[derive(Debug, Clone, Default)]
pub struct PolicyAst {
    /// Memory safety toggles (AddNsw, Oob, UAF, etc.).
    pub memory_safety: Section,
    /// Concurrency toggles (DataRace, TOCTOU, LockOrderViolation, etc.).
    pub concurrency: Section,
    /// Side-channel toggles (SpectreV1/V2, Meltdown, CacheTiming).
    pub side_channels: Section,
    /// Isolation toggles.
    pub isolation: Section,
    /// Type/CFI safety toggles.
    pub type_safety: Section,
    /// Information-flow / taint toggles.
    pub information_flow: Section,
    /// Linux kernel-specific toggles (PageTable, Slab, RCU, DMA).
    pub kernel_specific: Section,
}

impl PolicyAst {
    /// Does this policy enable a named VC template?
    pub fn enables(&self, name: &str) -> bool {
        let sec = self.section_for(name);
        sec.enabled.get(name).copied().unwrap_or(false)
    }

    /// Returns whether `fn_name` matches at least one target glob in the section for `prop`,
    /// or `true` if no target filter is specified.
    pub fn matches_target(&self, prop: &str, fn_name: &str) -> bool {
        let sec = self.section_for(prop);
        if sec.targets.is_empty() {
            return true;
        }
        sec.targets.iter().any(|t| glob_match(&t.pattern, fn_name))
    }

    fn section_for(&self, name: &str) -> &Section {
        match name {
            "AddNsw"
            | "SubNsw"
            | "MulNsw"
            | "DivZero"
            | "ShiftRange"
            | "Oob"
            | "UseAfterFree"
            | "DoubleFree"
            | "HeapCorruption"
            | "RefcountUnderflow" => &self.memory_safety,
            "DataRace"
            | "TOCTOU"
            | "LockOrderViolation"
            | "IRQReentry"
            | "PreemptCountUnderflow" => &self.concurrency,
            "SpectreV1" | "SpectreV2" | "Meltdown" | "CacheTiming" => &self.side_channels,
            "PageTableCorruption"
            | "SlabCorruption"
            | "RCUStall"
            | "DMAConsistencyViolation" => &self.kernel_specific,
            "TypeConfusion" | "CfiViolation" => &self.type_safety,
            "TaintSink" => &self.information_flow,
            _ => &self.isolation,
        }
    }

    fn section_mut(&mut self, name: &str) -> &mut Section {
        let root = name.split('.').next().unwrap_or(name);
        match root {
            "memory_safety" => &mut self.memory_safety,
            "concurrency" => &mut self.concurrency,
            "side_channels" => &mut self.side_channels,
            "isolation" => &mut self.isolation,
            "type_safety" => &mut self.type_safety,
            "information_flow" => &mut self.information_flow,
            "kernel_specific" => &mut self.kernel_specific,
            _ => &mut self.isolation,
        }
    }

    /// Validate: no conflicting toggles, all referenced functions exist, all SMT constraints well-formed.
    pub fn validate(&self, known_fns: &[String]) -> Result<(), PolicyError> {
        for sec in [
            &self.memory_safety,
            &self.concurrency,
            &self.side_channels,
            &self.isolation,
            &self.type_safety,
            &self.information_flow,
            &self.kernel_specific,
        ] {
            for a in &sec.assumptions {
                if !known_fns.contains(&a.function) {
                    return Err(PolicyError::UnknownFunction(a.function.clone()));
                }
                if !is_balanced_smt(&a.constraint) {
                    return Err(PolicyError::InvalidSmt(a.constraint.clone()));
                }
            }
        }
        if self.side_channels.enabled.get("SpectreV1") == Some(&true)
            && self.side_channels.enabled.get("allow_unfenced_load") == Some(&true)
        {
            return Err(PolicyError::Conflict {
                a: "SpectreV1".into(),
                b: "allow_unfenced_load".into(),
            });
        }
        if self.memory_safety.enabled.get("Oob") == Some(&true)
            && self.memory_safety.enabled.get("disable_bounds_check") == Some(&true)
        {
            return Err(PolicyError::Conflict {
                a: "Oob".into(),
                b: "disable_bounds_check".into(),
            });
        }
        Ok(())
    }
}

fn is_balanced_smt(s: &str) -> bool {
    let trimmed = s.trim();
    if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
        return false;
    }
    let mut depth = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// Deterministic glob matcher (`*` matches any sequence, `?` matches single char).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Strip inline `#` comment outside double-quoted strings.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'"' if i == 0 || bytes[i - 1] != b'\\' => in_str = !in_str,
            b'#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Parse policy TOML (`[section]`, `[section.sub]`, `key = value`, inline arrays, multiline `"""`, `[[assumption]]`).
pub fn parse_policy(src: &str) -> Result<PolicyAst, PolicyError> {
    let mut ast = PolicyAst::default();
    let mut cur = String::from("isolation");
    let mut in_assume = false;
    let mut pending = Assumption {
        function: String::new(),
        param: String::new(),
        constraint: String::new(),
    };
    let lines: Vec<&str> = src.lines().collect();
    let mut ln = 0usize;
    while ln < lines.len() {
        let raw = strip_comment(lines[ln]).trim();
        ln += 1;
        if raw.is_empty() {
            continue;
        }
        if raw.starts_with("[[") && raw.ends_with("]]") {
            let hdr = raw[2..raw.len() - 2].trim();
            in_assume = hdr == "assumption" || hdr.ends_with(".assumption");
            if in_assume {
                if let Some((sec_prefix, _)) = hdr.split_once('.') {
                    cur = sec_prefix.to_string();
                }
                pending = Assumption {
                    function: String::new(),
                    param: String::new(),
                    constraint: String::new(),
                };
            }
            continue;
        }
        if raw.starts_with('[') && raw.ends_with(']') {
            let header = raw[1..raw.len() - 1].trim();
            let root = header.split('.').next().unwrap_or(header);
            if !matches!(
                root,
                "memory_safety"
                    | "concurrency"
                    | "side_channels"
                    | "isolation"
                    | "type_safety"
                    | "information_flow"
                    | "kernel_specific"
            ) {
                return Err(PolicyError::UnknownSection(header.to_string()));
            }
            cur = header.to_string();
            in_assume = false;
            continue;
        }
        let Some((k, v_first)) = raw.split_once('=') else {
            return Err(PolicyError::Syntax {
                line: ln,
                why: "expected key=value".into(),
            });
        };
        let k = k.trim();
        let mut v = v_first.trim().to_string();
        // Multiline `"""..."""` string support.
        if v.starts_with("\"\"\"") {
            let mut acc = v.trim_start_matches("\"\"\"").to_string();
            while !acc.ends_with("\"\"\"") && ln < lines.len() {
                acc.push('\n');
                acc.push_str(lines[ln]);
                ln += 1;
            }
            v = acc.trim_end_matches("\"\"\"").trim().to_string();
        }
        // Multiline inline array `[...]` support.
        if v.starts_with('[') && !v.ends_with(']') {
            while !v.trim_end().ends_with(']') && ln < lines.len() {
                v.push(' ');
                v.push_str(strip_comment(lines[ln]).trim());
                ln += 1;
            }
        }
        if in_assume {
            let val = v.trim().trim_matches('"').to_string();
            match k {
                "function" => pending.function = val,
                "param" => pending.param = val,
                "constraint" => {
                    pending.constraint = val;
                    let sec = ast.section_mut(&cur);
                    sec.assumptions.push(pending.clone());
                }
                _ => {
                    return Err(PolicyError::Syntax {
                        line: ln,
                        why: format!("bad assumption key '{k}'"),
                    });
                }
            }
        } else if k == "targets" {
            let sec = ast.section_mut(&cur);
            for t in v.trim_matches(|c| c == '[' || c == ']').split(',') {
                let pat = t.trim().trim_matches('"');
                if !pat.is_empty() {
                    sec.targets.push(Target {
                        pattern: pat.into(),
                    });
                }
            }
        } else {
            let b = match v.trim() {
                "true" => true,
                "false" => false,
                other => {
                    return Err(PolicyError::Syntax {
                        line: ln,
                        why: format!("expected boolean, found '{other}'"),
                    });
                }
            };
            ast.section_mut(&cur).enabled.insert(k.into(), b);
        }
    }
    Ok(ast)
}
