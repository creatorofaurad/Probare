//! Hand-written lexer for Probare-core (spec section 2.2).

use probare_core::Span;

/// A lexical token kind in Probare-core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// Keyword `fn`
    Fn,
    /// Keyword `requires`
    Requires,
    /// Keyword `ensures`
    Ensures,
    /// Keyword `let`
    Let,
    /// Keyword `mut`
    Mut,
    /// Keyword `if`
    If,
    /// Keyword `else`
    Else,
    /// Keyword `while`
    While,
    /// Keyword `invariant`
    Invariant,
    /// Keyword `decreases`
    Decreases,
    /// Keyword `assert`
    Assert,
    /// Keyword `return`
    Return,
    /// Keyword `as`
    As,
    /// Keyword `in`
    In,

    /// Spec keyword `result`
    Result,
    /// Spec keyword `old`
    Old,
    /// Spec keyword `forall`
    Forall,
    /// Spec keyword `exists`
    Exists,

    /// Type `bool`
    BoolTy,
    /// Fixed-width integer type
    IntTy(probare_core::IntTy),

    /// Boolean literal
    BoolLit(bool),
    /// Integer literal
    IntLit(i128, Option<probare_core::IntTy>),

    /// Identifier
    Ident(String),

    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `,`
    Comma,
    /// `:`
    Colon,
    /// `;`
    Semi,
    /// `..`
    DotDot,
    /// `->`
    Arrow,
    /// `==>`
    FatArrow,

    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `&`
    Amp,
    /// `|`
    Pipe,
    /// `^`
    Caret,
    /// `~`
    Tilde,
    /// `!`
    Bang,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `=`
    Eq,
    /// `==`
    EqEq,
    /// `!=`
    BangEq,
    /// `<`
    Lt,
    /// `<=`
    LtEq,
    /// `>`
    Gt,
    /// `>=`
    GtEq,
    /// `&&`
    AmpAmp,
    /// `||`
    PipePipe,

    /// End of file
    Eof,
}

/// A token with its source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Token classification.
    pub kind: TokenKind,
    /// Byte span in source.
    pub span: Span,
}

/// Lexical error kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LexError {
    /// Invalid character sequence encountered.
    UnexpectedChar(char),
    /// Invalid integer literal (e.g. overflow or malformed hex).
    InvalidIntLiteral,
    /// Non-ASCII character encountered.
    NonAsciiChar,
}

/// Tokenizes a source string into tokens.
pub fn lex(source: &str) -> Result<Vec<Token>, (LexError, Span)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < len {
        let b = bytes[i];

        // Whitespace
        if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' {
            i += 1;
            continue;
        }

        // Line comment: //
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let start = i as u32;

        // Two-character punctuation / operators
        if i + 1 < len {
            let next = bytes[i + 1];
            let two_char = match (b, next) {
                (b'-', b'>') => Some(TokenKind::Arrow),
                (b'.', b'.') => Some(TokenKind::DotDot),
                (b'=', b'=') => {
                    if i + 2 < len && bytes[i + 2] == b'>' {
                        None // Handled as 3-char `==>`
                    } else {
                        Some(TokenKind::EqEq)
                    }
                }
                (b'!', b'=') => Some(TokenKind::BangEq),
                (b'<', b'=') => Some(TokenKind::LtEq),
                (b'>', b'=') => Some(TokenKind::GtEq),
                (b'<', b'<') => Some(TokenKind::Shl),
                (b'>', b'>') => Some(TokenKind::Shr),
                (b'&', b'&') => Some(TokenKind::AmpAmp),
                (b'|', b'|') => Some(TokenKind::PipePipe),
                _ => None,
            };

            if let Some(kind) = two_char {
                tokens.push(Token {
                    kind,
                    span: Span::new(start, start + 2),
                });
                i += 2;
                continue;
            }

            // Three-character: ==>
            if b == b'=' && next == b'=' && i + 2 < len && bytes[i + 2] == b'>' {
                tokens.push(Token {
                    kind: TokenKind::FatArrow,
                    span: Span::new(start, start + 3),
                });
                i += 3;
                continue;
            }
        }

        // Single-character punctuation / operators
        let single = match b {
            b'(' => Some(TokenKind::LParen),
            b')' => Some(TokenKind::RParen),
            b'[' => Some(TokenKind::LBracket),
            b']' => Some(TokenKind::RBracket),
            b'{' => Some(TokenKind::LBrace),
            b'}' => Some(TokenKind::RBrace),
            b',' => Some(TokenKind::Comma),
            b':' => Some(TokenKind::Colon),
            b';' => Some(TokenKind::Semi),
            b'+' => Some(TokenKind::Plus),
            b'-' => Some(TokenKind::Minus),
            b'*' => Some(TokenKind::Star),
            b'/' => Some(TokenKind::Slash),
            b'%' => Some(TokenKind::Percent),
            b'&' => Some(TokenKind::Amp),
            b'|' => Some(TokenKind::Pipe),
            b'^' => Some(TokenKind::Caret),
            b'~' => Some(TokenKind::Tilde),
            b'!' => Some(TokenKind::Bang),
            b'=' => Some(TokenKind::Eq),
            b'<' => Some(TokenKind::Lt),
            b'>' => Some(TokenKind::Gt),
            _ => None,
        };

        if let Some(kind) = single {
            tokens.push(Token {
                kind,
                span: Span::new(start, start + 1),
            });
            i += 1;
            continue;
        }

        // Number literals: decimal or 0x hex
        if b.is_ascii_digit() {
            let num_start = i;
            let mut val: i128 = 0;

            if b == b'0' && i + 1 < len && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                i += 2;
                let hex_start = i;
                while i < len && bytes[i].is_ascii_hexdigit() {
                    let digit = match bytes[i] {
                        b'0'..=b'9' => (bytes[i] - b'0') as i128,
                        b'a'..=b'f' => (bytes[i] - b'a' + 10) as i128,
                        b'A'..=b'F' => (bytes[i] - b'A' + 10) as i128,
                        _ => 0,
                    };
                    val = match val.checked_mul(16).and_then(|v| v.checked_add(digit)) {
                        Some(v) => v,
                        None => {
                            return Err((
                                LexError::InvalidIntLiteral,
                                Span::new(start, i as u32 + 1),
                            ))
                        }
                    };
                    i += 1;
                }
                if i == hex_start {
                    return Err((LexError::InvalidIntLiteral, Span::new(start, i as u32)));
                }
            } else {
                while i < len && bytes[i].is_ascii_digit() {
                    let digit = (bytes[i] - b'0') as i128;
                    val = match val.checked_mul(10).and_then(|v| v.checked_add(digit)) {
                        Some(v) => v,
                        None => {
                            return Err((
                                LexError::InvalidIntLiteral,
                                Span::new(start, i as u32 + 1),
                            ))
                        }
                    };
                    i += 1;
                }
            }

            // Check optional suffix: u8, u16, u32, u64, i8, i16, i32, i64
            let suffix_start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }

            let suffix_str = &source[suffix_start..i];
            let suffix_ty = if suffix_str.is_empty() {
                None
            } else {
                match suffix_str {
                    "u8" => Some(probare_core::IntTy::U8),
                    "u16" => Some(probare_core::IntTy::U16),
                    "u32" => Some(probare_core::IntTy::U32),
                    "u64" => Some(probare_core::IntTy::U64),
                    "i8" => Some(probare_core::IntTy::I8),
                    "i16" => Some(probare_core::IntTy::I16),
                    "i32" => Some(probare_core::IntTy::I32),
                    "i64" => Some(probare_core::IntTy::I64),
                    _ => {
                        return Err((
                            LexError::InvalidIntLiteral,
                            Span::new(num_start as u32, i as u32),
                        ))
                    }
                }
            };

            tokens.push(Token {
                kind: TokenKind::IntLit(val, suffix_ty),
                span: Span::new(start, i as u32),
            });
            continue;
        }

        // Identifiers and keywords: [A-Za-z_][A-Za-z0-9_]*
        if b.is_ascii_alphabetic() || b == b'_' {
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &source[start as usize..i];
            let kind = match word {
                "fn" => TokenKind::Fn,
                "requires" => TokenKind::Requires,
                "ensures" => TokenKind::Ensures,
                "let" => TokenKind::Let,
                "mut" => TokenKind::Mut,
                "if" => TokenKind::If,
                "else" => TokenKind::Else,
                "while" => TokenKind::While,
                "invariant" => TokenKind::Invariant,
                "decreases" => TokenKind::Decreases,
                "assert" => TokenKind::Assert,
                "return" => TokenKind::Return,
                "as" => TokenKind::As,
                "in" => TokenKind::In,
                "result" => TokenKind::Result,
                "old" => TokenKind::Old,
                "forall" => TokenKind::Forall,
                "exists" => TokenKind::Exists,
                "true" => TokenKind::BoolLit(true),
                "false" => TokenKind::BoolLit(false),
                "bool" => TokenKind::BoolTy,
                "u8" => TokenKind::IntTy(probare_core::IntTy::U8),
                "u16" => TokenKind::IntTy(probare_core::IntTy::U16),
                "u32" => TokenKind::IntTy(probare_core::IntTy::U32),
                "u64" => TokenKind::IntTy(probare_core::IntTy::U64),
                "i8" => TokenKind::IntTy(probare_core::IntTy::I8),
                "i16" => TokenKind::IntTy(probare_core::IntTy::I16),
                "i32" => TokenKind::IntTy(probare_core::IntTy::I32),
                "i64" => TokenKind::IntTy(probare_core::IntTy::I64),
                _ => TokenKind::Ident(word.to_string()),
            };

            tokens.push(Token {
                kind,
                span: Span::new(start, i as u32),
            });
            continue;
        }

        // Invalid or non-ascii character
        let ch = source[i..].chars().next().unwrap_or('?');
        let char_len = ch.len_utf8() as u32;
        let err = if b.is_ascii() {
            LexError::UnexpectedChar(ch)
        } else {
            LexError::NonAsciiChar
        };
        return Err((err, Span::new(start, start + char_len)));
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(len as u32, len as u32),
    });

    Ok(tokens)
}
