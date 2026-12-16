//! Hand-rolled parser for the supported LLVM IR text subset (playbook T5).
//!
//! Invariants (I1/I2/I4): never panics on any byte input; unknown opcodes,
//! types and attributes produce `Unsupported` (never ignored); any parse or
//! lowering failure is reported, never `Proved`.

use std::collections::{BTreeMap, HashMap};

use crate::assumptions::{parse_metadata_node_assumptions, FunctionAssumptions, ParamAssumption};
use crate::error::{LlvmError, LlvmResult};
use crate::ir::{
    size_and_align, AtomicRmwOp, BinOp, Block, Function, ICmpPred, Inst, Module, Operand,
    StructLayout, Type,
};

/// Tokenizes a single line into whitespace/punctuation-separated tokens.
///
/// Preserves `%name`/`@name`/`!name`/`#N` prefixes, integer and floating
/// literals, and quoted strings as single tokens. Punctuation that carries
/// meaning in the subset (`( ) , = { } [ ] < > * :`) becomes single-char
/// tokens. `...` (varargs) is a single token.
fn tokenize(line: &str) -> Vec<String> {
    let bytes: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let n = bytes.len();

    // Is this char part of a "word" (identifier/name) body?
    let is_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$' | '-');

    while i < n {
        let c = bytes[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == ';' {
            // Comment to end of line.
            break;
        } else if c == '"' {
            // Quoted string (attribute values etc.); kept as one token.
            let mut s = String::from("\"");
            i += 1;
            while i < n && bytes[i] != '"' {
                s.push(bytes[i]);
                i += 1;
            }
            if i < n {
                s.push('"');
                i += 1;
            }
            out.push(s);
        } else if matches!(c, '%' | '@' | '!') {
            let mut s = String::new();
            s.push(c);
            i += 1;
            if i < n && bytes[i] == '"' {
                s.push('"');
                i += 1;
                while i < n && bytes[i] != '"' {
                    if bytes[i] == '\\' && i + 1 < n {
                        s.push(bytes[i]);
                        s.push(bytes[i + 1]);
                        i += 2;
                        continue;
                    }
                    s.push(bytes[i]);
                    i += 1;
                }
                if i < n {
                    s.push('"');
                    i += 1;
                }
            } else {
                while i < n && is_word(bytes[i]) {
                    s.push(bytes[i]);
                    i += 1;
                }
            }
            out.push(s);
        } else if c == '#' {
            let mut s = String::new();
            s.push(c);
            i += 1;
            while i < n && bytes[i].is_ascii_digit() {
                s.push(bytes[i]);
                i += 1;
            }
            out.push(s);
        } else if c.is_ascii_digit() || (c == '-' && i + 1 < n && bytes[i + 1].is_ascii_digit()) {
            // Number literal (integer, float, or hex).
            let mut s = String::new();
            if c == '-' {
                s.push('-');
                i += 1;
            }
            while i < n
                && (bytes[i].is_ascii_hexdigit()
                    || matches!(bytes[i], '.' | 'x' | 'X' | 'e' | 'E' | '+' | '-'))
            {
                // Stop the hex/exponent scan at a following '-' or '+' that is
                // not an exponent sign, to avoid swallowing a separate token.
                if matches!(bytes[i], '+' | '-') {
                    let prev_exp = s
                        .chars()
                        .last()
                        .map(|p| matches!(p, 'e' | 'E' | 'p' | 'P'))
                        .unwrap_or(false);
                    if !prev_exp {
                        break;
                    }
                }
                s.push(bytes[i]);
                i += 1;
            }
            out.push(s);
        } else if matches!(
            c,
            '(' | ')' | ',' | '=' | '{' | '}' | '[' | ']' | '<' | '>' | '*' | ':'
        ) {
            // `...` varargs marker.
            if c == '.' && i + 2 < n && bytes[i + 1] == '.' && bytes[i + 2] == '.' {
                out.push("...".to_string());
                i += 3;
            } else {
                out.push(c.to_string());
                i += 1;
            }
        } else if c == '.' {
            let mut s = String::new();
            while i < n && is_word(bytes[i]) {
                s.push(bytes[i]);
                i += 1;
            }
            out.push(s);
        } else {
            // Generic identifier / keyword (always advance >= 1 char to guarantee termination).
            let mut s = String::new();
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], '.' | '_' | '$' | '-'))
            {
                s.push(bytes[i]);
                i += 1;
            }
            if s.is_empty() {
                s.push(c);
                i += 1;
            }
            out.push(s);
        }
    }
    out
}

/// A cursor over a tokenized line.
struct Cursor {
    toks: Vec<String>,
    pos: usize,
    line: usize,
    lenient: bool,
}

impl Cursor {
    fn new_with_mode(toks: Vec<String>, line: usize, lenient: bool) -> Self {
        Cursor {
            toks,
            pos: 0,
            line,
            lenient,
        }
    }
    fn peek(&self) -> Option<&str> {
        self.toks.get(self.pos).map(|s| s.as_str())
    }
    fn next(&mut self) -> Option<String> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == Some(s) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn err(&self, msg: impl Into<String>) -> LlvmError {
        LlvmError::Parse {
            line: self.line,
            msg: msg.into(),
        }
    }
    fn unsupported(&self, construct: impl Into<String>) -> LlvmError {
        LlvmError::Unsupported {
            construct: construct.into(),
            line: self.line,
        }
    }

    /// Skips modern LLVM parameter and return attributes that Probare
    /// does not need to model (noundef, range, align, etc.).
    fn skip_attributes(&mut self) -> LlvmResult<()> {
        loop {
            match self.peek() {
                // 1. Skip standard keyword attributes
                Some(
                    "noundef" | "nonnull" | "signext" | "zeroext" | "inreg" | "byval" | "sret"
                    | "noalias" | "nocapture" | "readnone" | "readonly" | "writeonly" | "align",
                ) => {
                    let kw = self.next().unwrap_or_default();

                    // Some attributes are followed by a numeric argument (e.g., align 4)
                    if kw == "align" {
                        if let Some(next_tok) = self.peek() {
                            if next_tok.chars().all(|c| c.is_ascii_digit())
                                || (next_tok.starts_with('-')
                                    && next_tok.len() > 1
                                    && next_tok[1..].chars().all(|c| c.is_ascii_digit()))
                            {
                                self.next();
                            }
                        }
                    }
                }

                // 2. Skip parenthesized attributes like range(...), captures(...), dereferenceable(...), dereferenceable_or_null(...)
                Some("range" | "captures" | "dereferenceable" | "dereferenceable_or_null") => {
                    self.next(); // consume the attribute keyword
                    if self.peek() == Some("(") {
                        self.next(); // consume '('
                        let mut depth = 1;
                        while depth > 0 {
                            match self.peek() {
                                Some("(") => {
                                    depth += 1;
                                    self.next();
                                }
                                Some(")") => {
                                    depth -= 1;
                                    self.next();
                                }
                                None => {
                                    return Err(self.err("unexpected EOF in attribute argument"))
                                }
                                _ => {
                                    self.next();
                                }
                            }
                        }
                    } else if let Some(next_tok) = self.peek() {
                        if next_tok.chars().all(|c| c.is_ascii_digit())
                            || (next_tok.starts_with('-')
                                && next_tok.len() > 1
                                && next_tok[1..].chars().all(|c| c.is_ascii_digit()))
                        {
                            self.next();
                        }
                    }
                }

                // 3. If it's not an attribute, stop skipping
                _ => break,
            }
        }
        Ok(())
    }

    /// Skips LLVM linkage and visibility modifiers (e.g., dso_local, internal, hidden)
    fn skip_linkage(&mut self) {
        if let Some(s) = self.peek() {
            if matches!(
                s,
                "dso_local" | "dso_preemptable" | "internal" | "hidden" | "default" | "protected"
            ) {
                self.next();
            }
        }
    }
}

/// Whether a (comment-stripped, trimmed) line begins a function definition.
fn is_define(line: &str) -> bool {
    line.starts_with("define ")
}

/// Whether a (comment-stripped, trimmed) line is an external declaration.
fn is_declare(line: &str) -> bool {
    line.starts_with("declare ")
}

/// Strips a trailing `;` LLVM IR comment while ignoring `;` inside string literals.
fn strip_ir_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut in_quotes = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_quotes => {
                i += 2;
                continue;
            }
            b'"' => in_quotes = !in_quotes,
            b';' if !in_quotes => return &s[..i],
            _ => {}
        }
        i += 1;
    }
    s
}

/// A line that looks like `<label>:` and is not an instruction. Returns the label.
fn block_label(line: &str) -> Option<String> {
    let body = strip_ir_comment(line).trim();
    if body.is_empty() {
        return None;
    }
    // The label is a single token followed by ':'.
    if !body.ends_with(':') {
        return None;
    }
    let label = &body[..body.len() - 1];
    // Reject things like `define ...:` or `ret ...:`; a label is a bare or
    // %-prefixed name with no spaces.
    if label.is_empty() || label.contains(' ') || label.contains(',') || label.contains('=') {
        return None;
    }
    Some(label.trim_start_matches('%').to_string())
}

/// Parses an optional `addrspace(<N>)` qualifier immediately following `ptr`.
fn parse_optional_addrspace(c: &mut Cursor) -> u32 {
    if c.peek() == Some("addrspace") {
        c.next();
        let mut as_num = 0u32;
        if c.eat("(") {
            if let Some(tok) = c.next() {
                as_num = tok.parse::<u32>().unwrap_or(0);
            }
            c.eat(")");
        }
        as_num
    } else {
        0
    }
}

/// Parses a type from the token cursor, along with its pointer `addrspace` (`0` if none).
fn parse_type_with_addrspace(c: &mut Cursor) -> LlvmResult<(Type, u32)> {
    let t = c.next().ok_or_else(|| c.err("expected type"))?;
    if t == "ptr" {
        let as_id = parse_optional_addrspace(c);
        return Ok((Type::Ptr, as_id));
    }
    let ty = match t.as_str() {
        "void" => Type::Void,
        "i1" => Type::Int(1),
        "i8" => Type::Int(8),
        "i16" => Type::Int(16),
        "i32" => Type::Int(32),
        "i64" => Type::Int(64),
        "i128" => Type::Int(128),
        "label" => Type::Label,
        "metadata" => Type::Metadata,
        "half" => Type::Float(16),
        "bfloat" => Type::Float(16),
        "float" => Type::Float(32),
        "double" => Type::Float(64),
        "x86_fp80" => Type::Float(80),
        "fp128" => Type::Float(128),
        "ppc_fp128" => Type::Float(128),
        "[" => {
            let n_str = c.next().ok_or_else(|| c.err("expected array length"))?;
            let n: u64 = n_str
                .parse()
                .map_err(|_| c.err(format!("invalid array length '{n_str}'")))?;
            c.eat("x");
            let elem = parse_type(c)?;
            c.eat("]");
            Type::Array(n, Box::new(elem))
        }
        "<" => {
            if c.eat("{") {
                let mut fields = Vec::new();
                while c.peek() != Some("}") && c.peek().is_some() {
                    fields.push(parse_type(c)?);
                    c.eat(",");
                }
                c.eat("}");
                c.eat(">");
                Type::Struct(fields)
            } else {
                let n_str = c.next().ok_or_else(|| c.err("expected vector length"))?;
                let n: u64 = n_str
                    .parse()
                    .map_err(|_| c.err(format!("invalid vector length '{n_str}'")))?;
                c.eat("x");
                let elem = parse_type(c)?;
                c.eat(">");
                Type::Vector(n, Box::new(elem))
            }
        }
        "{" => {
            let mut fields = Vec::new();
            while c.peek() != Some("}") && c.peek().is_some() {
                fields.push(parse_type(c)?);
                c.eat(",");
            }
            c.eat("}");
            Type::Struct(fields)
        }
        s if s.starts_with('i') && s.len() > 1 && s[1..].bytes().all(|b| b.is_ascii_digit()) => {
            let w: u32 = s[1..]
                .parse()
                .map_err(|_| c.err(format!("invalid integer type '{s}'")))?;
            Type::Int(w)
        }
        other => Type::Other(other.to_string()),
    };
    Ok((ty, 0))
}

/// Parses a type from the token cursor.
fn parse_type(c: &mut Cursor) -> LlvmResult<Type> {
    parse_type_with_addrspace(c).map(|(ty, _)| ty)
}

/// Parses an operand (SSA local, constant, or block reference).
fn parse_operand(c: &mut Cursor) -> LlvmResult<Operand> {
    let t = c.next().ok_or_else(|| c.err("expected operand"))?;
    if let Some(name) = t.strip_prefix('%') {
        return Ok(Operand::Local(name.to_string()));
    }
    if t == "true" {
        return Ok(Operand::ConstBool(true));
    }
    if t == "false" {
        return Ok(Operand::ConstBool(false));
    }
    if t == "null" {
        return Ok(Operand::ConstNull);
    }
    if let Some(name) = t.strip_prefix('@') {
        if c.lenient {
            return Ok(Operand::Local(format!("__global_{name}")));
        }
        return Ok(Operand::Global(name.to_string()));
    }
    if (t == "undef" || t == "poison" || t == "zeroinitializer") && c.lenient {
        return Ok(Operand::ConstInt(0));
    }
    if t == "label" {
        let b = c
            .next()
            .ok_or_else(|| c.err("expected label after 'label'"))?;
        let name = b.strip_prefix('%').unwrap_or(&b).to_string();
        return Ok(Operand::Block(name));
    }
    // Constant expression operands: `getelementptr [inbounds] [nuw] [nusw] (...)`,
    // `bitcast (...)`, `ptrtoint (...)`, `inttoptr (...)`, `addrspacecast (...)`, etc.
    if matches!(
        t.as_str(),
        "getelementptr"
            | "bitcast"
            | "ptrtoint"
            | "ptrtoaddr"
            | "inttoptr"
            | "addrspacecast"
            | "trunc"
            | "zext"
            | "sext"
            | "select"
    ) {
        while matches!(c.peek(), Some("inbounds" | "nuw" | "nusw" | "exact")) {
            c.next();
        }
        let mut inner_toks = Vec::new();
        if c.peek() == Some("(") {
            c.next();
            let mut depth = 1usize;
            while let Some(tok) = c.next() {
                if tok == "(" {
                    depth += 1;
                    inner_toks.push(tok);
                } else if tok == ")" {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                    inner_toks.push(tok);
                } else {
                    inner_toks.push(tok);
                }
            }
        }
        if let Some(eval_op) = try_eval_constexpr(&t, inner_toks, c.line, c.lenient) {
            return Ok(eval_op);
        }
        return Err(c.unsupported(format!("constexpr '{t}'")));
    }
    // Integer literal (decimal or hex) or float literal.
    if let Ok(v) = parse_int_literal(&t) {
        return Ok(Operand::ConstInt(v));
    }
    if is_wide_int_literal(&t) {
        return Ok(Operand::ConstBigInt(t));
    }
    let starts_numeric = t
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_digit() || *b == b'-');
    if starts_numeric
        && (t.contains('.')
            || t.contains('e')
            || t.contains('E')
            || (t.starts_with("0x") && t.contains('p')))
    {
        return Ok(Operand::ConstFloat(t));
    }
    // Unknown operand (e.g. an undef token, or something unrecognized).
    Err(c.unsupported(format!("operand '{t}'")))
}

/// Parses a decimal or hex integer literal into an i128.
fn parse_int_literal(s: &str) -> Result<i128, ()> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(hex, 16).map_err(|_| ());
    }
    s.parse::<i128>().map_err(|_| ())
}

fn is_wide_int_literal(s: &str) -> bool {
    let clean = s.strip_prefix('-').unwrap_or(s);
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !clean.is_empty() && clean.chars().all(|c| c.is_ascii_digit())
    }
}

/// Parses a parameter list entry: `<type> [attrs...] %name`, extracting ABI contracts
/// (`nonnull`, `dereferenceable(N)`, `dereferenceable_or_null(N)`, `byval(T)`, `sret(T)`, `range(lo, hi)`).
fn parse_param_with_attrs(
    c: &mut Cursor,
    known_structs: &[(String, StructLayout)],
    _lenient: bool,
) -> LlvmResult<(String, Type, u32, Option<ParamAssumption>)> {
    let (ty, as_id) = parse_type_with_addrspace(c)?;
    let mut pa = ParamAssumption::default();
    let mut has_attr = false;
    loop {
        match c.peek() {
            Some(t) if t.starts_with('%') => {
                let name = t.strip_prefix('%').unwrap_or("").to_string();
                c.next();
                return Ok((name, ty, as_id, has_attr.then_some(pa)));
            }
            Some(t) if t.starts_with('!') => {
                c.next();
                if c.peek().map(|p| p.starts_with('!')).unwrap_or(false) {
                    c.next();
                }
            }
            Some("nonnull") => {
                c.next();
                pa.non_null = true;
                has_attr = true;
            }
            Some("dereferenceable") | Some("dereferenceable_or_null") => {
                let is_or_null = c.next().as_deref() == Some("dereferenceable_or_null");
                let n = if c.peek() == Some("(") {
                    c.next();
                    let val = c.next().and_then(|s| s.parse::<u64>().ok());
                    while let Some(tok) = c.peek() {
                        if tok == ")" {
                            c.next();
                            break;
                        }
                        c.next();
                    }
                    val
                } else {
                    c.next().and_then(|s| s.parse::<u64>().ok())
                };
                if let Some(bytes) = n.filter(|&b| b > 0) {
                    if is_or_null {
                        pa.deref_or_null_bytes =
                            Some(pa.deref_or_null_bytes.map_or(bytes, |cur| cur.max(bytes)));
                    } else {
                        pa.min_bytes = Some(pa.min_bytes.map_or(bytes, |cur| cur.max(bytes)));
                        pa.non_null = true;
                    }
                    has_attr = true;
                }
            }
            Some("byval") | Some("sret") => {
                c.next();
                if c.peek() == Some("(") {
                    c.next();
                    let inner_ty = parse_type(c)?;
                    c.eat(")");
                    let sz = resolve_struct_field_size_align(&inner_ty, known_structs, true)
                        .map(|(s, _)| s.max(1))
                        .unwrap_or(8);
                    pa.min_bytes = Some(pa.min_bytes.map_or(sz, |cur| cur.max(sz)));
                }
                pa.non_null = true;
                has_attr = true;
            }
            Some("range") => {
                c.next();
                if c.peek() == Some("(") {
                    c.next();
                    if c.peek().is_some_and(is_type_token) {
                        let _ = parse_type(c);
                    }
                    let lo = c.next().and_then(|s| parse_i128_literal(&s));
                    c.eat(",");
                    let hi = c.next().and_then(|s| parse_i128_literal(&s));
                    while let Some(tok) = c.peek() {
                        if tok == ")" {
                            c.next();
                            break;
                        }
                        c.next();
                    }
                    if let (Some(l), Some(h)) = (lo, hi) {
                        pa.half_open_range = Some((l, h));
                        has_attr = true;
                    }
                }
            }
            Some("align") => {
                c.next();
                if c.peek()
                    .is_some_and(|nt| nt.chars().all(|ch| ch.is_ascii_digit()))
                {
                    c.next();
                }
            }
            Some("captures") => {
                c.next();
                if c.peek() == Some("(") {
                    c.next();
                    let mut depth = 1;
                    while depth > 0 {
                        match c.next().as_deref() {
                            Some("(") => depth += 1,
                            Some(")") => depth -= 1,
                            None => return Err(c.err("unexpected EOF in captures attribute")),
                            _ => {}
                        }
                    }
                }
            }
            Some(t) => {
                let is_mem = matches!(t, "inalloca" | "preallocated" | "swiftself" | "swifterror");
                let attr = t.to_string();
                c.next();
                if c.peek() == Some("(") {
                    c.next();
                    let mut depth = 1usize;
                    while depth > 0 {
                        match c.next().as_deref() {
                            Some("(") => depth += 1,
                            Some(")") => depth -= 1,
                            None => return Err(c.err("unexpected EOF in parameter attribute")),
                            _ => {}
                        }
                    }
                }
                if is_mem {
                    return Err(c.unsupported(format!("parameter attribute '{attr}'")));
                }
            }
            None => return Err(c.err("expected parameter name")),
        }
    }
}

fn parse_i128_literal(tok: &str) -> Option<i128> {
    let t = tok.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i128::from_str_radix(hex, 16).ok()
    } else if let Some(neg_hex) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i128::from_str_radix(neg_hex, 16).ok().map(|v| -v)
    } else {
        t.parse::<i128>().ok()
    }
}

fn is_type_token(t: &str) -> bool {
    matches!(
        t,
        "void"
            | "ptr"
            | "label"
            | "metadata"
            | "half"
            | "bfloat"
            | "float"
            | "double"
            | "x86_fp80"
            | "fp128"
            | "ppc_fp128"
            | "["
            | "<"
            | "{"
    ) || (t.starts_with('i') && t.len() > 1 && t[1..].chars().all(|c| c.is_ascii_digit()))
        || t.starts_with('%')
}

/// Attempts to fold supported LLVM constant expressions (`inttoptr`, `ptrtoint`,
/// `bitcast`/`addrspacecast`, and constant `@global + off` `getelementptr`).
fn try_eval_constexpr(
    kind: &str,
    toks: Vec<String>,
    line: usize,
    lenient: bool,
) -> Option<Operand> {
    let mut sub = Cursor::new_with_mode(toks, line, lenient);
    match kind {
        "inttoptr" => {
            let _from = parse_type(&mut sub).ok()?;
            let inner = parse_operand(&mut sub).ok()?;
            if !sub.eat("to") {
                return None;
            }
            let _to = parse_type(&mut sub).ok()?;
            match inner {
                Operand::ConstInt(v) => Some(if v == 0 {
                    Operand::ConstNull
                } else {
                    Operand::ConstPtrInt(v)
                }),
                Operand::ConstNull
                | Operand::ConstPtrInt(_)
                | Operand::Global(_)
                | Operand::GlobalOffset(_, _) => Some(inner),
                _ => None,
            }
        }
        "ptrtoint" | "ptrtoaddr" => {
            let _from = parse_type(&mut sub).ok()?;
            let inner = parse_operand(&mut sub).ok()?;
            if !sub.eat("to") {
                return None;
            }
            let _to = parse_type(&mut sub).ok()?;
            match inner {
                Operand::ConstNull => Some(Operand::ConstInt(0)),
                Operand::ConstPtrInt(v) => Some(Operand::ConstInt(v)),
                Operand::ConstInt(v) => Some(Operand::ConstInt(v)),
                _ => None,
            }
        }
        "bitcast" | "addrspacecast" => {
            let _from = parse_type(&mut sub).ok()?;
            let inner = parse_operand(&mut sub).ok()?;
            if !sub.eat("to") {
                return None;
            }
            let _to = parse_type(&mut sub).ok()?;
            match inner {
                Operand::Global(_)
                | Operand::GlobalOffset(_, _)
                | Operand::ConstNull
                | Operand::ConstPtrInt(_)
                | Operand::ConstInt(_) => Some(inner),
                _ => None,
            }
        }
        "getelementptr" => {
            let elem_ty = parse_type(&mut sub).ok()?;
            if !sub.eat(",") || !sub.eat("ptr") {
                return None;
            }
            let _ = parse_optional_addrspace(&mut sub);
            let base = parse_operand(&mut sub).ok()?;
            let (gname, mut off) = match base {
                Operand::Global(g) => (g, 0i64),
                Operand::GlobalOffset(g, o) => (g, o),
                _ => return None,
            };
            let mut idx_pos = 0usize;
            while sub.eat(",") {
                let _ity = parse_type(&mut sub).ok()?;
                let iop = parse_operand(&mut sub).ok()?;
                let Operand::ConstInt(k) = iop else {
                    return None;
                };
                if k != 0 {
                    if idx_pos == 0 {
                        let (esz, _) = size_and_align(&elem_ty)?;
                        let step = i64::try_from(esz).ok()?;
                        let ki = i64::try_from(k).ok()?;
                        off = off.checked_add(ki.checked_mul(step)?)?;
                    } else {
                        return None;
                    }
                }
                idx_pos += 1;
            }
            Some(if off == 0 {
                Operand::Global(gname)
            } else {
                Operand::GlobalOffset(gname, off)
            })
        }
        _ => None,
    }
}

fn is_callbr_line(body: &str) -> bool {
    body.starts_with("callbr ")
        || body
            .split_once('=')
            .is_some_and(|(_, rhs)| rhs.trim_start().starts_with("callbr "))
}

enum PendingTerm {
    Switch {
        ty: Type,
        val: Operand,
        default_label: String,
        cases: Vec<(Operand, String)>,
    },
    CallBr {
        ret_ty: Type,
        result: Option<String>,
        default_label: String,
        indirect_labels: Vec<String>,
    },
}

enum ParsedItem {
    Ready(Inst),
    Term(PendingTerm),
}

fn collect_line_assumptions(
    toks: &[String],
    metadata_nodes: &HashMap<String, FunctionAssumptions>,
    dst: &mut FunctionAssumptions,
) {
    for w in toks.windows(2) {
        if matches!(w[0].as_str(), "!assume" | "!probare.assume") && w[1].starts_with('!') {
            if let Some(fa) = metadata_nodes.get(&w[1]) {
                dst.merge_from(fa);
            }
        }
    }
}

/// Parses a full function definition starting at the `define` line.
fn parse_function(
    lines: &[&str],
    start: usize,
    lenient: bool,
    metadata_nodes: &HashMap<String, FunctionAssumptions>,
    range_nodes: &HashMap<String, (i128, i128)>,
    known_structs: &[(String, StructLayout)],
) -> LlvmResult<(Function, usize)> {
    let header_line = lines[start];
    let header_toks = tokenize(header_line);
    let mut assumptions = FunctionAssumptions::default();
    collect_line_assumptions(&header_toks, metadata_nodes, &mut assumptions);
    let mut c = Cursor::new_with_mode(header_toks, start + 1, lenient);

    c.eat("define");
    c.skip_linkage();
    // Skip linkage keywords, calling conventions, and attributes before return type.
    while let Some(t) = c.peek() {
        if is_type_token(t) {
            break;
        }
        c.next();
        if c.peek() == Some("(") {
            c.next();
            let mut depth = 1;
            while depth > 0 {
                let Some(tok) = c.next() else {
                    break;
                };
                if tok == "(" {
                    depth += 1;
                } else if tok == ")" {
                    depth -= 1;
                }
            }
        }
    }

    let ret_ty = parse_type(&mut c)?;
    c.skip_attributes()?;

    // Skip post-return-type attributes (like zeroext, signext) before function name
    while let Some(t) = c.peek() {
        if t.starts_with('@') {
            break;
        }
        c.next();
        if c.peek() == Some("(") {
            c.next();
            let mut depth = 1;
            while depth > 0 {
                let Some(tok) = c.next() else {
                    break;
                };
                if tok == "(" {
                    depth += 1;
                } else if tok == ")" {
                    depth -= 1;
                }
            }
        }
    }

    let name_tok = c.next().ok_or_else(|| c.err("expected function name"))?;
    let name = name_tok
        .strip_prefix('@')
        .ok_or_else(|| c.err(format!("expected '@name', got '{name_tok}'")))?
        .to_string();

    c.eat("(");
    let mut params = Vec::new();
    let mut param_addrspaces = Vec::new();
    while c.peek() != Some(")") && c.peek().is_some() {
        if c.eat("...") {
            return Err(c.unsupported("varargs"));
        }
        let (pname, pty, pas, pattr) = parse_param_with_attrs(&mut c, known_structs, lenient)?;
        if let Some(pa) = pattr {
            assumptions
                .params
                .entry(pname.clone())
                .and_modify(|e| e.merge_tighter(&pa))
                .or_insert(pa);
        }
        params.push((pname, pty));
        param_addrspaces.push(pas);
        c.eat(",");
    }
    c.eat(")");

    // Skip trailing header attributes (#N, !dbg !N, ...) up to '{'.
    while let Some(t) = c.peek() {
        if t == "{" {
            break;
        }
        c.next();
    }
    if !c.eat("{") {
        // Header may be split so that '{' is on the next line; tolerated by
        // starting block parsing from the next line regardless.
    }

    // Parse blocks until the matching '}'.
    let mut blocks = Vec::new();
    let mut inst_dbg: std::collections::BTreeMap<(String, String), u64> =
        std::collections::BTreeMap::new();
    let mut inst_ranges: std::collections::BTreeMap<(String, String), (i128, i128)> =
        std::collections::BTreeMap::new();
    // clang numbers the (unnamed) entry block as the first number after the
    // parameters (params are %0..%N-1, entry block is %N). Match that so phi
    // incoming edges that reference the entry block resolve correctly.
    let mut cur_name = params.len().to_string();
    let mut cur_insts: Vec<Inst> = Vec::new();
    let mut pending_terms: Vec<(usize, PendingTerm)> = Vec::new();
    let mut i = start + 1;
    let mut closed = false;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();
        let body = strip_ir_comment(raw).trim();

        if body == "}" {
            if !cur_insts.is_empty()
                || !blocks.is_empty()
                || pending_terms.iter().any(|(bi, _)| *bi == blocks.len())
            {
                blocks.push(Block {
                    name: cur_name,
                    insts: std::mem::take(&mut cur_insts),
                });
            }
            closed = true;
            i += 1;
            break;
        }
        if trimmed.is_empty() || body.is_empty() {
            i += 1;
            continue;
        }
        // Debug records (clang 19+ `#dbg_value(...)` and clang 15-18 `[tail] call void @llvm.dbg.*`).
        if trimmed.starts_with("#dbg_")
            || trimmed.starts_with("#dbg.")
            || body.starts_with("call void @llvm.dbg.")
            || body.starts_with("tail call void @llvm.dbg.")
            || body.starts_with("musttail call void @llvm.dbg.")
            || body.starts_with("notail call void @llvm.dbg.")
        {
            i += 1;
            continue;
        }
        // A block label line.
        if let Some(label) = block_label(body) {
            // Flush the previous block, unless this is the entry block being
            // given a name (no instructions/terms accumulated yet and no blocks yet).
            if !cur_insts.is_empty()
                || !blocks.is_empty()
                || pending_terms.iter().any(|(bi, _)| *bi == blocks.len())
            {
                blocks.push(Block {
                    name: cur_name,
                    insts: std::mem::take(&mut cur_insts),
                });
            }
            cur_name = label;
            i += 1;
            continue;
        }
        // Otherwise it must be an instruction.
        // Join multiline `switch [...]` and multiline `callbr ... to label ... [...]`.
        let mut full_body = body.to_string();
        if body.starts_with("switch ") && body.contains('[') && !body.contains(']') {
            while i + 1 < lines.len() && !full_body.contains(']') {
                i += 1;
                let next_body = strip_ir_comment(lines[i]).trim();
                full_body.push(' ');
                full_body.push_str(next_body);
            }
        } else if is_callbr_line(body) {
            while i + 1 < lines.len() {
                let nxt = strip_ir_comment(lines[i + 1]).trim();
                let need_more = !full_body.contains("to label ")
                    || (full_body.contains('[') && !full_body.contains(']'))
                    || nxt.starts_with('[')
                    || nxt.starts_with("to label ");
                if !need_more || nxt == "}" || block_label(nxt).is_some() {
                    break;
                }
                i += 1;
                full_body.push(' ');
                full_body.push_str(nxt);
            }
        }
        let dbg_id = extract_inst_dbg_id(&full_body);
        let range_meta = extract_inst_range_meta(&full_body, range_nodes);
        collect_line_assumptions(&tokenize(&full_body), metadata_nodes, &mut assumptions);
        let parsed = match parse_instruction_or_term(&full_body, i + 1, lenient) {
            Ok(item) => item,
            Err(LlvmError::Unsupported { construct, .. }) => {
                ParsedItem::Ready(Inst::Unsupported { opcode: construct })
            }
            Err(e) => return Err(e),
        };
        match parsed {
            ParsedItem::Ready(inst) => {
                if let Some(did) = dbg_id {
                    inst_dbg.insert((cur_name.clone(), inst.dbg_key()), did);
                }
                if let Some(rng) = range_meta {
                    inst_ranges.insert((cur_name.clone(), inst.dbg_key()), rng);
                }
                cur_insts.push(inst);
            }
            ParsedItem::Term(pt) => {
                if let Some(did) = dbg_id {
                    inst_dbg.insert((cur_name.clone(), "br".to_string()), did);
                }
                pending_terms.push((blocks.len(), pt));
            }
        }
        i += 1;
    }

    if !closed {
        return Err(LlvmError::Parse {
            line: start + 1,
            msg: format!("unterminated function '{name}'"),
        });
    }

    desugar_pending_terminators(&mut blocks, &pending_terms, &mut inst_dbg);

    // Check preceding lines or current line for `__probare_requires` and `__probare_concurrent` contracts
    let mut preconditions = Vec::new();
    let mut concurrent_peers = Vec::new();
    let scan_start = start.saturating_sub(10);
    for l in &lines[scan_start..=start] {
        if let Some(pos) = l.find("__probare_requires(") {
            let after = &l[pos + "__probare_requires(".len()..];
            if let Some(end) = after.find(')') {
                preconditions.push(after[..end].trim().to_string());
            }
        }
        if let Some(pos) = l.find("__probare_concurrent(") {
            let after = &l[pos + "__probare_concurrent(".len()..];
            if let Some(end) = after.find(')') {
                for peer in after[..end].split(',') {
                    let clean = peer.trim().trim_start_matches('@');
                    if !clean.is_empty() {
                        concurrent_peers.push(clean.to_string());
                    }
                }
            }
        }
    }

    Ok((
        Function {
            name,
            ret_ty,
            params,
            param_addrspaces,
            blocks,
            preconditions,
            concurrent_peers,
            inst_dbg,
            inst_ranges,
            assumptions,
        },
        i,
    ))
}

fn extract_inst_range_meta(
    body: &str,
    range_nodes: &HashMap<String, (i128, i128)>,
) -> Option<(i128, i128)> {
    let idx = body.find("!range !")?;
    let rest = &body[idx + "!range ".len()..];
    let digits: String = rest
        .chars()
        .take_while(|c| *c == '!' || c.is_ascii_digit())
        .collect();
    range_nodes.get(&digits).copied()
}

fn extract_inst_dbg_id(body: &str) -> Option<u64> {
    let idx = body.find("!dbg !")?;
    let rest = &body[idx + "!dbg !".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}

/// Parses a single instruction line into an `Inst`.
#[allow(dead_code)]
fn parse_instruction(body: &str, line: usize) -> LlvmResult<Inst> {
    parse_instruction_mode(body, line, false)
}

/// Parses a single instruction line into an `Inst` with configurable leniency.
#[allow(dead_code)]
fn parse_instruction_mode(body: &str, line: usize, lenient: bool) -> LlvmResult<Inst> {
    match parse_instruction_or_term(body, line, lenient)? {
        ParsedItem::Ready(inst) => Ok(inst),
        ParsedItem::Term(PendingTerm::Switch { .. }) => Ok(Inst::Unsupported {
            opcode: "switch".to_string(),
        }),
        ParsedItem::Term(PendingTerm::CallBr { .. }) => Ok(Inst::Unsupported {
            opcode: "opcode 'callbr'".to_string(),
        }),
    }
}

fn parse_instruction_or_term(body: &str, line: usize, lenient: bool) -> LlvmResult<ParsedItem> {
    let toks = tokenize(body);
    let mut c = Cursor::new_with_mode(toks, line, lenient);

    // `%result = op ...`
    let result = match c.peek() {
        Some(t) if t.starts_with('%') => {
            let name = t.strip_prefix('%').unwrap_or("").to_string();
            c.next();
            c.eat("=");
            Some(name)
        }
        _ => None,
    };

    let mut op = c.next().ok_or_else(|| LlvmError::Parse {
        line,
        msg: "empty instruction".into(),
    })?;

    // Skip call modifiers: `tail call`, `musttail call`, `notail call`.
    if matches!(op.as_str(), "tail" | "musttail" | "notail") {
        if let Some(next_op) = c.next() {
            op = next_op;
        }
    }

    if op == "switch" {
        return parse_switch(&mut c, result).map(ParsedItem::Term);
    }
    if op == "callbr" {
        return parse_callbr(&mut c, result).map(ParsedItem::Term);
    }

    let inst = match op.as_str() {
        "ret" => parse_ret(&mut c, result),
        "br" => parse_br(&mut c, result),
        "unreachable" => Ok(Inst::Unreachable),
        "add" | "sub" | "mul" | "sdiv" | "udiv" | "srem" | "urem" | "shl" | "lshr" | "ashr"
        | "and" | "or" | "xor" => parse_binop(&mut c, &op, result),
        "icmp" => parse_icmp(&mut c, result),
        "select" => parse_select(&mut c, result),
        "trunc" | "zext" | "sext" => parse_cast(&mut c, &op, result),
        "phi" => parse_phi(&mut c, result),
        "call" => parse_call(&mut c, result),
        "alloca" => parse_alloca(&mut c, result),
        "load" => parse_load(&mut c, result),
        "store" => parse_store(&mut c, result),
        "getelementptr" => parse_gep(&mut c, result),
        "atomicrmw" => parse_atomicrmw(&mut c, result),
        "fence" => parse_fence(&mut c, result),
        "addrspacecast" | "bitcast" => {
            let res = result.ok_or_else(|| c.err("cast requires a result"))?;
            let _from = parse_type(&mut c)?;
            let val = parse_operand(&mut c)?;
            c.eat("to");
            let _to = parse_type(&mut c)?;
            Ok(Inst::GetElementPtr {
                inbounds: false,
                ty: Type::Int(8),
                base: val,
                indices: vec![(Operand::ConstInt(0), Type::Int(64))],
                result: res,
            })
        }
        "ptrtoaddr" | "ptrtoint" => {
            let res = result.ok_or_else(|| c.err(format!("'{op}' requires a result")))?;
            let _from = parse_type(&mut c)?;
            let val = parse_operand(&mut c)?;
            c.eat("to");
            let to = parse_type(&mut c)?;
            Ok(Inst::PtrToInt {
                val,
                to,
                result: res,
            })
        }
        "inttoptr" => {
            let res = result.ok_or_else(|| c.err("'inttoptr' requires a result"))?;
            let from = parse_type(&mut c)?;
            let val = parse_operand(&mut c)?;
            c.eat("to");
            let to = parse_type(&mut c)?;
            Ok(Inst::IntToPtr {
                val,
                from,
                to,
                result: res,
            })
        }
        "freeze" => {
            let res = result.ok_or_else(|| c.err("'freeze' requires a result"))?;
            let ty = parse_type(&mut c)?;
            let val = parse_operand(&mut c)?;
            Ok(Inst::Freeze {
                ty,
                val,
                result: res,
            })
        }
        "extractvalue" => {
            let res = result.ok_or_else(|| c.err("'extractvalue' requires a result"))?;
            let agg_ty = parse_type(&mut c)?;
            let agg = parse_operand(&mut c)?;
            c.eat(",");
            let idx_tok = c
                .next()
                .ok_or_else(|| c.err("expected constant index in extractvalue"))?;
            let index = idx_tok
                .parse::<usize>()
                .map_err(|_| c.err(format!("invalid extractvalue index '{idx_tok}'")))?;
            Ok(Inst::ExtractValue {
                agg_ty,
                agg,
                index,
                result: res,
            })
        }
        "indirectbr" | "invoke" | "landingpad" | "resume" | "catchswitch" | "insertvalue"
        | "extractelement" | "insertelement" | "shufflevector" | "cmpxchg" | "va_arg"
        | "catchpad" | "cleanuppad" | "catchret" | "cleanupret" => Ok(Inst::Unsupported {
            opcode: op.to_string(),
        }),
        "fadd" | "fsub" | "fmul" | "fdiv" | "frem" | "fcmp" | "fneg" | "fptoui" | "fptosi"
        | "uitofp" | "sitofp" | "fptrunc" | "fpext" => Ok(Inst::Unsupported {
            opcode: format!("floating-point op '{op}'"),
        }),
        other => Ok(Inst::Unsupported {
            opcode: format!("opcode '{other}'"),
        }),
    };
    inst.map(ParsedItem::Ready)
}

fn parse_switch(c: &mut Cursor, result: Option<String>) -> LlvmResult<PendingTerm> {
    if result.is_some() {
        return Err(c.err("'switch' cannot have a result"));
    }
    let ty = parse_type(c)?;
    let val = parse_operand(c)?;
    c.eat(",");
    if !c.eat("label") {
        return Err(c.err("expected 'label' for switch default target"));
    }
    let def_tok = c
        .next()
        .ok_or_else(|| c.err("expected switch default label name"))?;
    let default_label = def_tok.strip_prefix('%').unwrap_or(&def_tok).to_string();

    let mut cases = Vec::new();
    if c.eat("[") {
        while c.peek() != Some("]") && c.peek().is_some() {
            let _cty = parse_type(c)?;
            let cval = parse_operand(c)?;
            c.eat(",");
            if !c.eat("label") {
                return Err(c.err("expected 'label' in switch case"));
            }
            let lbl_tok = c
                .next()
                .ok_or_else(|| c.err("expected case label in switch"))?;
            let case_lbl = lbl_tok.strip_prefix('%').unwrap_or(&lbl_tok).to_string();
            cases.push((cval, case_lbl));
        }
        c.eat("]");
    }
    Ok(PendingTerm::Switch {
        ty,
        val,
        default_label,
        cases,
    })
}

fn parse_callbr(c: &mut Cursor, result: Option<String>) -> LlvmResult<PendingTerm> {
    c.skip_attributes()?;
    while matches!(
        c.peek(),
        Some("fastcc" | "coldcc" | "ccc" | "x86_stdcallcc" | "x86_fastcallcc")
    ) {
        c.next();
    }
    c.skip_attributes()?;
    let ret_ty = parse_type(c)?;
    c.skip_attributes()?;
    if c.peek() == Some("(") {
        let mut depth = 0usize;
        while let Some(tok) = c.next() {
            if tok == "(" {
                depth += 1;
            } else if tok == ")" {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
        }
    }
    // Advance across asm template/constraints/args (or callee args) to `to label %default`.
    let mut default_label = None;
    while let Some(tok) = c.next() {
        if tok == "to" && c.peek() == Some("label") {
            c.next();
            if let Some(lbl) = c.next() {
                default_label = Some(lbl.strip_prefix('%').unwrap_or(&lbl).to_string());
                break;
            }
        }
    }
    let default_label = default_label.ok_or_else(|| c.err("expected 'to label' in callbr"))?;
    let mut indirect_labels = Vec::new();
    if c.eat("[") {
        while c.peek() != Some("]") && c.peek().is_some() {
            if c.eat("label") {
                if let Some(lbl) = c.next() {
                    indirect_labels.push(lbl.strip_prefix('%').unwrap_or(&lbl).to_string());
                }
            } else {
                c.next();
            }
        }
        c.eat("]");
    }
    Ok(PendingTerm::CallBr {
        ret_ty,
        result,
        default_label,
        indirect_labels,
    })
}

/// Lowers `switch` and `callbr` terminators to `icmp eq` + `br` cascades and
/// repairs incoming predecessor names in all target `phi` nodes.
fn desugar_pending_terminators(
    blocks: &mut Vec<Block>,
    pending: &[(usize, PendingTerm)],
    inst_dbg: &mut BTreeMap<(String, String), u64>,
) {
    if pending.is_empty() {
        return;
    }
    // Map (orig_pred_block, succ_block) -> Vec<actual_pred_block>
    let mut edge_rewrites: HashMap<(String, String), Vec<String>> = HashMap::new();
    let mut extra_blocks: Vec<Block> = Vec::new();

    for (bidx, term) in pending {
        let Some(blk) = blocks.get_mut(*bidx) else {
            continue;
        };
        let orig_name = blk.name.clone();
        let dbg_id = inst_dbg
            .get(&(orig_name.clone(), "br".to_string()))
            .copied();

        match term {
            PendingTerm::Switch {
                ty,
                val,
                default_label,
                cases,
            } => {
                if cases.is_empty() {
                    blk.insts.push(Inst::BrUncond {
                        dest: default_label.clone(),
                    });
                    continue;
                }
                for (k, (cval, ctarget)) in cases.iter().enumerate() {
                    let cur_blk_name = if k == 0 {
                        orig_name.clone()
                    } else {
                        format!("__sw_{orig_name}_{k}")
                    };
                    let false_dest = if k + 1 == cases.len() {
                        default_label.clone()
                    } else {
                        format!("__sw_{orig_name}_{}", k + 1)
                    };
                    let cmp_name = format!("__sw_cmp_{orig_name}_{k}");
                    let cmp_inst = Inst::ICmp {
                        pred: ICmpPred::Eq,
                        ty: ty.clone(),
                        lhs: val.clone(),
                        rhs: cval.clone(),
                        result: cmp_name.clone(),
                    };
                    let br_inst = Inst::BrCond {
                        cond: Operand::Local(cmp_name.clone()),
                        true_label: ctarget.clone(),
                        false_label: false_dest.clone(),
                    };
                    edge_rewrites
                        .entry((orig_name.clone(), ctarget.clone()))
                        .or_default()
                        .push(cur_blk_name.clone());
                    if k + 1 == cases.len() {
                        edge_rewrites
                            .entry((orig_name.clone(), default_label.clone()))
                            .or_default()
                            .push(cur_blk_name.clone());
                    }
                    if let Some(did) = dbg_id {
                        inst_dbg.insert((cur_blk_name.clone(), cmp_name), did);
                        inst_dbg.insert((cur_blk_name.clone(), "br".to_string()), did);
                    }
                    if k == 0 {
                        blk.insts.push(cmp_inst);
                        blk.insts.push(br_inst);
                    } else {
                        extra_blocks.push(Block {
                            name: cur_blk_name,
                            insts: vec![cmp_inst, br_inst],
                        });
                    }
                }
            }
            PendingTerm::CallBr {
                ret_ty,
                result,
                default_label,
                indirect_labels,
            } => {
                if let Some(res_name) = result {
                    if *ret_ty != Type::Void {
                        blk.insts.push(Inst::Call {
                            ret_ty: ret_ty.clone(),
                            callee: "__probare_callbr_asm".to_string(),
                            args: Vec::new(),
                            result: Some(res_name.clone()),
                        });
                    }
                }
                let mut targets = vec![default_label.clone()];
                for il in indirect_labels {
                    if !targets.contains(il) {
                        targets.push(il.clone());
                    }
                }
                if targets.len() == 1 {
                    blk.insts.push(Inst::BrUncond {
                        dest: default_label.clone(),
                    });
                    continue;
                }
                for k in 0..targets.len() - 1 {
                    let cur_blk_name = if k == 0 {
                        orig_name.clone()
                    } else {
                        format!("__cbr_{orig_name}_{k}")
                    };
                    let t_label = targets[k].clone();
                    let f_label = if k + 2 == targets.len() {
                        targets[k + 1].clone()
                    } else {
                        format!("__cbr_{orig_name}_{}", k + 1)
                    };
                    let cond_name = format!("__cbr_cond_{orig_name}_{k}");
                    let cond_inst = Inst::Call {
                        ret_ty: Type::Int(1),
                        callee: "__probare_nondet_bool".to_string(),
                        args: Vec::new(),
                        result: Some(cond_name.clone()),
                    };
                    let br_inst = Inst::BrCond {
                        cond: Operand::Local(cond_name.clone()),
                        true_label: t_label.clone(),
                        false_label: f_label.clone(),
                    };
                    edge_rewrites
                        .entry((orig_name.clone(), t_label.clone()))
                        .or_default()
                        .push(cur_blk_name.clone());
                    if k + 2 == targets.len() {
                        edge_rewrites
                            .entry((orig_name.clone(), f_label.clone()))
                            .or_default()
                            .push(cur_blk_name.clone());
                    }
                    if let Some(did) = dbg_id {
                        inst_dbg.insert((cur_blk_name.clone(), "br".to_string()), did);
                    }
                    if k == 0 {
                        blk.insts.push(cond_inst);
                        blk.insts.push(br_inst);
                    } else {
                        extra_blocks.push(Block {
                            name: cur_blk_name,
                            insts: vec![cond_inst, br_inst],
                        });
                    }
                }
            }
        }
    }

    blocks.extend(extra_blocks);

    // Rewrite PHI incoming predecessor labels for any split blocks.
    for blk in blocks.iter_mut() {
        let succ_name = blk.name.clone();
        for inst in &mut blk.insts {
            if let Inst::Phi { incoming, .. } = inst {
                let mut rebuilt = Vec::with_capacity(incoming.len());
                for (val, pred) in incoming.iter() {
                    if let Some(actual_preds) =
                        edge_rewrites.get(&(pred.clone(), succ_name.clone()))
                    {
                        for ap in actual_preds {
                            if !rebuilt.iter().any(|(_, p)| p == ap) {
                                rebuilt.push((val.clone(), ap.clone()));
                            }
                        }
                    } else if !rebuilt.iter().any(|(_, p)| p == pred) {
                        rebuilt.push((val.clone(), pred.clone()));
                    }
                }
                *incoming = rebuilt;
            }
        }
    }
}

fn parse_ret(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    if result.is_some() {
        return Err(c.err("'ret' cannot have a result"));
    }
    // `ret void` or `ret <ty> <value>`.
    if c.peek() == Some("void") {
        c.next();
        return Ok(Inst::Ret { value: None });
    }
    let ty = parse_type(c)?;
    let val = parse_operand(c)?;
    Ok(Inst::Ret {
        value: Some((val, ty)),
    })
}

fn parse_br(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    if result.is_some() {
        return Err(c.err("'br' cannot have a result"));
    }
    let t = c.next().ok_or_else(|| c.err("expected br target"))?;
    if t == "label" {
        let dest = parse_block_ref(c)?;
        return Ok(Inst::BrUncond { dest });
    }
    // `br i1 <cond>, label %t, label %f`
    if t != "i1" {
        return Err(c.unsupported(format!("br on non-i1 condition '{t}'")));
    }
    let cond = parse_operand(c)?;
    c.eat(",");
    c.eat("label");
    let true_label = parse_block_ref(c)?;
    c.eat(",");
    c.eat("label");
    let false_label = parse_block_ref(c)?;
    Ok(Inst::BrCond {
        cond,
        true_label,
        false_label,
    })
}

fn parse_block_ref(c: &mut Cursor) -> LlvmResult<String> {
    let t = c.next().ok_or_else(|| c.err("expected block label"))?;
    Ok(t.strip_prefix('%').unwrap_or(&t).to_string())
}

fn parse_binop(c: &mut Cursor, op: &str, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err(format!("'{op}' requires a result")))?;
    let binop = BinOp::parse(op).ok_or_else(|| c.err(format!("unknown binop '{op}'")))?;
    let mut nsw = false;
    let mut nuw = false;
    loop {
        match c.peek() {
            Some("nsw") => {
                nsw = true;
                c.next();
            }
            Some("nuw") => {
                nuw = true;
                c.next();
            }
            Some("disjoint") | Some("exact") => {
                // LLVM 18+ modifiers: `or disjoint`, `ashr exact`, `lshr exact`, `udiv exact`, `sdiv exact`
                c.next();
            }
            _ => break,
        }
    }
    let ty = parse_type(c)?;
    let lhs = parse_operand(c)?;
    c.eat(",");
    let rhs = parse_operand(c)?;
    Ok(Inst::BinOp {
        op: binop,
        nsw,
        nuw,
        ty,
        lhs,
        rhs,
        result,
    })
}

fn parse_icmp(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'icmp' requires a result"))?;
    if c.peek() == Some("samesign") {
        c.next();
    }
    let pred_tok = c.next().ok_or_else(|| c.err("expected icmp predicate"))?;
    let pred = ICmpPred::parse(&pred_tok)
        .ok_or_else(|| c.unsupported(format!("icmp predicate '{pred_tok}'")))?;
    let ty = parse_type(c)?;
    let lhs = parse_operand(c)?;
    c.eat(",");
    let rhs = parse_operand(c)?;
    Ok(Inst::ICmp {
        pred,
        ty,
        lhs,
        rhs,
        result,
    })
}

fn parse_select(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'select' requires a result"))?;
    c.eat("i1");
    let cond = parse_operand(c)?;
    c.eat(",");
    let ty = parse_type(c)?;
    let t = parse_operand(c)?;
    c.eat(",");
    let _ = parse_type(c)?; // operand type repeated for the false arm
    let f = parse_operand(c)?;
    Ok(Inst::Select {
        ty,
        cond,
        t,
        f,
        result,
    })
}

fn parse_cast(c: &mut Cursor, op: &str, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err(format!("'{op}' requires a result")))?;
    while let Some(t) = c.peek() {
        if matches!(t, "nuw" | "nsw" | "nneg") {
            c.next();
        } else {
            break;
        }
    }
    let from = parse_type(c)?;
    let val = parse_operand(c)?;
    c.eat("to");
    let to = parse_type(c)?;
    match op {
        "trunc" => Ok(Inst::Trunc {
            from,
            to,
            val,
            result,
        }),
        "zext" => Ok(Inst::ZExt {
            from,
            to,
            val,
            result,
        }),
        "sext" => Ok(Inst::SExt {
            from,
            to,
            val,
            result,
        }),
        _ => Err(c.err(format!("unknown cast '{op}'"))),
    }
}

fn parse_phi(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'phi' requires a result"))?;
    let ty = parse_type(c)?;
    let mut incoming = Vec::new();
    while c.eat("[") {
        let val = parse_operand(c)?;
        c.eat(",");
        let block = parse_block_ref(c)?;
        c.eat("]");
        incoming.push((val, block));
        c.eat(",");
    }
    if incoming.is_empty() {
        return Err(c.err("phi with no incoming values"));
    }
    Ok(Inst::Phi {
        ty,
        incoming,
        result,
    })
}

fn parse_call(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    // `call [ret-attrs] [calling-conv] <ret> @name(args)` — result is None for void calls.
    // Skip optional calling convention like `fastcc`, `ccc`, etc.
    c.skip_attributes()?;
    while let Some(s) = c.peek() {
        if matches!(
            s,
            "fastcc" | "coldcc" | "ccc" | "x86_stdcallcc" | "x86_fastcallcc"
        ) {
            c.next();
        } else {
            break;
        }
    }
    c.skip_attributes()?;
    let ret_ty = parse_type(c)?;
    c.skip_attributes()?;
    while let Some(s) = c.peek() {
        if matches!(s, "fastcc" | "coldcc" | "ccc") {
            c.next();
        } else {
            break;
        }
    }
    c.skip_attributes()?;
    // Skip optional explicit function-type signature `(param_tys...)` emitted before variadic/indirect callees.
    if c.peek() == Some("(") {
        let mut depth = 0usize;
        while let Some(tok) = c.next() {
            if tok == "(" {
                depth += 1;
            } else if tok == ")" {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
        }
        c.skip_attributes()?;
    }
    // `call void asm sideeffect "", "~{memory},..."()` inline assembly barrier handling.
    let name_tok = c.next().ok_or_else(|| c.err("expected callee"))?;
    if name_tok == "asm" {
        while matches!(
            c.peek(),
            Some("sideeffect" | "alignstack" | "inteldialect" | "unwind")
        ) {
            c.next();
        }
        let template = c.next().unwrap_or_default();
        c.eat(",");
        let _constraints = c.next();
        if template == "\"\"" && result.is_none() && ret_ty == Type::Void {
            return Ok(Inst::Fence {
                ordering: "asm_barrier".to_string(),
            });
        }
        return Ok(Inst::Unsupported {
            opcode: "inline_asm".to_string(),
        });
    }
    let indirect_reg = name_tok.strip_prefix('%').map(|s| s.to_string());
    let callee = if let Some(stripped) = name_tok.strip_prefix('@') {
        stripped.to_string()
    } else if indirect_reg.is_some() {
        String::new()
    } else {
        return Err(c.err(format!("expected callee '@name', got '{name_tok}'")));
    };

    c.eat("(");
    let mut args = Vec::new();
    while c.peek() != Some(")") && c.peek().is_some() {
        if c.peek() == Some("metadata") && c.lenient {
            // Skip metadata arguments in debug/lifetime intrinsics
            while c.peek().is_some() && c.peek() != Some(",") && c.peek() != Some(")") {
                c.next();
            }
            c.eat(",");
            continue;
        }
        let aty = parse_type(c)?;
        c.skip_attributes()?;
        let aval = parse_operand(c)?;
        args.push((aval, aty));
        c.eat(",");
    }
    c.eat(")");

    if let Some(reg_name) = indirect_reg {
        return Ok(Inst::IndirectCall {
            ret_ty,
            callee: Operand::Local(reg_name),
            args,
            result,
        });
    }

    if callee == "llvm.assume" {
        if args.len() != 1 {
            return Err(c.err("llvm.assume expects one argument"));
        }
        return Ok(Inst::Assume {
            cond: args[0].0.clone(),
        });
    }
    if callee == "llvm.trap" || callee == "llvm.ubsantrap" {
        if c.lenient {
            return Ok(Inst::Call {
                ret_ty,
                callee,
                args,
                result,
            });
        }
        return Ok(Inst::Unsupported { opcode: callee });
    }
    if callee.starts_with("llvm.umin.")
        || callee.starts_with("llvm.umax.")
        || callee.starts_with("llvm.smin.")
        || callee.starts_with("llvm.smax.")
    {
        let res_name =
            result.ok_or_else(|| c.err(format!("intrinsic '@{callee}' requires a result")))?;
        if args.len() != 2 {
            return Err(c.err(format!("intrinsic '@{callee}' expects 2 arguments")));
        }
        let pred = if callee.starts_with("llvm.umin.") {
            ICmpPred::Ult
        } else if callee.starts_with("llvm.umax.") {
            ICmpPred::Ugt
        } else if callee.starts_with("llvm.smin.") {
            ICmpPred::Slt
        } else {
            ICmpPred::Sgt
        };
        return Ok(Inst::MinMax {
            pred,
            ty: args[0].1.clone(),
            lhs: args[0].0.clone(),
            rhs: args[1].0.clone(),
            result: res_name,
        });
    }
    if callee.starts_with("llvm.uadd.sat.") || callee.starts_with("llvm.usub.sat.") {
        let res_name =
            result.ok_or_else(|| c.err(format!("intrinsic '@{callee}' requires a result")))?;
        if args.len() != 2 {
            return Err(c.err(format!("intrinsic '@{callee}' expects 2 arguments")));
        }
        let op = if callee.starts_with("llvm.uadd.sat.") {
            BinOp::UAddSat
        } else {
            BinOp::USubSat
        };
        return Ok(Inst::BinOp {
            op,
            nsw: false,
            nuw: false,
            ty: args[0].1.clone(),
            lhs: args[0].0.clone(),
            rhs: args[1].0.clone(),
            result: res_name,
        });
    }
    if callee.starts_with("llvm.lifetime.")
        || callee.starts_with("llvm.invariant.start.")
        || callee.starts_with("llvm.invariant.end.")
        || callee.starts_with("llvm.experimental.noalias")
    {
        return Ok(Inst::Assume {
            cond: Operand::ConstBool(true),
        });
    }
    if callee.starts_with("llvm.masked.load")
        || callee.starts_with("llvm.masked.store")
        || callee.starts_with("llvm.memcpy.")
        || callee.starts_with("llvm.memmove.")
        || callee.starts_with("llvm.memset.")
        || callee.starts_with("llvm.fma.")
        || callee.starts_with("llvm.fmuladd.")
        || callee.starts_with("llvm.fshl.i")
        || callee.starts_with("llvm.fshr.i")
        || callee.starts_with("llvm.bswap.i")
        || callee.starts_with("llvm.abs.i")
        || callee.starts_with("llvm.ctpop.i")
        || callee.starts_with("llvm.ctlz.i")
        || callee.starts_with("llvm.cttz.i")
        || callee.starts_with("llvm.bitreverse.i")
        || callee.starts_with("llvm.expect.i")
        || callee.starts_with("llvm.objectsize.i")
        || callee.starts_with("llvm.uadd.with.overflow.i")
        || callee.starts_with("llvm.usub.with.overflow.i")
        || callee.starts_with("llvm.umul.with.overflow.i")
        || callee.starts_with("llvm.sadd.with.overflow.i")
        || callee.starts_with("llvm.ssub.with.overflow.i")
        || callee.starts_with("llvm.smul.with.overflow.i")
    {
        return Ok(Inst::Call {
            ret_ty,
            callee,
            args,
            result,
        });
    }
    if c.lenient && callee.starts_with("llvm.") {
        if callee.starts_with("llvm.dbg.") {
            return Ok(Inst::Assume {
                cond: Operand::ConstBool(true),
            });
        }
        return Ok(Inst::Call {
            ret_ty,
            callee,
            args,
            result,
        });
    }
    if callee.starts_with("llvm.") {
        return Ok(Inst::Unsupported {
            opcode: format!("intrinsic '@{callee}'"),
        });
    }

    Ok(Inst::Call {
        ret_ty,
        callee,
        args,
        result,
    })
}

/// `%p = alloca <ty>[, align <n>]`.
fn parse_alloca(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'alloca' requires a result"))?;
    let ty = parse_type(c)?;
    Ok(Inst::Alloca { ty, result })
}

/// `%v = load [atomic] [volatile] <ty>, ptr [addrspace(N)] <ptr>[, ...]`.
fn parse_load(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'load' requires a result"))?;
    let mut atomic = false;
    let mut volatile = false;
    loop {
        if c.eat("atomic") {
            atomic = true;
        } else if c.eat("volatile") {
            volatile = true;
        } else {
            break;
        }
    }
    let ty = parse_type(c)?;
    c.eat(",");
    if !c.eat("ptr") {
        return Err(c.unsupported("load from non-ptr operand (typed pointers)"));
    }
    let addrspace = parse_optional_addrspace(c);
    let ptr = parse_operand(c)?;
    Ok(Inst::Load {
        atomic,
        volatile,
        addrspace,
        ty,
        ptr,
        result,
    })
}

/// `store [atomic] [volatile] <ty> <val>, ptr [addrspace(N)] <ptr>[, ...]`.
fn parse_store(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    if result.is_some() {
        return Err(c.err("'store' cannot have a result"));
    }
    let mut atomic = false;
    let mut volatile = false;
    loop {
        if c.eat("atomic") {
            atomic = true;
        } else if c.eat("volatile") {
            volatile = true;
        } else {
            break;
        }
    }
    let ty = parse_type(c)?;
    let val = parse_operand(c)?;
    c.eat(",");
    if !c.eat("ptr") {
        return Err(c.unsupported("store to non-ptr operand (typed pointers)"));
    }
    let addrspace = parse_optional_addrspace(c);
    let ptr = parse_operand(c)?;
    Ok(Inst::Store {
        atomic,
        volatile,
        addrspace,
        ty,
        val,
        ptr,
    })
}

/// `fence [syncscope(...)] <ordering>`.
fn parse_fence(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    if result.is_some() {
        return Err(c.err("'fence' cannot have a result"));
    }
    if c.eat("syncscope") && c.eat("(") {
        while let Some(tok) = c.next() {
            if tok == ")" {
                break;
            }
        }
    }
    let ordering = c.next().unwrap_or_else(|| "seq_cst".to_string());
    Ok(Inst::Fence { ordering })
}

/// `%r = atomicrmw [volatile] <op> ptr <ptr>, <ty> <val> [syncscope(...)] <ordering>[, align <n>]`.
fn parse_atomicrmw(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'atomicrmw' requires a result"))?;
    c.eat("volatile");
    let sub_tok = c
        .next()
        .ok_or_else(|| c.err("expected atomicrmw operation"))?;
    let Some(op) = AtomicRmwOp::parse(&sub_tok) else {
        return Ok(Inst::Unsupported {
            opcode: format!("atomicrmw {sub_tok}"),
        });
    };
    if !c.eat("ptr") {
        return Err(c.unsupported("atomicrmw on non-ptr operand (typed pointers)"));
    }
    let _ = parse_optional_addrspace(c);
    let ptr = parse_operand(c)?;
    c.eat(",");
    let ty = parse_type(c)?;
    let val = parse_operand(c)?;
    if c.eat("syncscope") && c.eat("(") {
        while let Some(tok) = c.next() {
            if tok == ")" {
                break;
            }
        }
    }
    let ordering = c.next().unwrap_or_else(|| "seq_cst".to_string());
    Ok(Inst::AtomicRmw {
        op,
        ptr,
        ty,
        val,
        ordering,
        result,
    })
}

/// `%q = getelementptr [inbounds] [nuw] [nusw] <ty>, ptr <base>, <indices...>`.
fn parse_gep(c: &mut Cursor, result: Option<String>) -> LlvmResult<Inst> {
    let result = result.ok_or_else(|| c.err("'getelementptr' requires a result"))?;
    let mut inbounds = false;
    loop {
        match c.peek() {
            Some("inbounds") => {
                inbounds = true;
                c.next();
            }
            Some("nuw") | Some("nusw") => {
                // no-unsigned-wrap flag: irrelevant to the byte-offset model.
                c.next();
            }
            _ => break,
        }
    }
    let ty = parse_type(c)?;
    c.eat(",");
    if !c.eat("ptr") {
        return Err(c.unsupported("getelementptr on non-ptr operand (typed pointers)"));
    }
    let _ = parse_optional_addrspace(c);
    let base = parse_operand(c)?;
    c.eat(",");
    let mut indices = Vec::new();
    while c.peek().is_some() && !c.peek().is_some_and(|t| t.starts_with('!')) {
        let it = parse_type(c)?;
        let iv = parse_operand(c)?;
        indices.push((iv, it));
        c.eat(",");
    }
    Ok(Inst::GetElementPtr {
        inbounds,
        ty,
        base,
        indices,
        result,
    })
}

/// Parses a whole module from `.ll` source text.
pub fn parse_module(source: &str) -> LlvmResult<Module> {
    parse_module_internal(source, false, None)
}

/// Parses only the target functions (plus their transitive callees and direct
/// callers for inter-procedural summaries/bounds) when `target_funcs` is `Some`.
pub fn parse_module_for_funcs(source: &str, target_funcs: Option<&[String]>) -> LlvmResult<Module> {
    parse_module_internal(source, false, target_funcs)
}

/// Parses a whole module in lenient discovery mode for directed hybrid fuzzing.
///
/// Preserves global references, indirect calls, `llvm.bswap.*` intrinsics,
/// nested struct layouts, and strips debug/lifetime metadata calls rather than
/// rejecting the whole module up front.
pub fn parse_module_lenient(source: &str) -> LlvmResult<Module> {
    parse_module_internal(source, true, None)
}

fn parse_range_metadata_node(rhs: &str) -> Option<(i128, i128)> {
    let inner = rhs.strip_prefix("!{")?.strip_suffix('}')?.trim();
    let (lhs, r) = inner.split_once(',')?;
    let parse_typed = |part: &str| -> Option<i128> {
        let mut it = part.split_whitespace();
        let ty = it.next()?;
        if !ty.starts_with('i') {
            return None;
        }
        parse_i128_literal(it.next()?)
    };
    Some((parse_typed(lhs)?, parse_typed(r)?))
}

fn parse_const_init_bytes(c: &mut Cursor, ty: &Type) -> Option<Vec<u8>> {
    match (ty, c.peek()) {
        (_, Some("zeroinitializer")) => {
            c.next();
            let (sz, _) = size_and_align(ty)?;
            (sz <= 256).then(|| vec![0u8; sz as usize])
        }
        (Type::Int(w), Some(tok)) => {
            let v = parse_i128_literal(tok)?;
            c.next();
            let bytes = (*w).div_ceil(8).clamp(1, 8) as usize;
            let val_u64 = v as i64 as u64;
            Some(val_u64.to_le_bytes()[..bytes].to_vec())
        }
        (Type::Array(n, elem), Some("c")) if matches!(**elem, Type::Int(8)) => {
            c.next();
            let s = c.next()?;
            let inner = s.strip_prefix('"')?.strip_suffix('"')?;
            let raw = inner.as_bytes();
            let mut out = Vec::with_capacity(*n as usize);
            let mut i = 0;
            while i < raw.len() {
                if raw[i] == b'\\' && i + 2 < raw.len() {
                    if let Ok(hex) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                        if let Ok(b) = u8::from_str_radix(hex, 16) {
                            out.push(b);
                            i += 3;
                            continue;
                        }
                    }
                }
                out.push(raw[i]);
                i += 1;
            }
            if out.len() <= 256 {
                out.resize(*n as usize, 0);
                Some(out)
            } else {
                None
            }
        }
        (Type::Array(n, elem), Some("[")) => {
            if let Type::Int(w) = **elem {
                c.next();
                let elem_bytes = w.div_ceil(8).clamp(1, 8) as usize;
                let total = (*n as usize).saturating_mul(elem_bytes);
                if total > 256 {
                    return None;
                }
                let mut out = Vec::with_capacity(total);
                while c.peek() != Some("]") && c.peek().is_some() {
                    let _ = parse_type(c).ok()?;
                    let tok = c.next()?;
                    let v = parse_i128_literal(&tok)? as i64 as u64;
                    out.extend_from_slice(&v.to_le_bytes()[..elem_bytes]);
                    c.eat(",");
                }
                Some(out)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_global_decl(
    body: &str,
    line: usize,
    lenient: bool,
) -> Option<(String, Type, Option<Vec<u8>>)> {
    let toks = tokenize(body);
    let mut c = Cursor::new_with_mode(toks, line, lenient);
    let raw_name = c.next()?;
    let gname = raw_name.strip_prefix('@')?.to_string();
    if !c.eat("=") {
        return None;
    }
    let mut saw_global_kw = false;
    let mut is_const = false;
    while let Some(tok) = c.peek() {
        if tok == "global" {
            saw_global_kw = true;
            c.next();
            break;
        }
        if tok == "constant" {
            saw_global_kw = true;
            is_const = true;
            c.next();
            break;
        }
        if tok == "alias" {
            return None;
        }
        c.next();
    }
    if !saw_global_kw {
        return None;
    }
    let ty = parse_type(&mut c).ok()?;
    let init_bytes = if is_const {
        parse_const_init_bytes(&mut c, &ty)
    } else {
        None
    };
    if ty.is_supported() && ty != Type::Void {
        Some((gname, ty, init_bytes))
    } else {
        None
    }
}

fn extract_defined_fn_name(header: &str) -> Option<String> {
    let bytes = header.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b';' {
            break;
        }
        if bytes[i] == b'@' {
            let start = i + 1;
            if start < bytes.len() && bytes[start] == b'"' {
                let mut end = start + 1;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += 1;
                }
                if end < bytes.len() {
                    let after = header[end + 1..].trim_start();
                    if after.starts_with('(') {
                        return Some(header[start + 1..end].to_string());
                    }
                }
            } else {
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric()
                        || matches!(bytes[end], b'_' | b'.' | b'$' | b'-'))
                {
                    end += 1;
                }
                if end > start {
                    let after = header[end..].trim_start();
                    if after.starts_with('(') {
                        return Some(header[start..end].to_string());
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn for_each_at_symbol(line: &str, mut cb: impl FnMut(&str)) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b';' {
            break;
        }
        if bytes[i] == b'@' {
            let start = i + 1;
            if start < bytes.len() && bytes[start] == b'"' {
                let mut end = start + 1;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += 1;
                }
                if end < bytes.len() {
                    cb(&line[start + 1..end]);
                    i = end + 1;
                    continue;
                }
            } else {
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric()
                        || matches!(bytes[end], b'_' | b'.' | b'$' | b'-'))
                {
                    end += 1;
                }
                if end > start {
                    cb(&line[start..end]);
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn find_define_end_line(lines: &[&str], start: usize) -> usize {
    let header_body = strip_ir_comment(lines[start]).trim();
    if header_body.contains('{') && header_body.ends_with('}') {
        return start + 1;
    }
    let mut j = start + 1;
    while j < lines.len() {
        if strip_ir_comment(lines[j]).trim() == "}" {
            return j + 1;
        }
        j += 1;
    }
    lines.len()
}

fn compute_needed_func_ranges(lines: &[&str], targets: &[String]) -> HashMap<usize, (bool, usize)> {
    let mut defs: Vec<(String, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let body = strip_ir_comment(lines[i]).trim();
        if is_define(body) {
            let end = find_define_end_line(lines, i);
            let fname = extract_defined_fn_name(body).unwrap_or_default();
            defs.push((fname, i, end));
            i = end;
        } else {
            i += 1;
        }
    }

    let mut name_to_indices: HashMap<&str, Vec<usize>> = HashMap::with_capacity(defs.len());
    for (idx, (fname, _, _)) in defs.iter().enumerate() {
        name_to_indices.entry(fname.as_str()).or_default().push(idx);
    }

    let target_set: std::collections::HashSet<&str> = targets.iter().map(String::as_str).collect();
    let mut parse_mask = vec![false; defs.len()];
    let mut queue: Vec<usize> = Vec::new();

    for t in targets {
        if let Some(idxs) = name_to_indices.get(t.as_str()) {
            for &idx in idxs {
                if !parse_mask[idx] {
                    parse_mask[idx] = true;
                    queue.push(idx);
                }
            }
        }
    }

    // Include direct callers mentioning `@target` for caller-aware bounds.
    if !target_set.is_empty() {
        for (idx, (_, start, end)) in defs.iter().enumerate() {
            if parse_mask[idx] {
                continue;
            }
            let mentions_target = lines[*start..*end].iter().any(|l| {
                let mut found = false;
                for_each_at_symbol(l, |sym| {
                    if target_set.contains(sym) {
                        found = true;
                    }
                });
                found
            });
            if mentions_target {
                parse_mask[idx] = true;
            }
        }
    }

    // Transitively include defined callees needed for summaries of target functions.
    let mut q_pos = 0;
    while q_pos < queue.len() {
        let idx = queue[q_pos];
        q_pos += 1;
        let (_, start, end) = defs[idx];
        for l in &lines[start..end] {
            for_each_at_symbol(l, |sym| {
                if let Some(callee_idxs) = name_to_indices.get(sym) {
                    for &cidx in callee_idxs {
                        if !parse_mask[cidx] {
                            parse_mask[cidx] = true;
                            queue.push(cidx);
                        }
                    }
                }
            });
        }
    }

    let mut range_by_start = HashMap::with_capacity(defs.len());
    for (idx, (_, start, end)) in defs.into_iter().enumerate() {
        range_by_start.insert(start, (parse_mask[idx], end));
    }
    range_by_start
}

fn parse_module_internal(
    source: &str,
    lenient: bool,
    target_funcs: Option<&[String]>,
) -> LlvmResult<Module> {
    let lines: Vec<&str> = source.lines().collect();
    let mut functions = Vec::new();
    let mut structs: Vec<(String, StructLayout)> = Vec::new();
    let mut globals: Vec<(String, Type)> = Vec::new();
    let mut const_globals: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut i = 0;

    // Fused pre-pass: resolve `%name = type { ... }` struct layouts, `!assume` metadata, and `!range` intervals.
    let mut raw_struct_lines: Vec<(usize, &str)> = Vec::new();
    let mut metadata_nodes: HashMap<String, FunctionAssumptions> = HashMap::new();
    let mut range_nodes: HashMap<String, (i128, i128)> = HashMap::new();
    for (line_idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with('!') {
            if let Some((lhs, rhs)) = trimmed.split_once('=') {
                let id = lhs.trim();
                let rhs = rhs.trim().trim_start_matches("distinct").trim();
                if id.starts_with('!') && rhs.starts_with("!{") {
                    if let Some(rng) = parse_range_metadata_node(rhs) {
                        range_nodes.insert(id.to_string(), rng);
                    }
                    let fa = parse_metadata_node_assumptions(rhs);
                    if !fa.params.is_empty() || fa.max_size.is_some() {
                        metadata_nodes.insert(id.to_string(), fa);
                    }
                }
            }
            continue;
        }
        let body = strip_ir_comment(raw).trim();
        if body.starts_with('%') && body.contains("= type") {
            raw_struct_lines.push((line_idx + 1, body));
        }
    }
    if !raw_struct_lines.is_empty() {
        let mut pending = raw_struct_lines;
        let mut progress = true;
        while progress && !pending.is_empty() {
            progress = false;
            let mut still_pending = Vec::new();
            for (lno, sbody) in pending {
                if sbody.ends_with("type opaque") {
                    let name = sbody
                        .split('=')
                        .next()
                        .unwrap_or("%opaque")
                        .trim()
                        .to_string();
                    structs.push((
                        name,
                        StructLayout {
                            size: 8,
                            fields: Vec::new(),
                        },
                    ));
                    progress = true;
                } else {
                    match parse_struct_type(sbody, lno, lenient, &structs) {
                        Ok(pair) => {
                            structs.push(pair);
                            progress = true;
                        }
                        Err(_) => still_pending.push((lno, sbody)),
                    }
                }
            }
            pending = still_pending;
        }
        for (lno, sbody) in pending {
            match parse_struct_type(sbody, lno, lenient, &structs) {
                Ok(pair) => structs.push(pair),
                Err(LlvmError::Unsupported { .. }) => {
                    // Self-referential or exotic C++ struct layout: record opaque fallback
                    // so unrelated functions in the module still parse cleanly.
                    let name = sbody
                        .split('=')
                        .next()
                        .unwrap_or("%opaque")
                        .trim()
                        .to_string();
                    structs.push((
                        name,
                        StructLayout {
                            size: 8,
                            fields: Vec::new(),
                        },
                    ));
                }
                Err(e) => return Err(e),
            }
        }
    }

    let needed_ranges = target_funcs.map(|t| compute_needed_func_ranges(&lines, t));

    while i < lines.len() {
        let raw = lines[i];
        let body = strip_ir_comment(raw).trim();

        if body.is_empty() {
            i += 1;
            continue;
        }
        // Module-level metadata, attributes, flags, COMDAT groups, identifiers.
        if body.starts_with('!')
            || body.starts_with("attributes ")
            || body.starts_with("source_filename")
            || body.starts_with("target ")
            || body.starts_with("module asm")
            || body.starts_with("uselistorder")
            || body.starts_with('$')
        {
            i += 1;
            continue;
        }
        // External declarations: recorded nowhere; calls to them are unsupported.
        if is_declare(body) {
            i += 1;
            continue;
        }
        // Named struct type definition `%name = type { ... }` (already resolved in pre-pass).
        if body.starts_with('%') && body.contains("= type") {
            i += 1;
            continue;
        }
        // Global variable / constant definition.
        // Mutable `global <ty>` declarations are recorded for concurrency & shared-memory modeling;
        // string constants and benchmarking counters without `global` are skipped.
        if body.starts_with('@') && body.contains('=') {
            if let Some((gname, gty, init_bytes)) = parse_global_decl(body, i + 1, lenient) {
                globals.push((gname.clone(), gty));
                if let Some(bytes) = init_bytes {
                    const_globals.insert(gname, bytes);
                }
            }
            i += 1;
            continue;
        }
        // Function definition.
        if is_define(body) {
            if let Some(ref map) = needed_ranges {
                if let Some(&(should_parse, end_line)) = map.get(&i) {
                    if !should_parse {
                        i = end_line;
                        continue;
                    }
                }
            }
            match parse_function(&lines, i, lenient, &metadata_nodes, &range_nodes, &structs) {
                Ok((func, next)) => {
                    functions.push(func);
                    i = next;
                }
                Err(LlvmError::Unsupported { construct, .. }) => {
                    // Preserve module parsing when one function header uses an unsupported
                    // attribute (e.g. `varargs`): skip its body and emit a
                    // stub function with `Inst::Unsupported` so it reports Unsupported while
                    // all remaining functions still verify.
                    let fname = body
                        .split('@')
                        .nth(1)
                        .and_then(|s| s.split('(').next())
                        .unwrap_or("unknown")
                        .trim()
                        .to_string();
                    let mut j = i + 1;
                    while j < lines.len() {
                        if lines[j].trim() == "}" {
                            j += 1;
                            break;
                        }
                        j += 1;
                    }
                    functions.push(Function {
                        name: fname,
                        ret_ty: Type::Void,
                        params: Vec::new(),
                        param_addrspaces: Vec::new(),
                        blocks: vec![Block {
                            name: "entry".to_string(),
                            insts: vec![Inst::Unsupported { opcode: construct }],
                        }],
                        preconditions: Vec::new(),
                        concurrent_peers: Vec::new(),
                        inst_dbg: std::collections::BTreeMap::new(),
                        inst_ranges: std::collections::BTreeMap::new(),
                        assumptions: FunctionAssumptions::default(),
                    });
                    i = j;
                }
                Err(e) => return Err(e),
            }
            continue;
        }
        // Anything else at the top level.
        return Err(LlvmError::Unsupported {
            construct: body
                .split_whitespace()
                .next()
                .unwrap_or("construct")
                .to_string(),
            line: i + 1,
        });
    }

    let debug_info = crate::debuginfo::DebugInfoTable::parse(source);
    Ok(Module {
        functions,
        structs,
        globals,
        const_globals,
        debug_info,
    })
}

/// Parses `%name = type { fields }` / `%name = type <{ fields }>` into the
/// struct name and its flattened layout. Packed (`<{ ... }>`) structs use
/// alignment 1; ordinary structs use each field's natural alignment.
fn parse_struct_type(
    body: &str,
    line: usize,
    lenient: bool,
    known_structs: &[(String, StructLayout)],
) -> LlvmResult<(String, StructLayout)> {
    let toks = tokenize(body);
    let mut c = Cursor::new_with_mode(toks, line, lenient);
    let name = c.next().ok_or_else(|| c.err("expected struct name"))?;
    if !name.starts_with('%') {
        return Err(c.err("expected '%name' struct definition"));
    }
    c.eat("=");
    c.eat("type");
    let packed = c.eat("<");
    c.eat("{");

    let mut fields: Vec<(Type, u64)> = Vec::new();
    let mut offset: u64 = 0;
    let mut align: u64 = 1;
    loop {
        if c.eat("}") {
            break;
        }
        if c.eat(">") {
            c.eat("}");
            break;
        }
        let ty = parse_type(&mut c)?;
        let (size, a) = resolve_struct_field_size_align(&ty, known_structs, lenient)
            .ok_or_else(|| c.unsupported(format!("struct field type '{ty}'")))?;
        let a = if packed { 1 } else { a };
        align = align.max(a);
        // Align the field offset up to the field's alignment.
        offset = offset.div_ceil(a) * a;
        fields.push((ty, offset));
        offset += size;
        c.eat(",");
    }

    // Round total size up to the struct's alignment.
    let size = offset.div_ceil(align) * align;
    Ok((name, StructLayout { size, fields }))
}

fn resolve_struct_field_size_align(
    ty: &Type,
    known_structs: &[(String, StructLayout)],
    lenient: bool,
) -> Option<(u64, u64)> {
    match ty {
        Type::Other(s) if s.starts_with('%') => {
            if let Some((_, sub)) = known_structs.iter().find(|(n, _)| n == s) {
                Some((sub.size.max(1), 8.min(sub.size.max(1))))
            } else if lenient {
                Some((8, 8))
            } else {
                None
            }
        }
        Type::Array(n, elem) => {
            let (es, ea) = resolve_struct_field_size_align(elem, known_structs, lenient)?;
            Some((es.saturating_mul(*n), ea))
        }
        Type::Struct(fields) => {
            let mut off = 0u64;
            let mut al = 1u64;
            for f in fields {
                let (fs, fa) = resolve_struct_field_size_align(f, known_structs, lenient)?;
                al = al.max(fa);
                off = off.div_ceil(fa) * fa + fs;
            }
            Some((off.div_ceil(al) * al, al))
        }
        t => size_and_align(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_basic() {
        let t = tokenize("%3 = add nsw i32 %0, %1, !dbg !17");
        assert_eq!(
            t,
            vec!["%3", "=", "add", "nsw", "i32", "%0", ",", "%1", ",", "!dbg", "!17"]
        );
    }

    #[test]
    fn tokenize_negative() {
        let t = tokenize("icmp eq i32 %0, -2147483648");
        assert_eq!(t, vec!["icmp", "eq", "i32", "%0", ",", "-2147483648"]);
    }

    #[test]
    fn tokenize_array_type() {
        let t = tokenize("[4 x i32]");
        assert_eq!(t, vec!["[", "4", "x", "i32", "]"]);
    }

    #[test]
    fn block_label_detection() {
        assert_eq!(block_label("4: ; preds = %2"), Some("4".to_string()));
        assert_eq!(block_label("entry:"), Some("entry".to_string()));
        assert_eq!(block_label("  %3 = add i32 %0, %1"), None);
    }

    #[test]
    // SPEC: T5.R001
    fn parse_minimal_module() {
        let src = "define i32 @f(i32 %a) {\n  %r = add nsw i32 %a, 1\n  ret i32 %r\n}\n";
        let m = match parse_module(src) {
            Ok(m) => m,
            Err(e) => panic!("unexpected parse error: {e}"),
        };
        assert_eq!(m.functions.len(), 1);
        assert_eq!(m.functions[0].name, "f");
        assert_eq!(m.functions[0].blocks.len(), 1);
    }

    #[test]
    fn parse_llvm22_ptrtoaddr_freeze_asm_barrier_and_uadd_overflow() {
        let src = r#"
declare { i32, i1 } @llvm.uadd.with.overflow.i32(i32, i32)

define i32 @torture(i32 %a, i32 %b) {
entry:
  %buf = alloca [8 x i8], align 8
  %addr = ptrtoaddr ptr %buf to i64
  %fa = freeze i32 %a
  call void asm sideeffect "", "~{memory},~{flags}"()
  %pair = call { i32, i1 } @llvm.uadd.with.overflow.i32(i32 %fa, i32 %b)
  %sum = extractvalue { i32, i1 } %pair, 0
  %ovf = extractvalue { i32, i1 } %pair, 1
  %z = trunc i64 %addr to i32
  %out = select i1 %ovf, i32 %z, i32 %sum
  ret i32 %out
}
"#;
        let m = match parse_module(src) {
            Ok(m) => m,
            Err(e) => panic!("LLVM 22 strict parse failed: {e}"),
        };
        assert_eq!(m.functions.len(), 1);
        let insts = &m.functions[0].blocks[0].insts;
        assert!(insts.iter().any(|i| matches!(i, Inst::PtrToInt { .. })));
        assert!(insts.iter().any(|i| matches!(i, Inst::Freeze { .. })));
        assert!(insts.iter().any(|i| matches!(i, Inst::Fence { ordering } if ordering == "asm_barrier")));
        assert!(insts.iter().any(|i| matches!(i, Inst::ExtractValue { index: 0, .. })));
        assert!(insts.iter().any(|i| matches!(i, Inst::ExtractValue { index: 1, .. })));
    }

    #[test]
    fn parses_switch_callbr_inttoptr_and_assume_metadata() {
        let src = r#"
@__tracepoint_test = global [2 x i64] zeroinitializer
define i32 @kernel_patterns(i32 %sel, ptr %p) !assume !1 {
entry:
  %raw = ptrtoint ptr %p to i64
  %adj = sub i64 %raw, 16
  %container = inttoptr i64 %adj to ptr
  store ptr inttoptr (i64 1 to ptr), ptr %container
  callbr void asm sideeffect "1: nop", "i,!i"(ptr nonnull getelementptr inbounds nuw (i8, ptr @__tracepoint_test, i64 8))
    to label %fall [label %alt]
alt:
  br label %fall
fall:
  %v = phi i32 [ 10, %entry ], [ 20, %alt ]
  switch i32 %sel, label %def [
    i32 0, label %c0
    i32 1, label %c1
  ]
c0:
  %m0 = phi i32 [ %v, %fall ]
  ret i32 %m0
c1:
  ret i32 2
def:
  ret i32 3
}
!1 = !{!"0 <= sel <= 4", !"min_bytes:p:64"}
"#;
        let m = parse_module(src).expect("should parse switch/callbr/inttoptr/metadata");
        let f = &m.functions[0];
        assert_eq!(f.assumptions.params["sel"].max, Some(4));
        assert_eq!(f.assumptions.params["p"].min_bytes, Some(64));
        assert!(f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, Inst::IntToPtr { .. })));
        let c0 = f.blocks.iter().find(|b| b.name == "c0").expect("c0 block");
        assert!(matches!(&c0.insts[0], Inst::Phi { incoming, .. } if incoming.len() == 1));
    }

    #[test]
    fn selective_parse_skips_unrelated_and_preserves_callgraph() {
        let ir = r#"
define i32 @helper_leaf(i32 %k) {
entry:
  ret i32 %k
}
define i32 @target_entry(i32 %x) {
entry:
  %h = call i32 @helper_leaf(i32 %x)
  ret i32 %h
}
define i32 @caller_wrapper(i32 %z) {
entry:
  %ok = icmp ule i32 %z, 8
  br i1 %ok, label %do_c, label %bail
do_c:
  %r = call i32 @target_entry(i32 %z)
  ret i32 %r
bail:
  ret i32 0
}
define i32 @unrelated_broken(i32 %a) {
entry:
  %bogus = not_an_opcode i32 %a, %a
  ret i32 %bogus
}
"#;
        let targets = vec!["target_entry".to_string()];
        let m = parse_module_for_funcs(ir, Some(&targets)).expect("selective parse succeeds");
        let names: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"target_entry"));
        assert!(names.contains(&"helper_leaf"));
        assert!(names.contains(&"caller_wrapper"));
        assert!(
            !names.contains(&"unrelated_broken"),
            "unrelated function body must be pruned: {names:?}"
        );
    }
}
