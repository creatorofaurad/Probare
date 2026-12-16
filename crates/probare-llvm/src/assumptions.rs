//! Parameter assumption annotations, metadata parsing, caller bounds, and size caps.
//!
//! Eliminates false positives caused by unconstrained symbolic arguments or
//! external size loads while preserving soundness against user-declared or
//! caller-inferred invariants.

use std::collections::BTreeMap;

use probare_ir::{from_twos_complement, to_twos_complement, Formula, Term};

/// Explicit numeric and buffer-size constraints attached to a single parameter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamAssumption {
    /// Minimum signed/unsigned integer value (`x >= min`).
    pub min: Option<i128>,
    /// Maximum integer value (`x <= max`).
    pub max: Option<i128>,
    /// LLVM `range(lo, hi)` modular half-open interval `[lo, hi)`.
    pub half_open_range: Option<(i128, i128)>,
    /// Minimum valid byte size for pointer parameters (`p.size >= min_bytes`).
    pub min_bytes: Option<u64>,
    /// Maximum valid byte size for pointer parameters (`p.size <= max_bytes`).
    pub max_bytes: Option<u64>,
    /// LLVM `dereferenceable_or_null(N)` bound (`p.size == 0 || p.size >= N`).
    pub deref_or_null_bytes: Option<u64>,
    /// Require pointer parameter to have nonzero backing size (`p.size >= 1`).
    pub non_null: bool,
}

impl ParamAssumption {
    /// Merges tighter constraints from `other` into `self` (`max(mins)`, `min(maxes)`).
    pub fn merge_tighter(&mut self, other: &ParamAssumption) {
        self.min = match (self.min, other.min) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.max = match (self.max, other.max) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if self.half_open_range.is_none() {
            self.half_open_range = other.half_open_range;
        }
        self.min_bytes = match (self.min_bytes, other.min_bytes) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.max_bytes = match (self.max_bytes, other.max_bytes) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.deref_or_null_bytes = match (self.deref_or_null_bytes, other.deref_or_null_bytes) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.non_null |= other.non_null;
    }
}

/// Per-function verification assumptions combining sidecar JSON, `!assume` metadata,
/// caller-inferred parameter ranges, and `--max-size` overrides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FunctionAssumptions {
    /// Constraints keyed by parameter name (`"*"` acts as wildcard param default if present).
    pub params: BTreeMap<String, ParamAssumption>,
    /// Per-function `--max-size` cap override (if specified).
    pub max_size: Option<u64>,
}

impl FunctionAssumptions {
    /// Returns the combined parameter assumption for `(pname, idx)` if any exist.
    pub fn merged_for_param(&self, pname: &str, idx: usize) -> Option<ParamAssumption> {
        let mut out = ParamAssumption::default();
        let mut hit = false;
        let idx_key = idx.to_string();
        let arg_key = format!("arg{idx}");
        for key in ["*", pname, &idx_key, &arg_key] {
            if let Some(a) = self.params.get(key) {
                out.merge_tighter(a);
                hit = true;
            }
        }
        if hit {
            Some(out)
        } else {
            None
        }
    }

    /// Merges another `FunctionAssumptions` entry into `self`.
    pub fn merge_from(&mut self, other: &FunctionAssumptions) {
        for (k, v) in &other.params {
            self.params
                .entry(k.clone())
                .and_modify(|e| e.merge_tighter(v))
                .or_insert_with(|| v.clone());
        }
        self.max_size = match (self.max_size, other.max_size) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// Top-level verification configuration passed through `verify_module_with_config`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifyOptions {
    /// Loop unwind bound `K` (`1..=MAX_UNWIND_BOUND`).
    pub unwind_bound: u64,
    /// Solver mode (`None` or `Some("dual")`).
    pub solver: Option<String>,
    /// Rejected legacy `--unbounded` flag.
    pub unbounded: bool,
    /// Optional subset of function names to verify (`--func name1,name2`).
    pub funcs: Option<Vec<String>>,
    /// Global upper bound on symbolic size/length parameters & size loads (`--max-size N`).
    pub max_size: Option<u64>,
    /// Per-function assumption overrides (`--assume file.json`), plus wildcard `"*"`.
    pub assumptions: BTreeMap<String, FunctionAssumptions>,
    /// Opt-in DWARF contract mode (`--assume-dwarf-sizes`): infer pointer param `min_bytes`
    /// and non-null contracts from DWARF pointee struct/type metadata when present.
    pub assume_dwarf_sizes: bool,
}

/// Returns true when a parameter or variable name represents a byte length, size, count, or offset.
pub fn is_size_like_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('.').next().unwrap_or(&lower);
    matches!(
        base,
        "len"
            | "size"
            | "sz"
            | "count"
            | "cnt"
            | "nr"
            | "num"
            | "n"
            | "offset"
            | "off"
            | "bytes"
            | "nbytes"
            | "buflen"
            | "datalen"
            | "data_len"
            | "headlen"
            | "optlen"
            | "addr_len"
            | "namelen"
            | "ivsize"
            | "nr_slots"
            | "stride"
            | "npages"
    ) || lower.contains("len")
        || lower.contains("size")
        || lower.contains("count")
        || lower.contains("bytes")
        || lower.contains("offset")
}

/// Resolves the effective assumptions for `func_name` combining global `--assume` wildcard `"*"`,
/// function-specific `--assume`, metadata annotations attached to the function, and inferred caller bounds.
pub fn resolve_function_assumptions(
    func_name: &str,
    fn_meta: &FunctionAssumptions,
    cli_map: &BTreeMap<String, FunctionAssumptions>,
    caller_inferred: Option<&FunctionAssumptions>,
    global_max_size: Option<u64>,
) -> FunctionAssumptions {
    let mut merged = FunctionAssumptions::default();
    if let Some(wild) = cli_map.get("*") {
        merged.merge_from(wild);
    }
    if let Some(exact) = cli_map.get(func_name) {
        merged.merge_from(exact);
    }
    merged.merge_from(fn_meta);
    if let Some(caller) = caller_inferred {
        merged.merge_from(caller);
    }
    if let Some(ms) = global_max_size {
        merged.max_size = Some(merged.max_size.map_or(ms, |cur| cur.min(ms)));
    }
    merged
}

/// Builds a modular LLVM half-open `[lo, hi)` range formula on `term` (width `w`).
pub fn half_open_range_formula(term: &Term, w: u32, lo: i128, hi: i128) -> Option<Formula> {
    if w == 0 || w > 128 {
        return None;
    }
    let lo_u = to_twos_complement(lo, w);
    let hi_u = to_twos_complement(hi, w);
    match lo_u.cmp(&hi_u) {
        std::cmp::Ordering::Less => Some(Formula::and(vec![
            Formula::BvUGe(Box::new(term.clone()), Box::new(Term::bv_lit(lo_u, w))),
            Formula::BvULt(Box::new(term.clone()), Box::new(Term::bv_lit(hi_u, w))),
        ])),
        std::cmp::Ordering::Greater => Some(Formula::or(vec![
            Formula::BvUGe(Box::new(term.clone()), Box::new(Term::bv_lit(lo_u, w))),
            Formula::BvULt(Box::new(term.clone()), Box::new(Term::bv_lit(hi_u, w))),
        ])),
        std::cmp::Ordering::Equal => None,
    }
}

/// Converts integer-range assumptions (`min`, `max`, `half_open_range`, `--max-size`) on scalar `Term` into SMT formulas.
pub fn int_assumption_formulas(
    term: &Term,
    w: u32,
    pname: &str,
    idx: usize,
    assumptions: &FunctionAssumptions,
) -> Vec<Formula> {
    if w == 0 || w > 128 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let max_unsigned: u128 = if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    };

    if let Some(pa) = assumptions.merged_for_param(pname, idx) {
        let use_signed = matches!(pa.min, Some(m) if m < 0) || matches!(pa.max, Some(m) if m < 0);
        if let Some(min_v) = pa.min {
            if use_signed {
                let lit = Term::bv_lit(to_twos_complement(min_v, w), w);
                out.push(Formula::BvSGe(Box::new(term.clone()), Box::new(lit)));
            } else if let Ok(u) = u128::try_from(min_v) {
                if u <= max_unsigned {
                    out.push(Formula::BvUGe(
                        Box::new(term.clone()),
                        Box::new(Term::bv_lit(u, w)),
                    ));
                }
            }
        }
        if let Some(max_v) = pa.max {
            if use_signed {
                let lit = Term::bv_lit(to_twos_complement(max_v, w), w);
                out.push(Formula::BvSLe(Box::new(term.clone()), Box::new(lit)));
            } else if let Ok(u) = u128::try_from(max_v) {
                let capped = u.min(max_unsigned);
                out.push(Formula::BvULe(
                    Box::new(term.clone()),
                    Box::new(Term::bv_lit(capped, w)),
                ));
            }
        }
        if let Some((lo, hi)) = pa.half_open_range {
            if let Some(rf) = half_open_range_formula(term, w, lo, hi) {
                out.push(rf);
            }
        }
    }

    if let Some(cap) = assumptions.max_size {
        if is_size_like_name(pname) {
            let capped = (cap as u128).min(max_unsigned);
            out.push(Formula::BvULe(
                Box::new(term.clone()),
                Box::new(Term::bv_lit(capped, w)),
            ));
        }
    }

    out
}

/// Converts pointer-size assumptions (`min_bytes`, `max_bytes`, `non_null`) on `sz_term` (BV64)
/// into SMT formulas.
pub fn ptr_size_assumption_formulas(
    sz_term: &Term,
    pname: &str,
    idx: usize,
    assumptions: &FunctionAssumptions,
) -> Vec<Formula> {
    let mut out = Vec::new();
    if let Some(pa) = assumptions.merged_for_param(pname, idx) {
        let min_req = pa
            .min_bytes
            .or_else(|| pa.min.and_then(|v| u64::try_from(v).ok()))
            .unwrap_or(0)
            .max(if pa.non_null { 1 } else { 0 });
        if min_req > 0 {
            out.push(Formula::BvUGe(
                Box::new(sz_term.clone()),
                Box::new(Term::bv_lit(min_req as u128, 64)),
            ));
        }
        if let Some(max_b) = pa.max_bytes {
            out.push(Formula::BvULe(
                Box::new(sz_term.clone()),
                Box::new(Term::bv_lit(max_b as u128, 64)),
            ));
        }
        if let Some(don) = pa.deref_or_null_bytes.filter(|&n| n > 0) {
            out.push(Formula::or(vec![
                Formula::eq(sz_term.clone(), Term::bv_lit(0, 64)),
                Formula::BvUGe(
                    Box::new(sz_term.clone()),
                    Box::new(Term::bv_lit(don as u128, 64)),
                ),
            ]));
        }
    }
    out
}

/// Appends an upper cap `0 <= val <= cap` for symbolic size-typed values when `--max-size` is active.
pub fn cap_symbolic_size_formula(term: &Term, w: u32, max_size: Option<u64>) -> Option<Formula> {
    let cap = max_size?;
    if w == 0 || w > 128 {
        return None;
    }
    let max_unsigned: u128 = if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    };
    let capped = (cap as u128).min(max_unsigned);
    Some(Formula::BvULe(
        Box::new(term.clone()),
        Box::new(Term::bv_lit(capped, w)),
    ))
}

/// Parses LLVM metadata directives like `!{!"0 <= len <= 4096"}` or
/// `!{!"param", !"len", i64 0, i64 4096}` or `!{!"min_bytes:skb:256"}` into `FunctionAssumptions`.
pub fn parse_llvm_assume_spec(spec: &str, dst: &mut FunctionAssumptions) {
    let s = spec.trim();
    if s.is_empty() {
        return;
    }
    // Check `min_bytes:param:N` or `max_bytes:param:N`
    let parts: Vec<&str> = s.split(':').map(str::trim).collect();
    if parts.len() == 3 {
        if let Ok(n) = parts[2].parse::<u64>() {
            let entry = dst.params.entry(parts[1].to_string()).or_default();
            match parts[0] {
                "min_bytes" | "ptr_size" => {
                    entry.min_bytes = Some(entry.min_bytes.map_or(n, |cur| cur.max(n)));
                    return;
                }
                "max_bytes" => {
                    entry.max_bytes = Some(entry.max_bytes.map_or(n, |cur| cur.min(n)));
                    return;
                }
                _ => {}
            }
        }
    }
    // Check range forms: `MIN <= VAR <= MAX` or `MIN < VAR < MAX` or `VAR <= MAX` or `VAR >= MIN`
    let norm = s.replace("<=", " <= ").replace(">=", " >= ");
    let toks: Vec<&str> = norm.split_whitespace().collect();
    if toks.len() == 5 && toks[1] == "<=" && toks[3] == "<=" {
        if let (Ok(lo), Ok(hi)) = (toks[0].parse::<i128>(), toks[4].parse::<i128>()) {
            let entry = dst
                .params
                .entry(toks[2].trim_start_matches('%').to_string())
                .or_default();
            entry.merge_tighter(&ParamAssumption {
                min: Some(lo),
                max: Some(hi),
                ..Default::default()
            });
            return;
        }
    }
    if toks.len() == 3 {
        let lhs = toks[0].trim_start_matches('%');
        if let Ok(val) = toks[2].parse::<i128>() {
            let entry = dst.params.entry(lhs.to_string()).or_default();
            match toks[1] {
                "<=" => entry.merge_tighter(&ParamAssumption {
                    max: Some(val),
                    ..Default::default()
                }),
                ">=" => entry.merge_tighter(&ParamAssumption {
                    min: Some(val),
                    ..Default::default()
                }),
                _ => {}
            }
        }
    }
}

/// Parses a structured `!N = !{ ... }` metadata node string for assumptions.
pub fn parse_metadata_node_assumptions(body: &str) -> FunctionAssumptions {
    let mut fa = FunctionAssumptions::default();
    let trimmed = body.trim();
    let inner = trimmed
        .strip_prefix("!{")
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(trimmed);

    // Collect quoted string items `!\"...\"` and typed integer literals `i64 N`
    let mut strs = Vec::new();
    let mut ints = Vec::new();
    let mut i = 0;
    let bytes = inner.as_bytes();
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'!' && bytes[i + 1] == b'"' {
            i += 2;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            strs.push(inner[start..i].to_string());
            if i < bytes.len() {
                i += 1;
            }
        } else if bytes[i] == b'i' {
            let rest = &inner[i..];
            if let Some(sp) = rest.find(' ') {
                let ty_tok = &rest[1..sp];
                if !ty_tok.is_empty() && ty_tok.chars().all(|c| c.is_ascii_digit()) {
                    let after = rest[sp + 1..].trim_start();
                    let num_end = after
                        .find(|c: char| !c.is_ascii_digit() && c != '-')
                        .unwrap_or(after.len());
                    if let Ok(v) = after[..num_end].parse::<i128>() {
                        ints.push(v);
                    }
                }
            }
            i += 1;
        } else {
            i += 1;
        }
    }

    if strs.len() == 2 && strs[0] == "param" && ints.len() == 2 {
        let pa = ParamAssumption {
            min: Some(ints[0]),
            max: Some(ints[1]),
            ..Default::default()
        };
        fa.params.insert(strs[1].clone(), pa);
    } else if strs.len() == 2 && strs[0] == "ptr_size" && ints.len() == 1 && ints[0] >= 0 {
        let pa = ParamAssumption {
            min_bytes: Some(ints[0] as u64),
            ..Default::default()
        };
        fa.params.insert(strs[1].clone(), pa);
    } else {
        for s in strs {
            parse_llvm_assume_spec(&s, &mut fa);
        }
    }
    fa
}

// ===== Zero-dependency JSON reader for `--assume <file.json>` =====

#[derive(Clone, Debug)]
enum JsonVal {
    Object(Vec<(String, JsonVal)>),
    Array(Vec<JsonVal>),
    Int(i128),
    Bool(bool),
    Null,
    Str(String),
}

struct JsonScanner<'a> {
    b: &'a [u8],
    pos: usize,
}

impl JsonScanner<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.b.len() && self.b[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.b.get(self.pos).copied()
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.b.get(self.pos) != Some(&b'"') {
            return Err(format!("expected '\"' at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.b.len() {
            let c = self.b[self.pos];
            self.pos += 1;
            if c == b'"' {
                return Ok(out);
            }
            if c == b'\\' {
                if self.pos >= self.b.len() {
                    return Err("unterminated JSON string escape".into());
                }
                let esc = self.b[self.pos];
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    _ => out.push(esc as char),
                }
            } else {
                out.push(c as char);
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_val(&mut self) -> Result<JsonVal, String> {
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                let mut entries = Vec::new();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(JsonVal::Object(entries));
                }
                loop {
                    let k = self.parse_str()?;
                    if self.peek() != Some(b':') {
                        return Err(format!("expected ':' after key '{k}' at {}", self.pos));
                    }
                    self.pos += 1;
                    let v = self.parse_val()?;
                    entries.push((k, v));
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            break;
                        }
                        other => return Err(format!("unexpected token {other:?} in object")),
                    }
                }
                Ok(JsonVal::Object(entries))
            }
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(JsonVal::Array(items));
                }
                loop {
                    items.push(self.parse_val()?);
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            break;
                        }
                        other => return Err(format!("unexpected token {other:?} in array")),
                    }
                }
                Ok(JsonVal::Array(items))
            }
            Some(b'"') => Ok(JsonVal::Str(self.parse_str()?)),
            Some(b't') if self.b[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(JsonVal::Bool(true))
            }
            Some(b'f') if self.b[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(JsonVal::Bool(false))
            }
            Some(b'n') if self.b[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(JsonVal::Null)
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let start = self.pos;
                if c == b'-' {
                    self.pos += 1;
                }
                while self.pos < self.b.len() && self.b[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                let raw = std::str::from_utf8(&self.b[start..self.pos])
                    .map_err(|_| "invalid utf8 in number")?;
                let n = raw
                    .parse::<i128>()
                    .map_err(|_| format!("invalid integer literal '{raw}'"))?;
                Ok(JsonVal::Int(n))
            }
            other => Err(format!("unexpected JSON token {other:?} at {}", self.pos)),
        }
    }
}

fn json_to_param_assumption(v: &JsonVal) -> Result<ParamAssumption, String> {
    match v {
        JsonVal::Array(arr) if arr.len() == 2 => {
            let min = match arr[0] {
                JsonVal::Int(n) => Some(n),
                JsonVal::Null => None,
                _ => return Err("range tuple element 0 must be integer or null".into()),
            };
            let max = match arr[1] {
                JsonVal::Int(n) => Some(n),
                JsonVal::Null => None,
                _ => return Err("range tuple element 1 must be integer or null".into()),
            };
            Ok(ParamAssumption {
                min,
                max,
                ..Default::default()
            })
        }
        JsonVal::Object(fields) => {
            let mut pa = ParamAssumption::default();
            for (k, fv) in fields {
                match (k.as_str(), fv) {
                    ("min", JsonVal::Int(n)) => pa.min = Some(*n),
                    ("max", JsonVal::Int(n)) => pa.max = Some(*n),
                    ("min_bytes" | "ptr_size", JsonVal::Int(n)) if *n >= 0 => {
                        pa.min_bytes = Some(*n as u64)
                    }
                    ("max_bytes", JsonVal::Int(n)) if *n >= 0 => pa.max_bytes = Some(*n as u64),
                    ("non_null", JsonVal::Bool(b)) => pa.non_null = *b,
                    ("range", JsonVal::Array(_)) => {
                        pa.merge_tighter(&json_to_param_assumption(fv)?)
                    }
                    (_, JsonVal::Null) => {}
                    _ => {
                        return Err(format!("invalid field '{k}' in param assumption"));
                    }
                }
            }
            Ok(pa)
        }
        _ => Err("param assumption must be an object or [min, max] array".into()),
    }
}

/// Parses a sidecar `--assume <file.json>` JSON document into per-function assumptions.
pub fn parse_assumptions_json(
    input: &str,
) -> Result<BTreeMap<String, FunctionAssumptions>, String> {
    let mut scanner = JsonScanner {
        b: input.as_bytes(),
        pos: 0,
    };
    let root = scanner.parse_val()?;
    let JsonVal::Object(fn_entries) = root else {
        return Err("assumptions JSON root must be an object keyed by function name".into());
    };
    let mut map = BTreeMap::new();
    for (fn_name, fn_val) in fn_entries {
        let JsonVal::Object(fields) = fn_val else {
            return Err(format!("entry for function '{fn_name}' must be an object"));
        };
        let mut fa = FunctionAssumptions::default();
        let has_explicit_params = fields.iter().any(|(k, _)| k == "params");
        for (k, v) in fields {
            if k == "max_size" {
                match v {
                    JsonVal::Int(n) if n >= 0 => fa.max_size = Some(n as u64),
                    JsonVal::Null => {}
                    _ => return Err(format!("'{fn_name}.max_size' must be non-negative int")),
                }
            } else if k == "params" {
                let JsonVal::Object(pfields) = v else {
                    return Err(format!("'{fn_name}.params' must be an object"));
                };
                for (pk, pv) in pfields {
                    fa.params.insert(pk, json_to_param_assumption(&pv)?);
                }
            } else if !has_explicit_params {
                if let JsonVal::Str(spec) = v {
                    let mut sub = FunctionAssumptions::default();
                    parse_llvm_assume_spec(&format!("{k} {spec}"), &mut sub);
                    fa.merge_from(&sub);
                } else {
                    fa.params.insert(k, json_to_param_assumption(&v)?);
                }
            }
        }
        map.insert(fn_name, fa);
    }
    let _ = from_twos_complement(0, 64);
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sidecar_json_forms() {
        let json = r#"{
            "*": { "max_size": 65536, "params": { "len": [0, 4096] } },
            "foo": {
                "params": {
                    "skb": { "min_bytes": 256, "non_null": true },
                    "n": { "min": 1, "max": 100 }
                }
            },
            "bar": { "x": { "min": -8, "max": 8 } }
        }"#;
        let parsed = parse_assumptions_json(json).expect("valid json");
        assert_eq!(parsed["*"].max_size, Some(65536));
        assert_eq!(parsed["foo"].params["skb"].min_bytes, Some(256));
        assert!(parsed["foo"].params["skb"].non_null);
        assert_eq!(parsed["foo"].params["n"].max, Some(100));
        assert_eq!(parsed["bar"].params["x"].min, Some(-8));
    }

    #[test]
    fn parses_metadata_node_forms() {
        let fa1 = parse_metadata_node_assumptions(r#"!{!"param", !"len", i64 0, i64 1024}"#);
        assert_eq!(fa1.params["len"].min, Some(0));
        assert_eq!(fa1.params["len"].max, Some(1024));

        let fa2 =
            parse_metadata_node_assumptions(r#"!{!"0 <= count <= 32", !"min_bytes:buf:128"}"#);
        assert_eq!(fa2.params["count"].min, Some(0));
        assert_eq!(fa2.params["count"].max, Some(32));
        assert_eq!(fa2.params["buf"].min_bytes, Some(128));
    }
}
