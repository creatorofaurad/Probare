//! SystemVerilog-2017 lexer. Numbers carry per-bit 4-state digits (`x`/`z` are data, not errors).

use std::fmt;

/// One 4-state bit (packed vectors expand hex/octal digits into 4/3-bit groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Nybble {
    Zero,
    One,
    X,
    Z,
}

/// Numeric base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Base {
    Dec,
    Bin,
    Oct,
    Hex,
}

/// A sized/based SV number: `8'shFA`, `'bz`, `32'd10`, `42`.
#[derive(Debug, Clone, PartialEq)]
pub struct SvNumber {
    /// Size prefix in bits (`None` = unsized).
    pub size: Option<u32>,
    /// Signedness (`s`/`S` present).
    pub signed: bool,
    /// Base (`None` = plain decimal).
    pub base: Option<Base>,
    /// 4-state bits, MSB first.
    pub digits: Vec<Nybble>,
    /// Numeric value when strictly 2-state and fits in `u64`.
    pub value: Option<u64>,
}

/// SV token kinds (IEEE 1800-2017 keywords via table; operators maximal-munch).
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum SvTokenKind {
    Ident(String),
    SysIdent(String),
    Kw(&'static str),
    Num(SvNumber),
    Str(String),
    Directive(String),
    // Operators / punctuation (SV-2017 set):
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Power,
    Eq,
    Ne,
    CaseEq,
    CaseNe,
    WildEq,
    WildNe,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
    LogNot,
    BitAnd,
    BitOr,
    BitXor,
    BitXnor,
    BitNot,
    Shl,
    Shr,
    Ashl,
    Ashr,
    Inc,
    Dec,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AndEq,
    OrEq,
    XorEq,
    ShlEq,
    ShrEq,
    AshlEq,
    AshrEq,
    Cond,
    Colon,
    Semi,
    Comma,
    Dot,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Hash,
    At,
    AtStar,
    Arrow,
    DoubleArrow,
    NonblockAssign,
    BlockAssign,
    Scope,
    Prime,
    SeqDelay,
    ConsecRep,
    GotoRep,
    NonConsecRep,
    OverlapImp,
    NonOverlapImp,
    Eof,
    Unknown(char),
}

/// Token with byte span.
#[derive(Debug, Clone, PartialEq)]
pub struct SvToken {
    /// Token kind.
    pub kind: SvTokenKind,
    /// Start byte offset.
    pub lo: u32,
    /// End byte offset.
    pub hi: u32,
}

/// Lex diagnostic.
#[derive(Debug, Clone, PartialEq)]
pub struct SvLexError {
    /// Human-readable reason.
    pub why: String,
    /// Byte offset.
    pub lo: u32,
}

/// IEEE 1800-2017 Annex B keyword table (248 keywords).
pub const KEYWORDS: &[&str] = &[
    "accept_on",
    "alias",
    "always",
    "always_comb",
    "always_ff",
    "always_latch",
    "and",
    "assert",
    "assign",
    "assume",
    "automatic",
    "before",
    "begin",
    "bind",
    "bins",
    "binsof",
    "bit",
    "break",
    "buf",
    "bufif0",
    "bufif1",
    "byte",
    "case",
    "casex",
    "casez",
    "cell",
    "chandle",
    "checker",
    "class",
    "clocking",
    "cmos",
    "config",
    "const",
    "constraint",
    "context",
    "continue",
    "cover",
    "covergroup",
    "coverpoint",
    "cross",
    "deassign",
    "default",
    "defparam",
    "design",
    "disable",
    "dist",
    "do",
    "edge",
    "else",
    "end",
    "endcase",
    "endchecker",
    "endclass",
    "endclocking",
    "endconfig",
    "endfunction",
    "endgenerate",
    "endgroup",
    "endinterface",
    "endmodule",
    "endpackage",
    "endprimitive",
    "endprogram",
    "endproperty",
    "endsequence",
    "endspecify",
    "endtable",
    "endtask",
    "enum",
    "event",
    "eventually",
    "expect",
    "export",
    "extends",
    "extern",
    "final",
    "first_match",
    "for",
    "force",
    "foreach",
    "forever",
    "fork",
    "forkjoin",
    "function",
    "generate",
    "genvar",
    "global",
    "highz0",
    "highz1",
    "if",
    "iff",
    "ifnone",
    "ignore_bins",
    "illegal_bins",
    "implements",
    "implies",
    "import",
    "incdir",
    "include",
    "initial",
    "inout",
    "input",
    "inside",
    "instance",
    "int",
    "integer",
    "interconnect",
    "interface",
    "intersect",
    "join",
    "join_any",
    "join_none",
    "large",
    "let",
    "liblist",
    "library",
    "local",
    "localparam",
    "logic",
    "longint",
    "macromodule",
    "matches",
    "medium",
    "modport",
    "module",
    "nand",
    "negedge",
    "nettype",
    "new",
    "nexttime",
    "nmos",
    "nor",
    "noshowcancelled",
    "not",
    "notif0",
    "notif1",
    "null",
    "or",
    "output",
    "package",
    "packed",
    "parameter",
    "pmos",
    "posedge",
    "primitive",
    "priority",
    "program",
    "property",
    "protected",
    "pull0",
    "pull1",
    "pulldown",
    "pullup",
    "pulsestyle_ondetect",
    "pulsestyle_onevent",
    "pure",
    "rand",
    "randc",
    "randcase",
    "randsequence",
    "rcmos",
    "real",
    "realtime",
    "ref",
    "reg",
    "reject_on",
    "release",
    "repeat",
    "restrict",
    "return",
    "rnmos",
    "rpmos",
    "rtran",
    "rtranif0",
    "rtranif1",
    "s_always",
    "s_eventually",
    "s_nexttime",
    "s_until",
    "s_until_with",
    "scalared",
    "sequence",
    "shortint",
    "shortreal",
    "showcancelled",
    "signed",
    "small",
    "soft",
    "solve",
    "specify",
    "specparam",
    "static",
    "string",
    "strong",
    "strong0",
    "strong1",
    "struct",
    "super",
    "supply0",
    "supply1",
    "sync_accept_on",
    "sync_reject_on",
    "table",
    "tagged",
    "task",
    "this",
    "throughout",
    "time",
    "timeprecision",
    "timeunit",
    "tran",
    "tranif0",
    "tranif1",
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "type",
    "typedef",
    "union",
    "unique",
    "unique0",
    "unsigned",
    "until",
    "until_with",
    "untyped",
    "use",
    "uwire",
    "var",
    "vectored",
    "virtual",
    "void",
    "wait",
    "wait_order",
    "wand",
    "weak",
    "weak0",
    "weak1",
    "while",
    "wildcard",
    "wire",
    "with",
    "within",
    "wor",
    "xnor",
    "xor",
];

/// Tokenize; total on arbitrary UTF-8 input, always ends with `Eof`, collects errors.
pub fn tokenize(src: &str) -> (Vec<SvToken>, Vec<SvLexError>) {
    let b = src.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::with_capacity(src.len() / 4 + 1);
    let mut errs = Vec::new();
    while i < b.len() {
        let lo = i as u32;
        match b[i] {
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                let mut closed = false;
                while i + 1 < b.len() {
                    if b[i] == b'*' && b[i + 1] == b'/' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    i = b.len();
                    errs.push(SvLexError {
                        why: "unterminated block comment".into(),
                        lo,
                    });
                }
            }
            b'\\' => {
                // Escaped SV identifier: `\` followed by printable chars until whitespace.
                let s = i + 1;
                i += 1;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                out.push(SvToken {
                    kind: SvTokenKind::Ident(src[s..i].into()),
                    lo,
                    hi: i as u32,
                });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$')
                {
                    i += 1;
                }
                let w = &src[s..i];
                let kind = if w.starts_with('$') {
                    SvTokenKind::SysIdent(w.into())
                } else if let Ok(idx) = KEYWORDS.binary_search(&w) {
                    SvTokenKind::Kw(KEYWORDS[idx])
                } else {
                    SvTokenKind::Ident(w.into())
                };
                out.push(SvToken {
                    kind,
                    lo,
                    hi: i as u32,
                });
            }
            b'0'..=b'9' => {
                let (n, ni) = lex_number(src, i, &mut errs);
                out.push(SvToken {
                    kind: SvTokenKind::Num(n),
                    lo,
                    hi: ni as u32,
                });
                i = ni;
            }
            b'\''
                if matches!(
                    b.get(i + 1),
                    Some(
                        b's' | b'S'
                            | b'b'
                            | b'B'
                            | b'o'
                            | b'O'
                            | b'd'
                            | b'D'
                            | b'h'
                            | b'H'
                            | b'0'
                            | b'1'
                            | b'x'
                            | b'X'
                            | b'z'
                            | b'Z'
                    )
                ) =>
            {
                let (n, ni) = lex_number(src, i, &mut errs);
                out.push(SvToken {
                    kind: SvTokenKind::Num(n),
                    lo,
                    hi: ni as u32,
                });
                i = ni;
            }
            b'"' => {
                let s = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                let content = src[s..i].to_string();
                if i < b.len() {
                    i += 1;
                } else {
                    errs.push(SvLexError {
                        why: "unterminated string".into(),
                        lo,
                    });
                }
                out.push(SvToken {
                    kind: SvTokenKind::Str(content),
                    lo,
                    hi: i as u32,
                });
            }
            b'`' => {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                // Consume remainder of line for preprocessor directives like `` `timescale `` / `` `define ``.
                let dir = &src[s..i];
                if matches!(
                    dir,
                    "`timescale" | "`default_nettype" | "`include" | "`define" | "`undef"
                ) {
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                }
                out.push(SvToken {
                    kind: SvTokenKind::Directive(src[s..i].into()),
                    lo,
                    hi: i as u32,
                });
            }
            _ => {
                let (k, ni) = lex_op(src, i);
                if ni == i {
                    let ch = src[i..].chars().next().unwrap_or('?');
                    let step = ch.len_utf8().max(1);
                    errs.push(SvLexError {
                        why: format!("unknown char '{ch}'"),
                        lo,
                    });
                    out.push(SvToken {
                        kind: SvTokenKind::Unknown(ch),
                        lo,
                        hi: (i + step) as u32,
                    });
                    i += step;
                } else {
                    out.push(SvToken {
                        kind: k,
                        lo,
                        hi: ni as u32,
                    });
                    i = ni;
                }
            }
        }
    }
    out.push(SvToken {
        kind: SvTokenKind::Eof,
        lo: i as u32,
        hi: i as u32,
    });
    (out, errs)
}

/// Sized/based number: `[size]'[s][base]digits` with full hex/octal/binary/decimal expansion to 4-state bits.
fn lex_number(src: &str, start: usize, errs: &mut Vec<SvLexError>) -> (SvNumber, usize) {
    let b = src.as_bytes();
    let mut i = start;
    let mut size_digits = String::new();
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
        if b[i] != b'_' {
            size_digits.push(b[i] as char);
        }
        i += 1;
    }
    // Check if followed by `'` (sized literal) or plain decimal literal.
    if i < b.len() && b[i] == b'\'' {
        let size = if size_digits.is_empty() {
            None
        } else {
            size_digits.parse::<u32>().ok()
        };
        i += 1; // consume '
        // Unsized fill literal: `'0`, `'1`, `'x`, `'z` (when no base specifier follows).
        if size.is_none()
            && matches!(b.get(i), Some(b'0' | b'1' | b'x' | b'X' | b'z' | b'Z'))
            && !matches!(b.get(i + 1), Some(c) if c.is_ascii_alphanumeric())
        {
            let nyb = match b[i] {
                b'0' => Nybble::Zero,
                b'1' => Nybble::One,
                b'x' | b'X' => Nybble::X,
                _ => Nybble::Z,
            };
            i += 1;
            let value = match nyb {
                Nybble::Zero => Some(0),
                Nybble::One => Some(1),
                _ => None,
            };
            return (
                SvNumber {
                    size: None,
                    signed: false,
                    base: Some(Base::Bin),
                    digits: vec![nyb],
                    value,
                },
                i,
            );
        }
        let mut signed = false;
        if i < b.len() && matches!(b[i], b's' | b'S') {
            signed = true;
            i += 1;
        }
        let base = match b.get(i) {
            Some(b'b' | b'B') => {
                i += 1;
                Base::Bin
            }
            Some(b'o' | b'O') => {
                i += 1;
                Base::Oct
            }
            Some(b'd' | b'D') => {
                i += 1;
                Base::Dec
            }
            Some(b'h' | b'H') => {
                i += 1;
                Base::Hex
            }
            _ => Base::Dec,
        };
        // Skip optional whitespace between base and digits (valid in SV).
        let ds = i;
        let mut digits = Vec::new();
        let mut numeric_acc: Option<u64> = Some(0);
        let mut dec_raw = String::new();
        while i < b.len() {
            let ch = b[i];
            if ch == b'_' {
                i += 1;
                continue;
            }
            match base {
                Base::Bin => match ch {
                    b'0' => {
                        digits.push(Nybble::Zero);
                        numeric_acc = numeric_acc.and_then(|v| v.checked_shl(1));
                    }
                    b'1' => {
                        digits.push(Nybble::One);
                        numeric_acc = numeric_acc.and_then(|v| v.checked_shl(1).map(|x| x | 1));
                    }
                    b'x' | b'X' => {
                        digits.push(Nybble::X);
                        numeric_acc = None;
                    }
                    b'z' | b'Z' | b'?' => {
                        digits.push(Nybble::Z);
                        numeric_acc = None;
                    }
                    _ => break,
                },
                Base::Oct => {
                    if (b'0'..=b'7').contains(&ch) {
                        let d = ch - b'0';
                        push_bits(&mut digits, d, 3);
                        numeric_acc =
                            numeric_acc.and_then(|v| v.checked_shl(3).map(|x| x | u64::from(d)));
                    } else if matches!(ch, b'x' | b'X') {
                        digits.extend([Nybble::X; 3]);
                        numeric_acc = None;
                    } else if matches!(ch, b'z' | b'Z' | b'?') {
                        digits.extend([Nybble::Z; 3]);
                        numeric_acc = None;
                    } else {
                        break;
                    }
                }
                Base::Hex => {
                    if let Some(d) = (ch as char).to_digit(16) {
                        push_bits(&mut digits, d as u8, 4);
                        numeric_acc =
                            numeric_acc.and_then(|v| v.checked_shl(4).map(|x| x | u64::from(d)));
                    } else if matches!(ch, b'x' | b'X') {
                        digits.extend([Nybble::X; 4]);
                        numeric_acc = None;
                    } else if matches!(ch, b'z' | b'Z' | b'?') {
                        digits.extend([Nybble::Z; 4]);
                        numeric_acc = None;
                    } else {
                        break;
                    }
                }
                Base::Dec => {
                    if ch.is_ascii_digit() {
                        dec_raw.push(ch as char);
                    } else if matches!(ch, b'x' | b'X') {
                        digits.push(Nybble::X);
                        numeric_acc = None;
                    } else if matches!(ch, b'z' | b'Z' | b'?') {
                        digits.push(Nybble::Z);
                        numeric_acc = None;
                    } else {
                        break;
                    }
                }
            }
            i += 1;
        }
        if base == Base::Dec && !dec_raw.is_empty() {
            if let Ok(v) = dec_raw.parse::<u64>() {
                numeric_acc = Some(v);
                let width = size.unwrap_or(32).min(64);
                for bit in (0..width).rev() {
                    digits.push(if (v >> bit) & 1 != 0 {
                        Nybble::One
                    } else {
                        Nybble::Zero
                    });
                }
            } else {
                numeric_acc = None;
            }
        }
        if i == ds {
            errs.push(SvLexError {
                why: "number with no digits".into(),
                lo: start as u32,
            });
        }
        (
            SvNumber {
                size,
                signed,
                base: Some(base),
                digits,
                value: numeric_acc,
            },
            i,
        )
    } else {
        // Plain unsized decimal integer.
        let val = size_digits.parse::<u64>().ok();
        let mut digits = Vec::new();
        if let Some(v) = val {
            if v == 0 {
                digits.push(Nybble::Zero);
            } else {
                let width = 64 - v.leading_zeros();
                for bit in (0..width).rev() {
                    digits.push(if (v >> bit) & 1 != 0 {
                        Nybble::One
                    } else {
                        Nybble::Zero
                    });
                }
            }
        }
        (
            SvNumber {
                size: None,
                signed: true,
                base: None,
                digits,
                value: val,
            },
            i,
        )
    }
}

fn push_bits(out: &mut Vec<Nybble>, d: u8, nbits: u8) {
    for bit in (0..nbits).rev() {
        out.push(if (d >> bit) & 1 != 0 {
            Nybble::One
        } else {
            Nybble::Zero
        });
    }
}

/// Maximal-munch operator table (longest first).
fn lex_op(src: &str, i: usize) -> (SvTokenKind, usize) {
    const OPS: &[(&str, SvTokenKind)] = &[
        ("<<<=", SvTokenKind::AshlEq),
        (">>>=", SvTokenKind::AshrEq),
        ("<<<", SvTokenKind::Ashl),
        (">>>", SvTokenKind::Ashr),
        ("<<=", SvTokenKind::ShlEq),
        (">>=", SvTokenKind::ShrEq),
        ("===", SvTokenKind::CaseEq),
        ("!==", SvTokenKind::CaseNe),
        ("==?", SvTokenKind::WildEq),
        ("!=?", SvTokenKind::WildNe),
        ("|->", SvTokenKind::OverlapImp),
        ("|=>", SvTokenKind::NonOverlapImp),
        ("[->", SvTokenKind::GotoRep),
        ("->>", SvTokenKind::DoubleArrow),
        ("##", SvTokenKind::SeqDelay),
        ("[*", SvTokenKind::ConsecRep),
        ("[=", SvTokenKind::NonConsecRep),
        ("<=", SvTokenKind::NonblockAssign),
        ("->", SvTokenKind::Arrow),
        ("&&", SvTokenKind::LogAnd),
        ("||", SvTokenKind::LogOr),
        ("==", SvTokenKind::Eq),
        ("!=", SvTokenKind::Ne),
        (">=", SvTokenKind::Ge),
        ("<<", SvTokenKind::Shl),
        (">>", SvTokenKind::Shr),
        ("++", SvTokenKind::Inc),
        ("--", SvTokenKind::Dec),
        ("+=", SvTokenKind::PlusEq),
        ("-=", SvTokenKind::MinusEq),
        ("*=", SvTokenKind::StarEq),
        ("/=", SvTokenKind::SlashEq),
        ("%=", SvTokenKind::PercentEq),
        ("&=", SvTokenKind::AndEq),
        ("|=", SvTokenKind::OrEq),
        ("^=", SvTokenKind::XorEq),
        ("~^", SvTokenKind::BitXnor),
        ("^~", SvTokenKind::BitXnor),
        ("**", SvTokenKind::Power),
        ("::", SvTokenKind::Scope),
        ("@*", SvTokenKind::AtStar),
        ("+", SvTokenKind::Plus),
        ("-", SvTokenKind::Minus),
        ("*", SvTokenKind::Star),
        ("/", SvTokenKind::Slash),
        ("%", SvTokenKind::Percent),
        ("=", SvTokenKind::BlockAssign),
        ("<", SvTokenKind::Lt),
        (">", SvTokenKind::Gt),
        ("!", SvTokenKind::LogNot),
        ("&", SvTokenKind::BitAnd),
        ("|", SvTokenKind::BitOr),
        ("^", SvTokenKind::BitXor),
        ("~", SvTokenKind::BitNot),
        ("?", SvTokenKind::Cond),
        (":", SvTokenKind::Colon),
        (";", SvTokenKind::Semi),
        (",", SvTokenKind::Comma),
        (".", SvTokenKind::Dot),
        ("(", SvTokenKind::LParen),
        (")", SvTokenKind::RParen),
        ("{", SvTokenKind::LBrace),
        ("}", SvTokenKind::RBrace),
        ("[", SvTokenKind::LBracket),
        ("]", SvTokenKind::RBracket),
        ("#", SvTokenKind::Hash),
        ("@", SvTokenKind::At),
        ("'", SvTokenKind::Prime),
    ];
    let rest = &src[i..];
    for (t, k) in OPS {
        if rest.starts_with(t) {
            return (k.clone(), i + t.len());
        }
    }
    (SvTokenKind::Unknown(rest.chars().next().unwrap_or('?')), i)
}

impl fmt::Display for SvLexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.why, self.lo)
    }
}
