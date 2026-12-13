//! ISO C11/C17 lexer with trigraphs, digraphs, line-splicing, and universal character names.

use std::fmt;

use crate::keywords::Keyword;

/// Source byte span and 1-based line/column position for a token or AST node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceSpan {
    /// Start byte offset in the preprocessed or raw buffer.
    pub start: usize,
    /// End byte offset (exclusive).
    pub end: usize,
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number.
    pub col: u32,
}

/// Integer literal suffix flags (`u`, `l`, `ll`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IntSuffix {
    /// Has `u` or `U` unsigned suffix.
    pub unsigned: bool,
    /// Count of `l`/`L` suffixes (`0`, `1` for `long`, `2` for `long long`).
    pub longs: u8,
}

/// Floating-point literal precision suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatSuffix {
    /// `f` or `F` (`float`, 32-bit IEEE-754).
    Float,
    /// Unsuffixed (`double`, 64-bit IEEE-754).
    Double,
    /// `l` or `L` (`long double`).
    LongDouble,
}

/// String/character literal encoding prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StrPrefix {
    /// Plain narrow string / char (`"..."`, `'a'`).
    None,
    /// Wide `L"..."` / `L'a'`.
    Wide,
    /// UTF-8 `u8"..."`.
    Utf8,
    /// UTF-16 `u"..."` / `u'a'`.
    Utf16,
    /// UTF-32 `U"..."` / `U'a'`.
    Utf32,
}

/// Punctuator and operator tokens in ISO C11/C17 (including digraph normalization).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Punct {
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[` (or `<:`)
    LBracket,
    /// `]` (or `:>`)
    RBracket,
    /// `{` (or `<%`)
    LBrace,
    /// `}` (or `%>`)
    RBrace,
    /// `;`
    Semi,
    /// `,`
    Comma,
    /// `.`
    Dot,
    /// `...`
    Ellipsis,
    /// `->`
    Arrow,
    /// `?`
    Question,
    /// `:`
    Colon,
    /// `+`
    Plus,
    /// `++`
    PlusPlus,
    /// `+=`
    PlusEq,
    /// `-`
    Minus,
    /// `--`
    MinusMinus,
    /// `-=`
    MinusEq,
    /// `*`
    Star,
    /// `*=`
    StarEq,
    /// `/`
    Slash,
    /// `/=`
    SlashEq,
    /// `%`
    Percent,
    /// `%=`
    PercentEq,
    /// `&`
    Amp,
    /// `&&`
    AmpAmp,
    /// `&=`
    AmpEq,
    /// `|`
    Pipe,
    /// `||`
    PipePipe,
    /// `|=`
    PipeEq,
    /// `^`
    Caret,
    /// `^=`
    CaretEq,
    /// `~`
    Tilde,
    /// `!`
    Bang,
    /// `!=`
    BangEq,
    /// `=`
    Eq,
    /// `==`
    EqEq,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `<<`
    Shl,
    /// `<<=`
    ShlEq,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `>>`
    Shr,
    /// `>>=`
    ShrEq,
    /// `#` (or `%:`)
    Hash,
    /// `##` (or `%:%:`)
    HashHash,
}

impl Punct {
    /// Returns the canonical ASCII source spelling of this punctuator.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::Semi => ";",
            Self::Comma => ",",
            Self::Dot => ".",
            Self::Ellipsis => "...",
            Self::Arrow => "->",
            Self::Question => "?",
            Self::Colon => ":",
            Self::Plus => "+",
            Self::PlusPlus => "++",
            Self::PlusEq => "+=",
            Self::Minus => "-",
            Self::MinusMinus => "--",
            Self::MinusEq => "-=",
            Self::Star => "*",
            Self::StarEq => "*=",
            Self::Slash => "/",
            Self::SlashEq => "/=",
            Self::Percent => "%",
            Self::PercentEq => "%=",
            Self::Amp => "&",
            Self::AmpAmp => "&&",
            Self::AmpEq => "&=",
            Self::Pipe => "|",
            Self::PipePipe => "||",
            Self::PipeEq => "|=",
            Self::Caret => "^",
            Self::CaretEq => "^=",
            Self::Tilde => "~",
            Self::Bang => "!",
            Self::BangEq => "!=",
            Self::Eq => "=",
            Self::EqEq => "==",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Shl => "<<",
            Self::ShlEq => "<<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Shr => ">>",
            Self::ShrEq => ">>=",
            Self::Hash => "#",
            Self::HashHash => "##",
        }
    }
}

/// Token payload produced by the C11/C17 lexer and preprocessor.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    /// Identifier (not yet promoted to keyword during preprocessing, or non-keyword after).
    Ident(String),
    /// Recognized C11/C17/GNU/kernel keyword.
    Keyword(Keyword),
    /// Integer literal (parsed value, radix, suffix, raw text).
    IntLit {
        /// Unsigned 128-bit magnitude.
        value: u128,
        /// Radix (`2`, `8`, `10`, `16`).
        radix: u8,
        /// Type suffix (`u`, `l`, `ll`).
        suffix: IntSuffix,
        /// Original raw source text.
        raw: String,
    },
    /// Floating-point literal.
    FloatLit {
        /// Parsed double-precision value.
        value: f64,
        /// Precision suffix.
        suffix: FloatSuffix,
        /// Original raw source text.
        raw: String,
    },
    /// Character literal.
    CharLit {
        /// Decoded scalar integer value.
        value: u32,
        /// Character prefix (`None`, `Wide`, `Utf16`, `Utf32`).
        prefix: StrPrefix,
        /// Raw source text.
        raw: String,
    },
    /// String literal (unescaped bytes + encoding prefix).
    StrLit {
        /// Decoded byte payload (without trailing NUL).
        bytes: Vec<u8>,
        /// Encoding prefix.
        prefix: StrPrefix,
    },
    /// Punctuator or operator.
    Punct(Punct),
    /// Preserved `#pragma ...` directive emitted by the preprocessor into the token stream.
    Pragma(String),
    /// End of translation unit.
    Eof,
}

/// A lexed token carrying exact span and preprocessor whitespace/line-start flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// Token variant and payload.
    pub kind: TokenKind,
    /// Exact source span.
    pub span: SourceSpan,
    /// Whether this token is the first non-whitespace token on its logical line.
    pub at_bol: bool,
    /// Whether horizontal whitespace preceded this token (critical for `#define f(x)` vs `#define f (x)`).
    pub has_space: bool,
}

impl Token {
    /// Renders this token back into canonical C text (used for `#` stringification and `##` pasting).
    pub fn to_pp_text(&self) -> String {
        match &self.kind {
            TokenKind::Ident(s) => s.clone(),
            TokenKind::Keyword(kw) => kw.as_str().to_string(),
            TokenKind::IntLit { raw, .. } | TokenKind::FloatLit { raw, .. } => raw.clone(),
            TokenKind::CharLit { raw, .. } => raw.clone(),
            TokenKind::StrLit { bytes, prefix } => {
                let pfx = match prefix {
                    StrPrefix::None => "",
                    StrPrefix::Wide => "L",
                    StrPrefix::Utf8 => "u8",
                    StrPrefix::Utf16 => "u",
                    StrPrefix::Utf32 => "U",
                };
                let mut s = String::from(pfx);
                s.push('"');
                for &b in bytes {
                    match b {
                        b'\\' => s.push_str("\\\\"),
                        b'"' => s.push_str("\\\""),
                        b'\n' => s.push_str("\\n"),
                        b'\r' => s.push_str("\\r"),
                        b'\t' => s.push_str("\\t"),
                        0x20..=0x7e => s.push(b as char),
                        other => s.push_str(&format!("\\x{other:02x}")),
                    }
                }
                s.push('"');
                s
            }
            TokenKind::Punct(p) => p.as_str().to_string(),
            TokenKind::Pragma(text) => format!("#pragma {text}"),
            TokenKind::Eof => String::new(),
        }
    }
}

/// Lexer error diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    /// Error description.
    pub message: String,
    /// Source location.
    pub span: SourceSpan,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "lex error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for LexError {}

/// Phase 1–2 of ISO C11 translation: translates trigraph sequences (`??=`, etc.) and splices
/// backslash-newline continuations (`\\\n` / `\\\r\n`).
pub fn translate_trigraphs_and_splice(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut trigraphed = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 2 < bytes.len() && bytes[i] == b'?' && bytes[i + 1] == b'?' {
            let mapped = match bytes[i + 2] {
                b'=' => Some(b'#'),
                b'/' => Some(b'\\'),
                b'\'' => Some(b'^'),
                b'(' => Some(b'['),
                b')' => Some(b']'),
                b'!' => Some(b'|'),
                b'<' => Some(b'{'),
                b'>' => Some(b'}'),
                b'-' => Some(b'~'),
                _ => None,
            };
            if let Some(ch) = mapped {
                trigraphed.push(ch);
                i += 3;
                continue;
            }
        }
        trigraphed.push(bytes[i]);
        i += 1;
    }

    // Splice backslash followed by `\n` or `\r\n`
    let mut out = Vec::with_capacity(trigraphed.len());
    let mut j = 0;
    while j < trigraphed.len() {
        if trigraphed[j] == b'\\' {
            if j + 1 < trigraphed.len() && trigraphed[j + 1] == b'\n' {
                j += 2;
                continue;
            }
            if j + 2 < trigraphed.len() && trigraphed[j + 1] == b'\r' && trigraphed[j + 2] == b'\n'
            {
                j += 3;
                continue;
            }
        }
        out.push(trigraphed[j]);
        j += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

/// Lexes C11/C17 source text into tokens.
///
/// When `promote_keywords` is `false`, identifiers stay `TokenKind::Ident` (for preprocessing).
/// When `promote_keywords` is `true`, all 121 keywords are promoted to `TokenKind::Keyword`.
pub fn lex_c(input: &str, promote_keywords: bool) -> Result<Vec<Token>, LexError> {
    let normalized = translate_trigraphs_and_splice(input);
    let bytes = normalized.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;
    let mut at_bol = true;
    let mut has_space = false;

    while i < bytes.len() {
        let b = bytes[i];

        // Horizontal whitespace
        if b == b' ' || b == b'\t' || b == 0x0b || b == 0x0c {
            i += 1;
            col += 1;
            has_space = true;
            continue;
        }

        // Newlines
        if b == b'\r' {
            i += 1;
            if i < bytes.len() && bytes[i] == b'\n' {
                i += 1;
            }
            line += 1;
            col = 1;
            at_bol = true;
            has_space = false;
            continue;
        }
        if b == b'\n' {
            i += 1;
            line += 1;
            col = 1;
            at_bol = true;
            has_space = false;
            continue;
        }

        // Line comment `//...`
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            col += 2;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
                col += 1;
            }
            has_space = true;
            continue;
        }

        // Block comment `/* ... */`
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start_span = SourceSpan {
                start: i,
                end: i + 2,
                line,
                col,
            };
            i += 2;
            col += 2;
            let mut closed = false;
            while i + 1 < bytes.len() {
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    col += 2;
                    closed = true;
                    break;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                i += 1;
            }
            if !closed {
                return Err(LexError {
                    message: "unterminated block comment".to_string(),
                    span: start_span,
                });
            }
            has_space = true;
            continue;
        }

        let start = i;
        let tok_line = line;
        let tok_col = col;

        // Prefixed string / char literals (`u8"..."`, `L"..."`, `u"..."`, `U"..."`, `L'...'`, etc.)
        if let Some((prefix, pfx_len, quote)) = match_literal_prefix(bytes, i) {
            i += pfx_len;
            col += pfx_len as u32;
            if quote == b'"' {
                let (lit_bytes, new_i, new_line, new_col) =
                    lex_string_body(bytes, i, line, col, start)?;
                i = new_i;
                line = new_line;
                col = new_col;
                tokens.push(Token {
                    kind: TokenKind::StrLit {
                        bytes: lit_bytes,
                        prefix,
                    },
                    span: SourceSpan {
                        start,
                        end: i,
                        line: tok_line,
                        col: tok_col,
                    },
                    at_bol,
                    has_space,
                });
            } else {
                let (val, raw, new_i, new_line, new_col) =
                    lex_char_body(bytes, i, line, col, start)?;
                i = new_i;
                line = new_line;
                col = new_col;
                tokens.push(Token {
                    kind: TokenKind::CharLit {
                        value: val,
                        prefix,
                        raw,
                    },
                    span: SourceSpan {
                        start,
                        end: i,
                        line: tok_line,
                        col: tok_col,
                    },
                    at_bol,
                    has_space,
                });
            }
            at_bol = false;
            has_space = false;
            continue;
        }

        // Plain string literal `"..."`
        if b == b'"' {
            let (lit_bytes, new_i, new_line, new_col) =
                lex_string_body(bytes, i, line, col, start)?;
            i = new_i;
            line = new_line;
            col = new_col;
            tokens.push(Token {
                kind: TokenKind::StrLit {
                    bytes: lit_bytes,
                    prefix: StrPrefix::None,
                },
                span: SourceSpan {
                    start,
                    end: i,
                    line: tok_line,
                    col: tok_col,
                },
                at_bol,
                has_space,
            });
            at_bol = false;
            has_space = false;
            continue;
        }

        // Plain char literal `'...'`
        if b == b'\'' {
            let (val, raw, new_i, new_line, new_col) = lex_char_body(bytes, i, line, col, start)?;
            i = new_i;
            line = new_line;
            col = new_col;
            tokens.push(Token {
                kind: TokenKind::CharLit {
                    value: val,
                    prefix: StrPrefix::None,
                    raw,
                },
                span: SourceSpan {
                    start,
                    end: i,
                    line: tok_line,
                    col: tok_col,
                },
                at_bol,
                has_space,
            });
            at_bol = false;
            has_space = false;
            continue;
        }

        // Numeric literal (`0..9` or `.0..9`)
        if b.is_ascii_digit() || (b == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let (kind, new_i) = lex_number(bytes, i, tok_line, tok_col)?;
            col += (new_i - i) as u32;
            i = new_i;
            tokens.push(Token {
                kind,
                span: SourceSpan {
                    start,
                    end: i,
                    line: tok_line,
                    col: tok_col,
                },
                at_bol,
                has_space,
            });
            at_bol = false;
            has_space = false;
            continue;
        }

        // Identifier / keyword / UCN-prefixed identifier
        if is_ident_start(bytes, i) {
            let (ident, new_i) = lex_identifier(bytes, i);
            col += (new_i - i) as u32;
            i = new_i;
            let kind = if promote_keywords {
                if let Some(kw) = Keyword::lookup(&ident) {
                    TokenKind::Keyword(kw)
                } else {
                    TokenKind::Ident(ident)
                }
            } else {
                TokenKind::Ident(ident)
            };
            tokens.push(Token {
                kind,
                span: SourceSpan {
                    start,
                    end: i,
                    line: tok_line,
                    col: tok_col,
                },
                at_bol,
                has_space,
            });
            at_bol = false;
            has_space = false;
            continue;
        }

        // Punctuators (including C99/C11 digraphs)
        if let Some((punct, len)) = lex_punct(bytes, i) {
            i += len;
            col += len as u32;
            tokens.push(Token {
                kind: TokenKind::Punct(punct),
                span: SourceSpan {
                    start,
                    end: i,
                    line: tok_line,
                    col: tok_col,
                },
                at_bol,
                has_space,
            });
            at_bol = false;
            has_space = false;
            continue;
        }

        return Err(LexError {
            message: format!("unexpected byte 0x{b:02x} ('{}')", b as char),
            span: SourceSpan {
                start,
                end: i + 1,
                line: tok_line,
                col: tok_col,
            },
        });
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: SourceSpan {
            start: bytes.len(),
            end: bytes.len(),
            line,
            col,
        },
        at_bol,
        has_space,
    });
    Ok(tokens)
}

/// Promotes `TokenKind::Ident` tokens that match any of the 121 keywords into `TokenKind::Keyword`.
pub fn promote_keywords_in_tokens(tokens: &mut [Token]) {
    for tok in tokens {
        if let TokenKind::Ident(ref name) = tok.kind {
            if let Some(kw) = Keyword::lookup(name) {
                tok.kind = TokenKind::Keyword(kw);
            }
        }
    }
}

fn match_literal_prefix(bytes: &[u8], i: usize) -> Option<(StrPrefix, usize, u8)> {
    if i + 2 < bytes.len()
        && bytes[i] == b'u'
        && bytes[i + 1] == b'8'
        && (bytes[i + 2] == b'"' || bytes[i + 2] == b'\'')
    {
        return Some((StrPrefix::Utf8, 2, bytes[i + 2]));
    }
    if i + 1 < bytes.len() && (bytes[i + 1] == b'"' || bytes[i + 1] == b'\'') {
        let pfx = match bytes[i] {
            b'L' => Some(StrPrefix::Wide),
            b'u' => Some(StrPrefix::Utf16),
            b'U' => Some(StrPrefix::Utf32),
            _ => None,
        };
        if let Some(p) = pfx {
            return Some((p, 1, bytes[i + 1]));
        }
    }
    None
}

fn is_ident_start(bytes: &[u8], i: usize) -> bool {
    let b = bytes[i];
    if b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80 {
        return true;
    }
    // Universal character name `\uXXXX` or `\UXXXXXXXX`
    b == b'\\' && i + 1 < bytes.len() && (bytes[i + 1] == b'u' || bytes[i + 1] == b'U')
}

fn lex_identifier(bytes: &[u8], start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
            out.push(b as char);
            i += 1;
        } else if b >= 0x80 {
            let rest = &bytes[i..];
            if let Ok(s) = std::str::from_utf8(rest) {
                if let Some(ch) = s.chars().next() {
                    out.push(ch);
                    i += ch.len_utf8();
                    continue;
                }
            }
            out.push('_');
            i += 1;
        } else if b == b'\\'
            && i + 1 < bytes.len()
            && (bytes[i + 1] == b'u' || bytes[i + 1] == b'U')
        {
            let hex_len = if bytes[i + 1] == b'u' { 4 } else { 8 };
            if i + 2 + hex_len <= bytes.len() {
                if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 2..i + 2 + hex_len]) {
                    if let Ok(cp) = u32::from_str_radix(hex_str, 16) {
                        if let Some(ch) = char::from_u32(cp) {
                            out.push(ch);
                            i += 2 + hex_len;
                            continue;
                        }
                    }
                }
            }
            break;
        } else {
            break;
        }
    }
    (out, i)
}

fn decode_escape(bytes: &[u8], i: usize) -> (u32, usize) {
    if i >= bytes.len() {
        return (b'\\' as u32, i);
    }
    match bytes[i] {
        b'a' => (0x07, i + 1),
        b'b' => (0x08, i + 1),
        b'f' => (0x0c, i + 1),
        b'n' => (b'\n' as u32, i + 1),
        b'r' => (b'\r' as u32, i + 1),
        b't' => (b'\t' as u32, i + 1),
        b'v' => (0x0b, i + 1),
        b'\\' => (b'\\' as u32, i + 1),
        b'\'' => (b'\'' as u32, i + 1),
        b'"' => (b'"' as u32, i + 1),
        b'?' => (b'?' as u32, i + 1),
        b'e' | b'E' => (0x1b, i + 1),
        b'x' => {
            let mut j = i + 1;
            let mut val = 0u32;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                let d = hex_digit(bytes[j]);
                val = val.wrapping_mul(16).wrapping_add(u32::from(d));
                j += 1;
            }
            (val & 0xff, j)
        }
        b'u' | b'U' => {
            let hex_len = if bytes[i] == b'u' { 4 } else { 8 };
            let mut j = i + 1;
            let mut val = 0u32;
            let mut count = 0;
            while j < bytes.len() && count < hex_len && bytes[j].is_ascii_hexdigit() {
                val = val
                    .wrapping_mul(16)
                    .wrapping_add(u32::from(hex_digit(bytes[j])));
                j += 1;
                count += 1;
            }
            (val, j)
        }
        b'0'..=b'7' => {
            let mut j = i;
            let mut val = 0u32;
            let mut count = 0;
            while j < bytes.len() && count < 3 && (b'0'..=b'7').contains(&bytes[j]) {
                val = val.wrapping_mul(8).wrapping_add(u32::from(bytes[j] - b'0'));
                j += 1;
                count += 1;
            }
            (val & 0xff, j)
        }
        other => (u32::from(other), i + 1),
    }
}

fn hex_digit(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

fn lex_string_body(
    bytes: &[u8],
    quote_pos: usize,
    mut line: u32,
    mut col: u32,
    start: usize,
) -> Result<(Vec<u8>, usize, u32, u32), LexError> {
    let mut out = Vec::new();
    let mut i = quote_pos + 1;
    col += 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            return Ok((out, i + 1, line, col + 1));
        }
        if b == b'\\' {
            let (cp, next_i) = decode_escape(bytes, i + 1);
            if cp <= 0xff {
                out.push(cp as u8);
            } else if let Some(ch) = char::from_u32(cp) {
                let mut enc = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
            }
            col += (next_i - i) as u32;
            i = next_i;
            continue;
        }
        if b == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
        out.push(b);
        i += 1;
    }
    Err(LexError {
        message: "unterminated string literal".to_string(),
        span: SourceSpan {
            start,
            end: i,
            line,
            col,
        },
    })
}

fn lex_char_body(
    bytes: &[u8],
    quote_pos: usize,
    line: u32,
    mut col: u32,
    start: usize,
) -> Result<(u32, String, usize, u32, u32), LexError> {
    let mut i = quote_pos + 1;
    col += 1;
    let mut value = 0u32;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            let raw = String::from_utf8_lossy(&bytes[start..=i]).into_owned();
            return Ok((value, raw, i + 1, line, col + 1));
        }
        if b == b'\\' {
            let (cp, next_i) = decode_escape(bytes, i + 1);
            value = value.wrapping_shl(8) | (cp & 0xff);
            col += (next_i - i) as u32;
            i = next_i;
            continue;
        }
        value = value.wrapping_shl(8) | u32::from(b);
        i += 1;
        col += 1;
    }
    Err(LexError {
        message: "unterminated character literal".to_string(),
        span: SourceSpan {
            start,
            end: i,
            line,
            col,
        },
    })
}

fn lex_number(
    bytes: &[u8],
    start: usize,
    line: u32,
    col: u32,
) -> Result<(TokenKind, usize), LexError> {
    let mut i = start;
    let mut is_float = false;
    let mut is_hex = false;

    if bytes[i] == b'0' && i + 1 < bytes.len() && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
        is_hex = true;
        i += 2;
        while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'\'') {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            is_float = true;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
        }
        if i < bytes.len() && (bytes[i] == b'p' || bytes[i] == b'P') {
            is_float = true;
            i += 1;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
    } else if bytes[i] == b'0'
        && i + 1 < bytes.len()
        && (bytes[i + 1] == b'b' || bytes[i + 1] == b'B')
    {
        i += 2;
        while i < bytes.len() && (bytes[i] == b'0' || bytes[i] == b'1' || bytes[i] == b'\'') {
            i += 1;
        }
    } else {
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'\'') {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            is_float = true;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            is_float = true;
            i += 1;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
    }

    let num_end = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }

    let raw = String::from_utf8_lossy(&bytes[start..i]).into_owned();
    let num_part = String::from_utf8_lossy(&bytes[start..num_end]).replace('\'', "");
    let sfx_part = String::from_utf8_lossy(&bytes[num_end..i]).to_ascii_lowercase();

    if is_float {
        let suffix = if sfx_part.contains('f') {
            FloatSuffix::Float
        } else if sfx_part.contains('l') {
            FloatSuffix::LongDouble
        } else {
            FloatSuffix::Double
        };
        let value = if is_hex {
            parse_hex_float(&num_part).unwrap_or(0.0)
        } else {
            num_part.parse::<f64>().unwrap_or(0.0)
        };
        return Ok((TokenKind::FloatLit { value, suffix, raw }, i));
    }

    let mut suffix = IntSuffix::default();
    for ch in sfx_part.bytes() {
        match ch {
            b'u' => suffix.unsigned = true,
            b'l' => suffix.longs = suffix.longs.saturating_add(1).min(2),
            _ => {}
        }
    }

    let (radix, digits) = if let Some(rest) = num_part
        .strip_prefix("0x")
        .or_else(|| num_part.strip_prefix("0X"))
    {
        (16u8, rest)
    } else if let Some(rest) = num_part
        .strip_prefix("0b")
        .or_else(|| num_part.strip_prefix("0B"))
    {
        (2u8, rest)
    } else if num_part.len() > 1 && num_part.starts_with('0') {
        (8u8, &num_part[1..])
    } else {
        (10u8, num_part.as_str())
    };

    let value = if digits.is_empty() {
        0u128
    } else {
        u128::from_str_radix(digits, u32::from(radix)).map_err(|_| LexError {
            message: format!("invalid integer literal `{raw}`"),
            span: SourceSpan {
                start,
                end: i,
                line,
                col,
            },
        })?
    };

    Ok((
        TokenKind::IntLit {
            value,
            radix,
            suffix,
            raw,
        },
        i,
    ))
}

fn parse_hex_float(s: &str) -> Option<f64> {
    let body = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    let (mant, exp_str) = match body.find(['p', 'P']) {
        Some(idx) => (&body[..idx], &body[idx + 1..]),
        None => (body, "0"),
    };
    let exp: i32 = exp_str.parse().ok()?;
    let (int_s, frac_s) = match mant.find('.') {
        Some(idx) => (&mant[..idx], &mant[idx + 1..]),
        None => (mant, ""),
    };
    let mut val = 0.0f64;
    for b in int_s.bytes() {
        val = val * 16.0 + f64::from(hex_digit(b));
    }
    let mut frac_scale = 1.0 / 16.0;
    for b in frac_s.bytes() {
        val += f64::from(hex_digit(b)) * frac_scale;
        frac_scale /= 16.0;
    }
    Some(val * 2.0f64.powi(exp))
}

fn lex_punct(bytes: &[u8], i: usize) -> Option<(Punct, usize)> {
    let rem = &bytes[i..];
    if rem.starts_with(b"%:%:") {
        return Some((Punct::HashHash, 4));
    }
    if rem.starts_with(b"...") {
        return Some((Punct::Ellipsis, 3));
    }
    if rem.starts_with(b"<<=") {
        return Some((Punct::ShlEq, 3));
    }
    if rem.starts_with(b">>=") {
        return Some((Punct::ShrEq, 3));
    }
    if rem.len() >= 2 {
        let two = [rem[0], rem[1]];
        let p2 = match &two {
            b"<:" => Some(Punct::LBracket),
            b":>" => Some(Punct::RBracket),
            b"<%" => Some(Punct::LBrace),
            b"%>" => Some(Punct::RBrace),
            b"%:" => Some(Punct::Hash),
            b"##" => Some(Punct::HashHash),
            b"->" => Some(Punct::Arrow),
            b"++" => Some(Punct::PlusPlus),
            b"--" => Some(Punct::MinusMinus),
            b"+=" => Some(Punct::PlusEq),
            b"-=" => Some(Punct::MinusEq),
            b"*=" => Some(Punct::StarEq),
            b"/=" => Some(Punct::SlashEq),
            b"%=" => Some(Punct::PercentEq),
            b"&=" => Some(Punct::AmpEq),
            b"|=" => Some(Punct::PipeEq),
            b"^=" => Some(Punct::CaretEq),
            b"&&" => Some(Punct::AmpAmp),
            b"||" => Some(Punct::PipePipe),
            b"==" => Some(Punct::EqEq),
            b"!=" => Some(Punct::BangEq),
            b"<=" => Some(Punct::Le),
            b">=" => Some(Punct::Ge),
            b"<<" => Some(Punct::Shl),
            b">>" => Some(Punct::Shr),
            _ => None,
        };
        if let Some(p) = p2 {
            return Some((p, 2));
        }
    }
    let p1 = match rem[0] {
        b'(' => Punct::LParen,
        b')' => Punct::RParen,
        b'[' => Punct::LBracket,
        b']' => Punct::RBracket,
        b'{' => Punct::LBrace,
        b'}' => Punct::RBrace,
        b';' => Punct::Semi,
        b',' => Punct::Comma,
        b'.' => Punct::Dot,
        b'?' => Punct::Question,
        b':' => Punct::Colon,
        b'+' => Punct::Plus,
        b'-' => Punct::Minus,
        b'*' => Punct::Star,
        b'/' => Punct::Slash,
        b'%' => Punct::Percent,
        b'&' => Punct::Amp,
        b'|' => Punct::Pipe,
        b'^' => Punct::Caret,
        b'~' => Punct::Tilde,
        b'!' => Punct::Bang,
        b'=' => Punct::Eq,
        b'<' => Punct::Lt,
        b'>' => Punct::Gt,
        b'#' => Punct::Hash,
        _ => return None,
    };
    Some((p1, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trigraphs_digraphs_and_line_splicing() {
        let src = "??=define X 1\nint a<:2:> = <% 1, \\\n 2 %>;\n";
        let toks = match lex_c(src, true) {
            Ok(t) => t,
            Err(e) => panic!("lex failed: {e}"),
        };
        assert!(matches!(toks[0].kind, TokenKind::Punct(Punct::Hash)));
        assert!(toks
            .iter()
            .any(|t| t.kind == TokenKind::Punct(Punct::LBracket)));
        assert!(toks
            .iter()
            .any(|t| t.kind == TokenKind::Punct(Punct::LBrace)));
    }
}
