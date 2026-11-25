//! Rust 2021 lexer. Hand-written state machine, maximal-munch operators,
//! byte-offset spans with line/col resolution, in-crate Unicode XID tables,
//! and total recover-on-error semantics.

use std::fmt;

/// A source position: 1-based line/col plus 0-based byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column (in chars, not bytes).
    pub col: u32,
    /// 0-based byte offset into the source.
    pub offset: u32,
}

/// Half-open byte span `[lo, hi)` with resolved start position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// Start byte offset (inclusive).
    pub lo: u32,
    /// End byte offset (exclusive).
    pub hi: u32,
    /// Resolved start line/col for diagnostics.
    pub start: Pos,
}

impl Span {
    /// Merge two spans into their hull (used by parser for composite nodes).
    pub fn to(self, other: Span) -> Span {
        let start = if self.lo <= other.lo {
            self.start
        } else {
            other.start
        };
        Span {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
            start,
        }
    }

    /// Construct a span from raw offsets; line/col filled by `Lexer::resolve`.
    pub fn raw(lo: u32, hi: u32) -> Span {
        Span {
            lo,
            hi,
            start: Pos {
                line: 0,
                col: 0,
                offset: lo,
            },
        }
    }
}

/// Every lex failure mode (recovery always produces a token; errors are collected).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LexErrorKind {
    /// Byte/char not valid in any token start position.
    UnknownCharacter(char),
    /// String/char/raw-string/comment opened and never closed before EOF.
    Unterminated(&'static str),
    /// `\u{...}` malformed, or `\xNN` > 0x7F, or unknown escape.
    InvalidEscape(String),
    /// Integer literal exceeds u128 (value saturates, flag set).
    IntOverflow,
    /// Suffix not in {i8..i128,isize,u8..u128,usize,f32,f64}.
    InvalidSuffix(String),
    /// More than 255 `#` in a raw string opener.
    TooManyHashes,
    /// Non-ASCII byte in a byte string / byte char.
    NonAsciiByte,
    /// `r#` not followed by a valid identifier (or followed by `crate`/`self`/`super`/`Self`).
    InvalidRawIdent,
    /// Float exponent with no digits, e.g. `1e`, or base prefix with no digits `0x`.
    InvalidFloat,
}

/// A lex diagnostic with span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    /// What went wrong.
    pub kind: LexErrorKind,
    /// Where it went wrong.
    pub span: Span,
}

/// All Rust 2021 keywords: 38 strict + 13 reserved + 2 weak (53 entries covering all 48+ standard keywords).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Kw {
    // Strict:
    As,
    Break,
    Const,
    Continue,
    Crate,
    Else,
    Enum,
    Extern,
    False,
    Fn,
    For,
    If,
    Impl,
    In,
    Let,
    Loop,
    Match,
    Mod,
    Move,
    Mut,
    Pub,
    Ref,
    Return,
    SelfLower,
    SelfUpper,
    Static,
    Struct,
    Super,
    Trait,
    True,
    Type,
    Unsafe,
    Use,
    Where,
    While,
    Async,
    Await,
    Dyn,
    // Reserved:
    Abstract,
    Become,
    Box,
    Do,
    Final,
    Macro,
    Override,
    Priv,
    Typeof,
    Unsized,
    Virtual,
    Yield,
    Try,
    // Weak (contextual):
    Union,
    MacroRules,
}

/// Integer literal suffixes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum IntSuffix {
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
}

/// Float literal suffixes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum FloatSuffix {
    F32,
    F64,
}

/// String flavor (byte-ness is carried by the token variant, not here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrKind {
    /// `"..."` with escapes.
    Normal,
    /// `r#"..."#` — payload is verbatim; hash count retained for round-trip.
    Raw(u8),
    /// `c"..."` (gated by feature `ext-c-string-literals`).
    C,
    /// `cr#"..."#` (gated).
    CRaw(u8),
}

/// Every Rust 2021 token kind.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum TokenKind {
    /// Unicode identifier validated against in-crate XID tables; `_` lexes as `Ident("_")`.
    Ident(String),
    /// `r#name` — payload excludes `r#`.
    RawIdent(String),
    /// `'a`, `'static` — payload excludes `'`.
    Lifetime(String),
    /// Any keyword from `Kw`.
    Kw(Kw),
    /// Integer: value (saturating), base in {2,8,10,16}, suffix, overflow flag.
    Int {
        value: u128,
        base: u8,
        suffix: Option<IntSuffix>,
        overflow: bool,
    },
    /// Float: raw text kept verbatim (no f64 rounding in trusted tier), suffix.
    Float {
        text: String,
        suffix: Option<FloatSuffix>,
    },
    /// `'c'` character literal (decoded).
    Char(char),
    /// `b'c'` byte literal.
    Byte(u8),
    /// `"..."`, `r#"..."#`, `c"..."` (decoded UTF-8 payload).
    Str { value: String, kind: StrKind },
    /// `b"..."`, `br#"..."#` (ASCII payload).
    ByteStr { value: Vec<u8>, kind: StrKind },
    /// `///`, `//!`, `/** */`, `/*! */` — retained; plain comments are trivia.
    DocComment { inner: bool, text: String },
    // Delimiters (6):
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    // Operators & punctuation (41+), maximal munch:
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Not,
    And,
    Or,
    AndAnd,
    OrOr,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    CaretEq,
    AndEq,
    OrEq,
    ShlEq,
    ShrEq,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    FatArrow,
    RArrow,
    At,
    Tilde,
    Dot,
    DotDot,
    DotDotDot,
    DotDotEq,
    Comma,
    Semi,
    Colon,
    PathSep,
    Dollar,
    Pound,
    Question,
    /// End of input (always the final token).
    Eof,
    /// Recovery token: one invalid char skipped; error recorded separately.
    Unknown(char),
}

/// A token with its span and verbatim source text (for round-tripping macros).
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token classification.
    pub kind: TokenKind,
    /// Source span.
    pub span: Span,
    /// Verbatim slice, needed by macro transcription and diagnostics.
    pub text: String,
}

/// In-crate UAX #31 XID_Start inclusive codepoint ranges (non-ASCII).
/// Zero external crates (`unicode-ident` is forbidden in the Trusted Core).
const XID_START_RANGES: &[(u32, u32)] = &[
    (0x00AA, 0x00AA),
    (0x00B5, 0x00B5),
    (0x00BA, 0x00BA),
    (0x00C0, 0x00D6),
    (0x00D8, 0x00F6),
    (0x00F8, 0x02C1),
    (0x02C6, 0x02D1),
    (0x02E0, 0x02E4),
    (0x02EC, 0x02EC),
    (0x02EE, 0x02EE),
    (0x0370, 0x0374),
    (0x0376, 0x0377),
    (0x037B, 0x037D),
    (0x037F, 0x037F),
    (0x0386, 0x0386),
    (0x0388, 0x038A),
    (0x038C, 0x038C),
    (0x038E, 0x03A1),
    (0x03A3, 0x03F5),
    (0x03F7, 0x0481),
    (0x048A, 0x052F),
    (0x0531, 0x0556),
    (0x0560, 0x0588),
    (0x05D0, 0x05EA),
    (0x0620, 0x064A),
    (0x066E, 0x066F),
    (0x0671, 0x06D3),
    (0x0904, 0x0939),
    (0x0958, 0x0961),
    (0x1E00, 0x1EFF),
    (0x1F00, 0x1FBC),
    (0x3041, 0x3096),
    (0x30A1, 0x30FA),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xAC00, 0xD7A3),
];

/// Additional UAX #31 XID_Continue inclusive ranges beyond XID_Start (marks, digits, connector punct).
const XID_CONTINUE_EXTRA: &[(u32, u32)] = &[
    (0x00B7, 0x00B7),
    (0x0300, 0x036F),
    (0x0387, 0x0387),
    (0x0483, 0x0487),
    (0x0591, 0x05BD),
    (0x064B, 0x065F),
    (0x0660, 0x0669),
    (0x0670, 0x0670),
    (0x0901, 0x0903),
    (0x093C, 0x094D),
    (0x0966, 0x096F),
    (0x1369, 0x1371),
    (0x19DA, 0x19DA),
    (0x203F, 0x2040),
    (0x3099, 0x309A),
    (0xFE33, 0xFE34),
    (0xFE4D, 0xFE4F),
    (0xFF10, 0xFF19),
    (0xFF3F, 0xFF3F),
];

fn in_ranges(cp: u32, ranges: &[(u32, u32)]) -> bool {
    ranges
        .binary_search_by(|&(lo, hi)| {
            if cp < lo {
                std::cmp::Ordering::Greater
            } else if cp > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// Checks whether a scalar value is a legal Rust identifier start (`XID_Start` or `_`).
pub fn is_xid_start(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic() || c == '_'
    } else {
        in_ranges(c as u32, XID_START_RANGES)
    }
}

/// Checks whether a scalar value is a legal Rust identifier continuation (`XID_Continue`).
pub fn is_xid_continue(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        let cp = c as u32;
        in_ranges(cp, XID_START_RANGES) || in_ranges(cp, XID_CONTINUE_EXTRA)
    }
}

/// Explicit sub-lexer states (the Start dispatch lives in `next_token`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LexState {
    InBlockComment { depth: u32 },
    Done,
}

/// The lexer: owns the cursor, line table, and diagnostic sink.
pub struct Lexer<'src> {
    src: &'src [u8],
    src_str: &'src str,
    pos: usize,
    line: u32,
    col: u32,
    /// Byte offsets of every line start, for O(log n) span resolution.
    line_starts: Vec<usize>,
    /// Collected diagnostics (recovery never aborts).
    pub errors: Vec<LexError>,
    shebang_checked: bool,
}

/// Tokenize a full source file. Always succeeds; inspect the error list.
pub fn tokenize(source: &str) -> (Vec<Token>, Vec<LexError>) {
    let mut lx = Lexer::new(source);
    let mut out = Vec::with_capacity(source.len() / 4 + 1);
    loop {
        let t = lx.next_token();
        let done = t.kind == TokenKind::Eof;
        out.push(t);
        if done {
            break;
        }
    }
    let errors = std::mem::take(&mut lx.errors);
    (out, errors)
}

impl<'src> Lexer<'src> {
    /// Construct a lexer at offset 0, line 1, col 1.
    pub fn new(source: &'src str) -> Lexer<'src> {
        let mut line_starts = vec![0usize];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Lexer {
            src: source.as_bytes(),
            src_str: source,
            pos: 0,
            line: 1,
            col: 1,
            line_starts,
            errors: Vec::new(),
            shebang_checked: false,
        }
    }

    /// Resolve a raw byte offset to a `Pos` in O(log lines) via binary search.
    pub fn resolve(&self, offset: u32) -> Pos {
        let off = (offset as usize).min(self.src.len());
        let line_idx = match self.line_starts.binary_search(&off) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let col = self.src_str[line_start..off].chars().count() as u32 + 1;
        Pos {
            line: line_idx as u32 + 1,
            col,
            offset: off as u32,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn peek2(&self) -> Option<u8> {
        self.src.get(self.pos + 1).copied()
    }
    fn peek3(&self) -> Option<u8> {
        self.src.get(self.pos + 2).copied()
    }
    fn at(&self, b: u8) -> bool {
        self.peek() == Some(b)
    }

    fn peek_char(&self) -> Option<char> {
        self.src_str[self.pos..].chars().next()
    }

    /// Advance one byte, maintaining line/col. Newline resets col.
    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if (b & 0xC0) != 0x80 {
            self.col += 1;
        }
        Some(b)
    }

    /// Advance one full UTF-8 character.
    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        let len = ch.len_utf8();
        self.pos += len;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn here(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
            offset: self.pos as u32,
        }
    }

    fn span_from(&self, start: Pos) -> Span {
        Span {
            lo: start.offset,
            hi: self.pos as u32,
            start,
        }
    }

    fn err(&mut self, kind: LexErrorKind, start: Pos) {
        self.errors.push(LexError {
            kind,
            span: self.span_from(start),
        });
    }

    fn mk(&self, kind: TokenKind, start: Pos) -> Token {
        let span = self.span_from(start);
        let text = self.src_str[span.lo as usize..span.hi as usize].to_string();
        Token { kind, span, text }
    }

    /// Main dispatch: one call = one token.
    pub fn next_token(&mut self) -> Token {
        self.skip_trivia();
        let start = self.here();
        let b = match self.peek() {
            None => return self.mk(TokenKind::Eof, start),
            Some(b) => b,
        };
        match b {
            // Prefixed literals & raw identifiers MUST precede general identifier dispatch.
            b'r' if matches!(self.peek2(), Some(b'"' | b'#')) => {
                self.lex_raw_start(start, false, false)
            }
            b'b' if matches!(self.peek2(), Some(b'"' | b'\''))
                || (self.peek2() == Some(b'r') && matches!(self.peek3(), Some(b'"' | b'#'))) =>
            {
                self.lex_byte_start(start)
            }
            b'c' if self.peek2() == Some(b'"')
                || (self.peek2() == Some(b'r') && matches!(self.peek3(), Some(b'"' | b'#'))) =>
            {
                self.lex_c_start(start)
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xFF => self.lex_ident_or_kw(start),
            b'0'..=b'9' => self.lex_number(start),
            b'"' => self.lex_string(start, false, false),
            b'\'' => self.lex_char_or_lifetime(start),
            b'(' => {
                self.bump();
                self.mk(TokenKind::LParen, start)
            }
            b')' => {
                self.bump();
                self.mk(TokenKind::RParen, start)
            }
            b'{' => {
                self.bump();
                self.mk(TokenKind::LBrace, start)
            }
            b'}' => {
                self.bump();
                self.mk(TokenKind::RBrace, start)
            }
            b'[' => {
                self.bump();
                self.mk(TokenKind::LBracket, start)
            }
            b']' => {
                self.bump();
                self.mk(TokenKind::RBracket, start)
            }
            _ => self.lex_operator(start),
        }
    }

    /// Whitespace + plain comments + shebang. Doc comments are NOT trivia.
    fn skip_trivia(&mut self) {
        if !self.shebang_checked {
            self.shebang_checked = true;
            if self.pos == 0 && self.src.starts_with(b"#!") && self.src.get(2) != Some(&b'[') {
                while let Some(b) = self.peek() {
                    if b == b'\n' {
                        break;
                    }
                    self.bump();
                }
            }
        }
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r' | b'\n') => {
                    self.bump();
                }
                Some(b'/') if self.peek2() == Some(b'/') => {
                    // `////` (4+) is a plain comment, `///` is outer doc, `//!` is inner doc.
                    let third = self.src.get(self.pos + 2).copied();
                    let fourth = self.src.get(self.pos + 3).copied();
                    if third == Some(b'/') && fourth != Some(b'/') {
                        return;
                    }
                    if third == Some(b'!') {
                        return;
                    }
                    while let Some(b) = self.peek() {
                        if b == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some(b'/') if self.peek2() == Some(b'*') => {
                    let third = self.src.get(self.pos + 2).copied();
                    let fourth = self.src.get(self.pos + 3).copied();
                    let is_empty_doc = third == Some(b'*') && fourth == Some(b'/');
                    let is_triple_star = third == Some(b'*') && fourth == Some(b'*');
                    if matches!(third, Some(b'*' | b'!')) && !is_empty_doc && !is_triple_star {
                        return;
                    }
                    self.skip_nested_block_comment("block comment");
                }
                _ => return,
            }
        }
    }

    /// `/* ... /* ... */ ... */` with a depth counter (`LexState::InBlockComment`).
    fn skip_nested_block_comment(&mut self, label: &'static str) {
        let start = self.here();
        self.bump();
        self.bump(); // consume /*
        let mut state = LexState::InBlockComment { depth: 1 };
        while let LexState::InBlockComment { depth } = state {
            match (self.peek(), self.peek2()) {
                (None, _) => {
                    self.err(LexErrorKind::Unterminated(label), start);
                    state = LexState::Done;
                }
                (Some(b'/'), Some(b'*')) => {
                    self.bump();
                    self.bump();
                    state = LexState::InBlockComment { depth: depth + 1 };
                }
                (Some(b'*'), Some(b'/')) => {
                    self.bump();
                    self.bump();
                    state = if depth == 1 {
                        LexState::Done
                    } else {
                        LexState::InBlockComment { depth: depth - 1 }
                    };
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Identifier or keyword, validated with in-crate Unicode XID tables.
    fn lex_ident_or_kw(&mut self, start: Pos) -> Token {
        let Some(first) = self.peek_char() else {
            return self.mk(TokenKind::Eof, start);
        };
        if !is_xid_start(first) {
            self.bump_char();
            self.err(LexErrorKind::UnknownCharacter(first), start);
            return self.mk(TokenKind::Unknown(first), start);
        }
        self.bump_char();
        while let Some(c) = self.peek_char() {
            if is_xid_continue(c) {
                self.bump_char();
            } else {
                break;
            }
        }
        let s = &self.src_str[start.offset as usize..self.pos];
        let kind = match keyword(s) {
            Some(k) => TokenKind::Kw(k),
            None => TokenKind::Ident(s.to_string()),
        };
        self.mk(kind, start)
    }

    /// `r"..."`, `r#"..."#`, `r#ident`. Dispatch on what follows `r`.
    fn lex_raw_start(&mut self, start: Pos, byte: bool, c_str: bool) -> Token {
        self.bump(); // r
        let mut hashes: u32 = 0;
        while self.at(b'#') {
            self.bump();
            hashes += 1;
        }
        if self.at(b'"') {
            if hashes > 255 {
                self.err(LexErrorKind::TooManyHashes, start);
                hashes = 255;
            }
            return self.lex_raw_string(start, hashes as u8, byte, c_str);
        }
        // r#ident — raw identifier; crate/self/super/Self and `_` are forbidden.
        if !byte && !c_str && hashes == 1 {
            if let Some(first) = self.peek_char() {
                if is_xid_start(first) {
                    let id_start = self.pos;
                    self.bump_char();
                    while let Some(c) = self.peek_char() {
                        if is_xid_continue(c) {
                            self.bump_char();
                        } else {
                            break;
                        }
                    }
                    let name = &self.src_str[id_start..self.pos];
                    if name == "_"
                        || matches!(
                            keyword(name),
                            Some(Kw::Crate | Kw::SelfLower | Kw::SelfUpper | Kw::Super)
                        )
                    {
                        self.err(LexErrorKind::InvalidRawIdent, start);
                        return self.mk(TokenKind::Unknown('#'), start);
                    }
                    return self.mk(TokenKind::RawIdent(name.to_string()), start);
                }
            }
        }
        self.err(LexErrorKind::InvalidRawIdent, start);
        self.mk(TokenKind::Unknown('r'), start)
    }

    /// Raw string body: close only on `"` + exactly `hashes` `#`.
    fn lex_raw_string(&mut self, start: Pos, hashes: u8, byte: bool, c_str: bool) -> Token {
        self.bump(); // opening quote
        let body_start = self.pos;
        let body_end: usize;
        loop {
            match self.peek() {
                None => {
                    self.err(LexErrorKind::Unterminated("raw string"), start);
                    body_end = self.pos;
                    break;
                }
                Some(b'"') => {
                    let close = self.pos;
                    self.bump();
                    let mut seen = 0u8;
                    while seen < hashes && self.at(b'#') {
                        self.bump();
                        seen += 1;
                    }
                    if seen == hashes {
                        body_end = close;
                        break;
                    }
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        let value = self.src_str[body_start..body_end].to_string();
        if byte && !value.is_ascii() {
            self.err(LexErrorKind::NonAsciiByte, start);
        }
        if c_str && value.contains('\0') {
            self.err(LexErrorKind::InvalidEscape("NUL in c-string".into()), start);
        }
        let kind = if byte {
            TokenKind::ByteStr {
                value: value.into_bytes(),
                kind: StrKind::Raw(hashes),
            }
        } else if c_str {
            TokenKind::Str {
                value,
                kind: StrKind::CRaw(hashes),
            }
        } else {
            TokenKind::Str {
                value,
                kind: StrKind::Raw(hashes),
            }
        };
        self.mk(kind, start)
    }

    /// Normal string with escapes and `\`-newline continuation.
    fn lex_string(&mut self, start: Pos, byte: bool, c_str: bool) -> Token {
        self.bump(); // opening quote
        let mut value = String::new();
        loop {
            match self.peek() {
                None => {
                    self.err(LexErrorKind::Unterminated("string"), start);
                    break;
                }
                Some(b'"') => {
                    self.bump();
                    break;
                }
                Some(b'\\') => {
                    self.bump();
                    if self.at(b'\n') || (self.at(b'\r') && self.peek2() == Some(b'\n')) {
                        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                            self.bump();
                        }
                        continue;
                    }
                    match self.lex_escape(start, byte) {
                        Ok(c) => value.push(c),
                        Err(()) => value.push('\u{FFFD}'),
                    }
                }
                Some(_) => {
                    if let Some(ch) = self.bump_char() {
                        if byte && !ch.is_ascii() {
                            self.err(LexErrorKind::NonAsciiByte, start);
                        }
                        value.push(ch);
                    }
                }
            }
        }
        if c_str && value.contains('\0') {
            self.err(LexErrorKind::InvalidEscape("NUL in c-string".into()), start);
        }
        let str_kind = if c_str { StrKind::C } else { StrKind::Normal };
        if byte {
            self.mk(
                TokenKind::ByteStr {
                    value: value.into_bytes(),
                    kind: str_kind,
                },
                start,
            )
        } else {
            self.mk(
                TokenKind::Str {
                    value,
                    kind: str_kind,
                },
                start,
            )
        }
    }

    /// Escape after `\`: n r t \\ 0 ' " xNN u{...}. Byte mode restricts `\u` and allows `\x80..\xFF`.
    fn lex_escape(&mut self, start: Pos, byte: bool) -> Result<char, ()> {
        let Some(e) = self.bump() else {
            self.err(LexErrorKind::InvalidEscape("unterminated escape".into()), start);
            return Err(());
        };
        let simple = match e {
            b'n' => Some('\n'),
            b'r' => Some('\r'),
            b't' => Some('\t'),
            b'\\' => Some('\\'),
            b'0' => Some('\0'),
            b'\'' => Some('\''),
            b'"' => Some('"'),
            _ => None,
        };
        if let Some(c) = simple {
            return Ok(c);
        }
        match e {
            b'x' => {
                let (Some(h1), Some(h2)) = (self.bump(), self.bump()) else {
                    self.err(LexErrorKind::InvalidEscape("\\xNN".into()), start);
                    return Err(());
                };
                let d1 = (h1 as char).to_digit(16);
                let d2 = (h2 as char).to_digit(16);
                let Some((d1, d2)) = d1.zip(d2) else {
                    self.err(LexErrorKind::InvalidEscape("\\xNN".into()), start);
                    return Err(());
                };
                let v = ((d1 << 4) | d2) as u8;
                if !byte && v > 0x7F {
                    self.err(
                        LexErrorKind::InvalidEscape("\\x > 7F in char/str".into()),
                        start,
                    );
                    return Err(());
                }
                Ok(v as char)
            }
            b'u' => {
                if byte {
                    self.err(
                        LexErrorKind::InvalidEscape("\\u not allowed in byte literal".into()),
                        start,
                    );
                    return Err(());
                }
                if !self.at(b'{') {
                    self.err(LexErrorKind::InvalidEscape("\\u without {".into()), start);
                    return Err(());
                }
                self.bump();
                let mut v: u32 = 0;
                let mut digits = 0u32;
                let mut closed = false;
                while let Some(b) = self.peek() {
                    if b == b'}' {
                        self.bump();
                        closed = true;
                        break;
                    }
                    if b == b'_' {
                        if digits == 0 {
                            self.err(
                                LexErrorKind::InvalidEscape("leading _ in \\u{...}".into()),
                                start,
                            );
                            return Err(());
                        }
                        self.bump();
                        continue;
                    }
                    let Some(d) = (b as char).to_digit(16) else {
                        self.err(LexErrorKind::InvalidEscape("\\u digit".into()), start);
                        return Err(());
                    };
                    v = v.wrapping_mul(16).wrapping_add(d);
                    digits += 1;
                    self.bump();
                    if digits > 6 {
                        self.err(LexErrorKind::InvalidEscape("\\u too long".into()), start);
                        return Err(());
                    }
                }
                if !closed {
                    self.err(
                        LexErrorKind::InvalidEscape("unclosed \\u{...}".into()),
                        start,
                    );
                    return Err(());
                }
                if digits == 0 {
                    self.err(LexErrorKind::InvalidEscape("empty \\u{}".into()), start);
                    return Err(());
                }
                if (0xD800..=0xDFFF).contains(&v) || v > 0x10_FFFF {
                    self.err(
                        LexErrorKind::InvalidEscape("\\u surrogate or out-of-range".into()),
                        start,
                    );
                    return Err(());
                }
                char::from_u32(v).ok_or_else(|| {
                    self.err(LexErrorKind::InvalidEscape("\\u scalar".into()), start);
                })
            }
            _ => {
                self.err(LexErrorKind::InvalidEscape(format!("\\{}", e as char)), start);
                Err(())
            }
        }
    }

    /// `'a'` char vs `'a` lifetime/label vs `'\n'`.
    fn lex_char_or_lifetime(&mut self, start: Pos) -> Token {
        self.bump(); // '
        if let Some(first) = self.peek_char() {
            if is_xid_start(first) {
                let id_start = self.pos;
                self.bump_char();
                while let Some(c) = self.peek_char() {
                    if is_xid_continue(c) {
                        self.bump_char();
                    } else {
                        break;
                    }
                }
                if !self.at(b'\'') {
                    let name = self.src_str[id_start..self.pos].to_string();
                    return self.mk(TokenKind::Lifetime(name), start);
                }
                let slice = &self.src_str[id_start..self.pos];
                let mut chars = slice.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    self.bump(); // closing '
                    return self.mk(TokenKind::Char(c), start);
                }
                self.bump(); // consume closing ' so recovery makes progress
                self.err(
                    LexErrorKind::Unterminated("char (multi-char lifetime-like)"),
                    start,
                );
                return self.mk(TokenKind::Unknown('\''), start);
            }
        }
        // Escape or single arbitrary char, must close with '.
        let c = if self.at(b'\\') {
            self.bump();
            self.lex_escape(start, false).unwrap_or('\u{FFFD}')
        } else if let Some(ch) = self.bump_char() {
            if ch == '\'' {
                self.err(LexErrorKind::Unterminated("empty char"), start);
                return self.mk(TokenKind::Unknown('\''), start);
            }
            ch
        } else {
            self.err(LexErrorKind::Unterminated("char"), start);
            return self.mk(TokenKind::Unknown('\''), start);
        };
        if self.at(b'\'') {
            self.bump();
            self.mk(TokenKind::Char(c), start)
        } else {
            self.err(LexErrorKind::Unterminated("char"), start);
            self.mk(TokenKind::Char(c), start)
        }
    }

    /// `b'...'`, `b"..."`, `br#"..."#`.
    fn lex_byte_start(&mut self, start: Pos) -> Token {
        self.bump(); // b
        match self.peek() {
            Some(b'\'') => {
                self.bump(); // opening '
                let val: u8 = if self.at(b'\\') {
                    self.bump();
                    match self.lex_escape(start, true) {
                        Ok(c) => c as u8,
                        Err(()) => b'?',
                    }
                } else if let Some(ch) = self.bump_char() {
                    if ch.is_ascii() && ch != '\'' {
                        ch as u8
                    } else if ch == '\'' {
                        self.err(LexErrorKind::Unterminated("empty byte literal"), start);
                        return self.mk(TokenKind::Unknown('b'), start);
                    } else {
                        self.err(LexErrorKind::NonAsciiByte, start);
                        b'?'
                    }
                } else {
                    self.err(LexErrorKind::Unterminated("byte literal"), start);
                    return self.mk(TokenKind::Unknown('b'), start);
                };
                if self.at(b'\'') {
                    self.bump();
                } else {
                    self.err(LexErrorKind::Unterminated("byte literal"), start);
                }
                self.mk(TokenKind::Byte(val), start)
            }
            Some(b'"') => self.lex_string(start, true, false),
            Some(b'r') => self.lex_raw_start(start, true, false),
            _ => self.mk(TokenKind::Unknown('b'), start),
        }
    }

    /// `c"..."` / `cr#"..."#` — feature-gated; parsed-but-flagged when disabled.
    fn lex_c_start(&mut self, start: Pos) -> Token {
        self.bump(); // c
        if !cfg!(feature = "ext-c-string-literals") {
            self.err(LexErrorKind::UnknownCharacter('c'), start);
        }
        match self.peek() {
            Some(b'"') => self.lex_string(start, false, true),
            Some(b'r') => self.lex_raw_start(start, false, true),
            _ => self.mk(TokenKind::Unknown('c'), start),
        }
    }

    /// Number: base prefixes, underscores, float tail, suffix.
    fn lex_number(&mut self, start: Pos) -> Token {
        let mut base: u8 = 10;
        if self.at(b'0') {
            match self.peek2() {
                Some(b'x') => {
                    self.bump();
                    self.bump();
                    base = 16;
                }
                Some(b'o') => {
                    self.bump();
                    self.bump();
                    base = 8;
                }
                Some(b'b') => {
                    self.bump();
                    self.bump();
                    base = 2;
                }
                _ => {}
            }
        }
        let mut value: u128 = 0;
        let mut overflow = false;
        let mut any_digit = false;
        while let Some(b) = self.peek() {
            if b == b'_' {
                self.bump();
                continue;
            }
            match (b as char).to_digit(u32::from(base)) {
                Some(d) => {
                    any_digit = true;
                    match value
                        .checked_mul(u128::from(base))
                        .and_then(|v| v.checked_add(u128::from(d)))
                    {
                        Some(v) => value = v,
                        None => {
                            overflow = true;
                            value = u128::MAX;
                        }
                    }
                    self.bump();
                }
                None => break,
            }
        }
        if !any_digit {
            self.err(LexErrorKind::InvalidFloat, start);
        }
        if overflow {
            self.err(LexErrorKind::IntOverflow, start);
        }
        let is_float_dot = base == 10
            && self.at(b'.')
            && self.peek2() != Some(b'.')
            && !matches!(self.peek2(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'));
        let is_exp = base == 10 && matches!(self.peek(), Some(b'e' | b'E'));
        let is_float_suffix = base == 10
            && (self.src_str[self.pos..].starts_with("f32")
                || self.src_str[self.pos..].starts_with("f64"))
            && !matches!(
                self.src_str.as_bytes().get(self.pos + 3),
                Some(b) if b.is_ascii_alphanumeric() || *b == b'_'
            );
        if is_float_dot || is_exp || is_float_suffix {
            return self.lex_float_tail(start);
        }
        let suffix = self.lex_int_suffix(start);
        self.mk(
            TokenKind::Int {
                value,
                base,
                suffix,
                overflow,
            },
            start,
        )
    }

    /// Float continuation after the integer part has been consumed.
    fn lex_float_tail(&mut self, start: Pos) -> Token {
        if self.at(b'.') {
            self.bump();
            while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.bump();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump();
            }
            let mut exp_digits = 0u32;
            while matches!(self.peek(), Some(b'0'..=b'9' | b'_')) {
                if self.peek() != Some(b'_') {
                    exp_digits += 1;
                }
                self.bump();
            }
            if exp_digits == 0 {
                self.err(LexErrorKind::InvalidFloat, start);
            }
        }
        let suffix = match self.peek() {
            Some(b'f') => {
                let save = (self.pos, self.line, self.col);
                self.bump();
                let mut n = String::from("f");
                while let Some(b) = self.peek() {
                    if b.is_ascii_alphanumeric() || b == b'_' {
                        n.push(b as char);
                        self.bump();
                    } else {
                        break;
                    }
                }
                match n.as_str() {
                    "f32" => Some(FloatSuffix::F32),
                    "f64" => Some(FloatSuffix::F64),
                    _ => {
                        self.pos = save.0;
                        self.line = save.1;
                        self.col = save.2;
                        None
                    }
                }
            }
            _ => None,
        };
        let text = self.src_str[start.offset as usize..self.pos].to_string();
        // SECURITY: raw text preserved — f64 parsing is deferred to typecheck/lower
        // so the trusted lexer never introduces rounding.
        self.mk(TokenKind::Float { text, suffix }, start)
    }

    /// Suffix scan: ident-chars immediately after digits; validated against table.
    fn lex_int_suffix(&mut self, start: Pos) -> Option<IntSuffix> {
        if !matches!(self.peek(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_')) {
            return None;
        }
        let s = self.pos;
        while matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric() || b == b'_') {
            self.bump();
        }
        let name = &self.src_str[s..self.pos];
        let suf = match name {
            "i8" => IntSuffix::I8,
            "i16" => IntSuffix::I16,
            "i32" => IntSuffix::I32,
            "i64" => IntSuffix::I64,
            "i128" => IntSuffix::I128,
            "isize" => IntSuffix::Isize,
            "u8" => IntSuffix::U8,
            "u16" => IntSuffix::U16,
            "u32" => IntSuffix::U32,
            "u64" => IntSuffix::U64,
            "u128" => IntSuffix::U128,
            "usize" => IntSuffix::Usize,
            _ => {
                self.err(LexErrorKind::InvalidSuffix(name.to_string()), start);
                return None;
            }
        };
        Some(suf)
    }

    /// Maximal-munch operator table, longest first. Doc comments checked first!
    fn lex_operator(&mut self, start: Pos) -> Token {
        let rest = &self.src_str[self.pos..];
        // Doc comments MUST be checked before the `/` operator.
        if rest.starts_with("///")
            || rest.starts_with("//!")
            || rest.starts_with("/**")
            || rest.starts_with("/*!")
        {
            return self.lex_doc_comment(start);
        }
        const OPS: &[(&str, TokenKind)] = &[
            ("<<=", TokenKind::ShlEq),
            (">>=", TokenKind::ShrEq),
            ("...", TokenKind::DotDotDot),
            ("..=", TokenKind::DotDotEq),
            ("::", TokenKind::PathSep),
            ("->", TokenKind::RArrow),
            ("=>", TokenKind::FatArrow),
            ("==", TokenKind::EqEq),
            ("!=", TokenKind::Ne),
            ("<=", TokenKind::Le),
            (">=", TokenKind::Ge),
            ("&&", TokenKind::AndAnd),
            ("||", TokenKind::OrOr),
            ("<<", TokenKind::Shl),
            (">>", TokenKind::Shr),
            ("+=", TokenKind::PlusEq),
            ("-=", TokenKind::MinusEq),
            ("*=", TokenKind::StarEq),
            ("/=", TokenKind::SlashEq),
            ("%=", TokenKind::PercentEq),
            ("^=", TokenKind::CaretEq),
            ("&=", TokenKind::AndEq),
            ("|=", TokenKind::OrEq),
            ("..", TokenKind::DotDot),
            ("+", TokenKind::Plus),
            ("-", TokenKind::Minus),
            ("*", TokenKind::Star),
            ("/", TokenKind::Slash),
            ("%", TokenKind::Percent),
            ("^", TokenKind::Caret),
            ("!", TokenKind::Not),
            ("&", TokenKind::And),
            ("|", TokenKind::Or),
            ("=", TokenKind::Eq),
            ("<", TokenKind::Lt),
            (">", TokenKind::Gt),
            ("@", TokenKind::At),
            ("~", TokenKind::Tilde),
            (".", TokenKind::Dot),
            (",", TokenKind::Comma),
            (";", TokenKind::Semi),
            (":", TokenKind::Colon),
            ("$", TokenKind::Dollar),
            ("#", TokenKind::Pound),
            ("?", TokenKind::Question),
        ];
        for (text, kind) in OPS {
            if rest.starts_with(text) {
                for _ in 0..text.len() {
                    self.bump();
                }
                return self.mk(kind.clone(), start);
            }
        }
        // Recovery: skip exactly one char, record, continue (never loop forever).
        let ch = self.bump_char().unwrap_or('\u{FFFD}');
        self.err(LexErrorKind::UnknownCharacter(ch), start);
        self.mk(TokenKind::Unknown(ch), start)
    }

    /// Doc comment capture: line docs to EOL; block docs with nesting.
    fn lex_doc_comment(&mut self, start: Pos) -> Token {
        let rest = &self.src_str[self.pos..];
        let inner = rest.starts_with("//!") || rest.starts_with("/*!");
        if rest.starts_with("//") {
            while let Some(b) = self.peek() {
                if b == b'\n' {
                    break;
                }
                self.bump();
            }
        } else {
            self.skip_nested_block_comment("doc comment");
        }
        let text = self.src_str[start.offset as usize..self.pos].to_string();
        self.mk(TokenKind::DocComment { inner, text }, start)
    }
}

/// Keyword table: all Rust 2021 keywords. Weak keywords are reinterpreted by the parser.
fn keyword(s: &str) -> Option<Kw> {
    Some(match s {
        "as" => Kw::As,
        "break" => Kw::Break,
        "const" => Kw::Const,
        "continue" => Kw::Continue,
        "crate" => Kw::Crate,
        "else" => Kw::Else,
        "enum" => Kw::Enum,
        "extern" => Kw::Extern,
        "false" => Kw::False,
        "fn" => Kw::Fn,
        "for" => Kw::For,
        "if" => Kw::If,
        "impl" => Kw::Impl,
        "in" => Kw::In,
        "let" => Kw::Let,
        "loop" => Kw::Loop,
        "match" => Kw::Match,
        "mod" => Kw::Mod,
        "move" => Kw::Move,
        "mut" => Kw::Mut,
        "pub" => Kw::Pub,
        "ref" => Kw::Ref,
        "return" => Kw::Return,
        "self" => Kw::SelfLower,
        "Self" => Kw::SelfUpper,
        "static" => Kw::Static,
        "struct" => Kw::Struct,
        "super" => Kw::Super,
        "trait" => Kw::Trait,
        "true" => Kw::True,
        "type" => Kw::Type,
        "unsafe" => Kw::Unsafe,
        "use" => Kw::Use,
        "where" => Kw::Where,
        "while" => Kw::While,
        "async" => Kw::Async,
        "await" => Kw::Await,
        "dyn" => Kw::Dyn,
        "abstract" => Kw::Abstract,
        "become" => Kw::Become,
        "box" => Kw::Box,
        "do" => Kw::Do,
        "final" => Kw::Final,
        "macro" => Kw::Macro,
        "override" => Kw::Override,
        "priv" => Kw::Priv,
        "typeof" => Kw::Typeof,
        "unsized" => Kw::Unsized,
        "virtual" => Kw::Virtual,
        "yield" => Kw::Yield,
        "try" => Kw::Try,
        "union" => Kw::Union,
        "macro_rules" => Kw::MacroRules,
        _ => return None,
    })
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} at {}:{}",
            self.kind, self.span.start.line, self.span.start.col
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_comments_and_raw() {
        let (t, e) = tokenize("/* a /* b */ c */ r##\"x\"#y\"##");
        assert!(e.is_empty());
        assert!(matches!(&t[0].kind, TokenKind::Str { value, .. } if value == "x\"#y"));
    }

    #[test]
    fn disambiguation_sequence() {
        let (t, e) = tokenize("1..2 1.foo() 1.5e-3f64 'a' 'a '\\n'");
        assert!(e.is_empty(), "{e:?}");
        assert!(matches!(t[0].kind, TokenKind::Int { value: 1, .. }));
        assert_eq!(t[1].kind, TokenKind::DotDot);
        assert!(matches!(t[2].kind, TokenKind::Int { value: 2, .. }));
        assert!(matches!(t[3].kind, TokenKind::Int { value: 1, .. }));
        assert_eq!(t[4].kind, TokenKind::Dot);
        assert_eq!(t[5].kind, TokenKind::Ident("foo".into()));
        assert_eq!(t[6].kind, TokenKind::LParen);
        assert_eq!(t[7].kind, TokenKind::RParen);
        assert!(matches!(
            &t[8].kind,
            TokenKind::Float {
                text,
                suffix: Some(FloatSuffix::F64)
            } if text == "1.5e-3f64"
        ));
        assert_eq!(t[9].kind, TokenKind::Char('a'));
        assert_eq!(t[10].kind, TokenKind::Lifetime("a".into()));
        assert_eq!(t[11].kind, TokenKind::Char('\n'));
    }
}
