//! Declarative macro engine. Token trees, matchers with fragment specifiers,
//! repetition (Kleene star/plus, optional), transcription with repetition
//! zipping, follow-set checking, builtin desugars, and proc-macro ABI types.

use crate::lexer::{tokenize, Kw, Span, StrKind, Token, TokenKind};
use crate::parser::{
    AssocItem, Block, Expr, ExprKind, Item, ItemKind, MacroInvocation, Parser, RustModule, Stmt,
    StmtKind,
};
use std::collections::HashMap;

/// Delimiter flavor for token trees and macro args.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Delim {
    Paren,
    Brace,
    Bracket,
}

/// A token tree: leaf token or delimited group.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenTree {
    /// Single token.
    Leaf(Token),
    /// Delimited group with its trees.
    Group {
        /// Delimiter kind.
        delim: Delim,
        /// Inner token trees.
        trees: Vec<TokenTree>,
        /// Group span.
        span: Span,
    },
}

/// Fragment specifiers (14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum FragmentSpec {
    Item,
    Block,
    Stmt,
    Pat,
    PatParam,
    Expr,
    Ty,
    Ident,
    Lifetime,
    Tt,
    Path,
    Meta,
    Vis,
    Literal,
}

/// Repetition quantifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum RepKind {
    ZeroOrMore,
    OneOrMore,
    ZeroOrOne,
}

/// One matcher element.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Matcher {
    /// Exact token match.
    Token(TokenKind),
    /// Delimited sub-matcher.
    Group { delim: Delim, body: Vec<Matcher> },
    /// `$name:frag`.
    MetaVar { name: String, frag: FragmentSpec },
    /// `$( body ) sep? quant`.
    Repetition {
        body: Vec<Matcher>,
        sep: Option<TokenKind>,
        kind: RepKind,
    },
}

/// One `matcher => transcriber ;` rule.
#[derive(Debug, Clone)]
pub struct MacroRule {
    /// LHS matcher sequence (inside the rule's delimiter).
    pub matcher: Vec<Matcher>,
    /// RHS token trees.
    pub transcriber: Vec<TokenTree>,
    /// Rule span.
    pub span: Span,
}

/// A `macro_rules!` definition.
#[derive(Debug, Clone)]
pub struct MacroRulesDef {
    /// Macro name (without `!`).
    pub name: String,
    /// Rules in order (first match wins).
    pub rules: Vec<MacroRule>,
    /// Definition span.
    pub span: Span,
}

/// A captured fragment during matching.
#[derive(Debug, Clone)]
pub enum Captured {
    /// Single tree or opaque parsed fragment.
    Single(Vec<TokenTree>),
    /// One repetition level: list of binding-sets.
    Rep(Vec<Bindings>),
}

/// Variable → capture map for one repetition scope.
pub type Bindings = HashMap<String, Captured>;

/// Every macro failure mode.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum MacroError {
    /// No rule matched the invocation.
    NoRuleMatched { name: String, span: Span },
    /// `$x:frag` followed by a token outside its follow set.
    FollowSetViolation {
        var: String,
        frag: FragmentSpec,
        next: TokenKind,
        span: Span,
    },
    /// Expansion depth exceeded 64.
    DepthExceeded { name: String, span: Span },
    /// Repetition variables with mismatched lengths in transcription.
    RepetitionLengthMismatch { vars: Vec<String>, span: Span },
    /// Unknown macro (not defined, not builtin).
    UnknownMacro { name: String, span: Span },
    /// Builtin requires host services (`include!`/`env!`) but host is Null.
    HostServiceUnavailable { name: String, span: Span },
    /// Proc macros cannot execute in the trusted tier.
    ProcMacroRequiresUntrustedHost { name: String, span: Span },
    /// Malformed `macro_rules!` body.
    MalformedDefinition { why: String, span: Span },
    /// Unsupported fragment.
    UnsupportedFragment { frag: FragmentSpec, span: Span },
}

/// Host services for IO-dependent builtins. Injected; never ambient.
pub trait MacroHost {
    /// Read a file for `include!`/`include_str!`/`include_bytes!`.
    fn read_file(&self, path: &str, span: Span) -> Result<Vec<u8>, MacroError>;
    /// Read an env var for `env!`/`option_env!`.
    fn env_var(&self, key: &str, span: Span) -> Result<Option<String>, MacroError>;
}

/// Pure default host: all IO refused (air-gapped determinism).
pub struct NullMacroHost;

impl MacroHost for NullMacroHost {
    fn read_file(&self, path: &str, span: Span) -> Result<Vec<u8>, MacroError> {
        Err(MacroError::HostServiceUnavailable {
            name: format!("include({path})"),
            span,
        })
    }
    fn env_var(&self, key: &str, span: Span) -> Result<Option<String>, MacroError> {
        Err(MacroError::HostServiceUnavailable {
            name: format!("env({key})"),
            span,
        })
    }
}

/// Builtin macros recognized by name (36 entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum BuiltinMacro {
    Format,
    FormatArgs,
    FormatArgsNl,
    Println,
    Print,
    Eprintln,
    Eprint,
    Write,
    Writeln,
    Panic,
    Assert,
    AssertEq,
    AssertNe,
    DebugAssert,
    DebugAssertEq,
    DebugAssertNe,
    Vec,
    BoxNew,
    LazyStatic,
    Include,
    IncludeStr,
    IncludeBytes,
    Env,
    OptionEnv,
    Stringify,
    Concat,
    Line,
    Column,
    File,
    ModulePath,
    Cfg,
    CompileError,
    Todo,
    Unimplemented,
    Unreachable,
    Matches,
}

/// What the expander does with a builtin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinAction {
    /// Desugar to core AST (`assert!`, `vec!`, `matches!`, ...).
    Desugar,
    /// Pure compile-time evaluation (`stringify!`, `concat!`, `line!`, ...).
    PureEval,
    /// Needs `MacroHost` (`include*`, `env*`).
    HostIo,
    /// Opaque call with a verification contract (`format!`, `println!`, `panic!`).
    OpaqueWithContract,
    /// Always an error at expansion (`compile_error!`, `todo!`, `unimplemented!`).
    Reject,
}

/// Proc-macro kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ProcMacroKind {
    Derive,
    Attribute,
    FunctionLike,
}

/// Proc-macro declaration (recorded, NEVER executed in-tier).
#[derive(Debug, Clone)]
pub struct ProcMacroDecl {
    /// Macro name.
    pub name: String,
    /// Kind.
    pub kind: ProcMacroKind,
    /// Defining crate (untrusted host will load it).
    pub crate_name: String,
    /// ABI version negotiated with the host.
    pub abi_version: u32,
    /// Declaration span.
    pub span: Span,
}

/// Proc-macro ABI interface types (host-side bridge only; refused in-tier).
#[derive(Debug, Clone)]
pub struct BridgeTokenStream {
    /// Serialized token trees (length-prefixed, deterministic encoding).
    pub bytes: Vec<u8>,
    /// Span table for hygiene round-trip.
    pub spans: Vec<Span>,
    /// ABI version tag.
    pub abi_version: u32,
}

/// Recognize a builtin by name (last path segment).
pub fn recognize_builtin(name: &str) -> Option<(BuiltinMacro, BuiltinAction)> {
    use BuiltinAction::*;
    use BuiltinMacro::*;
    Some(match name {
        "format" => (Format, OpaqueWithContract),
        "format_args" => (FormatArgs, OpaqueWithContract),
        "format_args_nl" => (FormatArgsNl, OpaqueWithContract),
        "println" => (Println, OpaqueWithContract),
        "print" => (Print, OpaqueWithContract),
        "eprintln" => (Eprintln, OpaqueWithContract),
        "eprint" => (Eprint, OpaqueWithContract),
        "write" => (Write, OpaqueWithContract),
        "writeln" => (Writeln, OpaqueWithContract),
        "panic" => (Panic, OpaqueWithContract),
        "assert" => (Assert, Desugar),
        "assert_eq" => (AssertEq, Desugar),
        "assert_ne" => (AssertNe, Desugar),
        "debug_assert" => (DebugAssert, Desugar),
        "debug_assert_eq" => (DebugAssertEq, Desugar),
        "debug_assert_ne" => (DebugAssertNe, Desugar),
        "vec" => (Vec, Desugar),
        "box_new" => (BoxNew, Desugar),
        "lazy_static" => (LazyStatic, OpaqueWithContract),
        "include" => (Include, HostIo),
        "include_str" => (IncludeStr, HostIo),
        "include_bytes" => (IncludeBytes, HostIo),
        "env" => (Env, HostIo),
        "option_env" => (OptionEnv, HostIo),
        "stringify" => (Stringify, PureEval),
        "concat" => (Concat, PureEval),
        "line" => (Line, PureEval),
        "column" => (Column, PureEval),
        "file" => (File, PureEval),
        "module_path" => (ModulePath, PureEval),
        "cfg" => (Cfg, PureEval),
        "compile_error" => (CompileError, Reject),
        "todo" => (Todo, Reject),
        "unimplemented" => (Unimplemented, Reject),
        "unreachable" => (Unreachable, OpaqueWithContract),
        "matches" => (Matches, Desugar),
        _ => return None,
    })
}

/// Follow-set token classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum FollowTok {
    FatArrow,
    Comma,
    Semi,
    Eq,
    If,
    In,
    Gt,
    As,
    Where,
    LBrace,
    LBracket,
    Any,
}

/// Follow sets per the Rust reference (normative table).
pub fn follow_set(frag: FragmentSpec) -> &'static [FollowTok] {
    use FragmentSpec::*;
    match frag {
        Expr | Ty => &[FollowTok::FatArrow, FollowTok::Comma, FollowTok::Semi],
        Pat | PatParam => &[
            FollowTok::FatArrow,
            FollowTok::Comma,
            FollowTok::Eq,
            FollowTok::If,
            FollowTok::In,
        ],
        Path | Vis => &[
            FollowTok::FatArrow,
            FollowTok::Comma,
            FollowTok::Eq,
            FollowTok::Gt,
            FollowTok::As,
            FollowTok::Where,
            FollowTok::LBrace,
            FollowTok::LBracket,
        ],
        Stmt | Item | Block | Meta | Ident | Lifetime | Tt | Literal => &[FollowTok::Any],
    }
}

/// Validate every `$var:frag` follower in a matcher sequence.
pub fn check_follow_sets(matcher: &[Matcher], span: Span) -> Result<(), MacroError> {
    for i in 0..matcher.len() {
        if let Matcher::MetaVar { name, frag } = &matcher[i] {
            let next_kind = match matcher.get(i + 1) {
                None => continue,
                Some(Matcher::Token(k)) => Some(k.clone()),
                Some(Matcher::Group { .. }) => None,
                Some(Matcher::MetaVar { .. }) => {
                    return Err(MacroError::FollowSetViolation {
                        var: name.clone(),
                        frag: *frag,
                        next: TokenKind::Dollar,
                        span,
                    });
                }
                Some(Matcher::Repetition { sep, .. }) => sep.clone(),
            };
            if let Some(k) = next_kind {
                let allowed = follow_set(*frag);
                let ok = allowed.contains(&FollowTok::Any)
                    || allowed.iter().any(|f| {
                        matches!(
                            (f, &k),
                            (FollowTok::FatArrow, TokenKind::FatArrow)
                                | (FollowTok::Comma, TokenKind::Comma)
                                | (FollowTok::Semi, TokenKind::Semi)
                                | (FollowTok::Eq, TokenKind::Eq)
                                | (FollowTok::Gt, TokenKind::Gt)
                                | (FollowTok::LBrace, TokenKind::LBrace)
                                | (FollowTok::LBracket, TokenKind::LBracket)
                                | (FollowTok::If, TokenKind::Kw(Kw::If))
                                | (FollowTok::In, TokenKind::Kw(Kw::In))
                                | (FollowTok::As, TokenKind::Kw(Kw::As))
                                | (FollowTok::Where, TokenKind::Kw(Kw::Where))
                        )
                    });
                if !ok {
                    return Err(MacroError::FollowSetViolation {
                        var: name.clone(),
                        frag: *frag,
                        next: k,
                        span,
                    });
                }
            }
        }
        match &matcher[i] {
            Matcher::Group { body, .. } | Matcher::Repetition { body, .. } => {
                check_follow_sets(body, span)?;
            }
            Matcher::Token(_) | Matcher::MetaVar { .. } => {}
        }
    }
    Ok(())
}

/// Capture token trees until `close` at depth 0 (used for attrs and macro args).
pub fn capture_delimited_until(p: &mut Parser, close: &TokenKind) -> Vec<TokenTree> {
    let mut out = Vec::new();
    let mut depth = 0u32;
    loop {
        let k = p.peek_public().clone();
        if &k == close && depth == 0 {
            break;
        }
        match k {
            TokenKind::Eof => break,
            TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => {
                depth += 1;
                out.push(TokenTree::Leaf(p.bump_public()));
            }
            TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => {
                depth = depth.saturating_sub(1);
                out.push(TokenTree::Leaf(p.bump_public()));
            }
            _ => out.push(TokenTree::Leaf(p.bump_public())),
        }
    }
    out
}

/// Capture a macro invocation's delimited argument body into proper trees.
#[allow(clippy::result_unit_err)]
pub fn capture_macro_args(p: &mut Parser) -> Result<(Delim, Vec<TokenTree>), ()> {
    let (open, close, delim) = match p.peek_public() {
        TokenKind::LParen => (TokenKind::LParen, TokenKind::RParen, Delim::Paren),
        TokenKind::LBrace => (TokenKind::LBrace, TokenKind::RBrace, Delim::Brace),
        TokenKind::LBracket => (TokenKind::LBracket, TokenKind::RBracket, Delim::Bracket),
        _ => return Err(()),
    };
    let _ = p.expect_public(&open);
    let trees = build_trees(p, &close);
    let _ = p.expect_public(&close);
    Ok((delim, trees))
}

/// Recursive tree builder: groups nest, leaves accumulate.
fn build_trees(p: &mut Parser, close: &TokenKind) -> Vec<TokenTree> {
    let mut out = Vec::new();
    loop {
        let k = p.peek_public().clone();
        if &k == close || k == TokenKind::Eof {
            break;
        }
        let (sub_close, delim) = match k {
            TokenKind::LParen => (TokenKind::RParen, Some(Delim::Paren)),
            TokenKind::LBrace => (TokenKind::RBrace, Some(Delim::Brace)),
            TokenKind::LBracket => (TokenKind::RBracket, Some(Delim::Bracket)),
            _ => (TokenKind::Eof, None),
        };
        match delim {
            Some(delim) => {
                let open_tok = p.bump_public();
                let body = build_trees(p, &sub_close);
                let close_tok = p.bump_public();
                out.push(TokenTree::Group {
                    delim,
                    trees: body,
                    span: open_tok.span.to(close_tok.span),
                });
            }
            None => out.push(TokenTree::Leaf(p.bump_public())),
        }
    }
    out
}

/// Parse the `{ (matcher) => {transcriber}; ... }` body of `macro_rules!`.
#[allow(clippy::result_unit_err)]
pub fn parse_rules_body(p: &mut Parser, name: String) -> Result<MacroRulesDef, ()> {
    let start = p.peek_span_public();
    let (_delim, trees) = capture_macro_args(p)?;
    let mut rules = Vec::new();
    let mut i = 0usize;
    while i < trees.len() {
        let matcher_group = match &trees[i] {
            TokenTree::Group { trees, .. } => trees.clone(),
            _ => return Err(()),
        };
        i += 1;
        match trees.get(i) {
            Some(TokenTree::Leaf(t)) if t.kind == TokenKind::FatArrow => i += 1,
            _ => return Err(()),
        }
        let transcriber = match trees.get(i) {
            Some(TokenTree::Group { trees, .. }) => trees.clone(),
            _ => return Err(()),
        };
        i += 1;
        if matches!(trees.get(i), Some(TokenTree::Leaf(t)) if t.kind == TokenKind::Semi) {
            i += 1;
        }
        let matcher = parse_matcher_seq(&matcher_group)?;
        check_follow_sets(&matcher, start).map_err(|_| ())?;
        rules.push(MacroRule {
            matcher,
            transcriber,
            span: start,
        });
    }
    Ok(MacroRulesDef {
        name,
        rules,
        span: start,
    })
}

/// Convert captured trees into a matcher sequence (`$x:frag`, `$(...)*`, ...).
fn parse_matcher_seq(trees: &[TokenTree]) -> Result<Vec<Matcher>, ()> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < trees.len() {
        match &trees[i] {
            TokenTree::Leaf(t) if t.kind == TokenKind::Dollar => {
                i += 1;
                match trees.get(i) {
                    Some(TokenTree::Group {
                        delim: Delim::Paren,
                        trees: body,
                        ..
                    }) => {
                        i += 1;
                        let sep = match trees.get(i) {
                            Some(TokenTree::Leaf(s))
                                if !matches!(
                                    s.kind,
                                    TokenKind::Star | TokenKind::Plus | TokenKind::Question
                                ) =>
                            {
                                i += 1;
                                Some(s.kind.clone())
                            }
                            _ => None,
                        };
                        let kind = match trees.get(i) {
                            Some(TokenTree::Leaf(q)) if q.kind == TokenKind::Star => {
                                RepKind::ZeroOrMore
                            }
                            Some(TokenTree::Leaf(q)) if q.kind == TokenKind::Plus => {
                                RepKind::OneOrMore
                            }
                            Some(TokenTree::Leaf(q)) if q.kind == TokenKind::Question => {
                                RepKind::ZeroOrOne
                            }
                            _ => return Err(()),
                        };
                        i += 1;
                        out.push(Matcher::Repetition {
                            body: parse_matcher_seq(body)?,
                            sep,
                            kind,
                        });
                    }
                    Some(TokenTree::Leaf(name_tok)) => {
                        let name = name_tok.text.clone();
                        i += 1;
                        match (trees.get(i), trees.get(i + 1)) {
                            (Some(TokenTree::Leaf(c)), Some(TokenTree::Leaf(f)))
                                if c.kind == TokenKind::Colon =>
                            {
                                let frag = match f.text.as_str() {
                                    "item" => FragmentSpec::Item,
                                    "block" => FragmentSpec::Block,
                                    "stmt" => FragmentSpec::Stmt,
                                    "pat" => FragmentSpec::Pat,
                                    "pat_param" => FragmentSpec::PatParam,
                                    "expr" => FragmentSpec::Expr,
                                    "ty" => FragmentSpec::Ty,
                                    "ident" => FragmentSpec::Ident,
                                    "lifetime" => FragmentSpec::Lifetime,
                                    "tt" => FragmentSpec::Tt,
                                    "path" => FragmentSpec::Path,
                                    "meta" => FragmentSpec::Meta,
                                    "vis" => FragmentSpec::Vis,
                                    "literal" => FragmentSpec::Literal,
                                    _ => return Err(()),
                                };
                                i += 2;
                                out.push(Matcher::MetaVar { name, frag });
                            }
                            _ => return Err(()),
                        }
                    }
                    _ => return Err(()),
                }
            }
            TokenTree::Group {
                delim, trees: body, ..
            } => {
                out.push(Matcher::Group {
                    delim: *delim,
                    body: parse_matcher_seq(body)?,
                });
                i += 1;
            }
            TokenTree::Leaf(t) => {
                out.push(Matcher::Token(t.kind.clone()));
                i += 1;
            }
        }
    }
    Ok(out)
}

/// Match one rule against invocation trees; produce bindings or `None`.
pub fn match_rule(matcher: &[Matcher], input: &[TokenTree]) -> Option<Bindings> {
    let mut bindings = Bindings::new();
    let mut cursor = 0usize;
    if !match_seq(matcher, input, &mut cursor, &mut bindings) {
        return None;
    }
    if cursor != input.len() {
        return None;
    }
    Some(bindings)
}

/// Sequence matcher with greedy repetition and parser-driven fragment capture.
fn match_seq(
    matcher: &[Matcher],
    input: &[TokenTree],
    cursor: &mut usize,
    binds: &mut Bindings,
) -> bool {
    let mut mi = 0usize;
    while mi < matcher.len() {
        match &matcher[mi] {
            Matcher::Token(k) => match input.get(*cursor) {
                Some(TokenTree::Leaf(t)) if &t.kind == k => {
                    *cursor += 1;
                }
                _ => return false,
            },
            Matcher::Group { delim, body } => match input.get(*cursor) {
                Some(TokenTree::Group {
                    delim: d, trees, ..
                }) if d == delim => {
                    let mut sub = 0usize;
                    if !match_seq(body, trees, &mut sub, binds) || sub != trees.len() {
                        return false;
                    }
                    *cursor += 1;
                }
                _ => return false,
            },
            Matcher::MetaVar { name, frag } => {
                let stop_tok = match matcher.get(mi + 1) {
                    Some(Matcher::Token(k)) => Some(k),
                    _ => None,
                };
                match capture_fragment(*frag, input, *cursor, stop_tok) {
                    Some((trees, consumed)) => {
                        binds.insert(name.clone(), Captured::Single(trees));
                        *cursor += consumed;
                    }
                    None => return false,
                }
            }
            Matcher::Repetition { body, sep, kind } => {
                let mut reps: Vec<Bindings> = Vec::new();
                loop {
                    let save = *cursor;
                    let mut one = Bindings::new();
                    if match_seq(body, input, cursor, &mut one) {
                        reps.push(one);
                        if let Some(sk) = sep {
                            if matches!(input.get(*cursor), Some(TokenTree::Leaf(t)) if &t.kind == sk)
                            {
                                *cursor += 1;
                            } else {
                                break;
                            }
                        }
                    } else {
                        *cursor = save;
                        break;
                    }
                }
                let ok = match kind {
                    RepKind::ZeroOrMore => true,
                    RepKind::OneOrMore => !reps.is_empty(),
                    RepKind::ZeroOrOne => reps.len() <= 1,
                };
                if !ok {
                    return false;
                }
                merge_repetitions(body, reps, binds);
            }
        }
        mi += 1;
    }
    true
}

/// Count flat tokens occupied by a single `TokenTree`.
fn tree_token_len(tt: &TokenTree) -> usize {
    match tt {
        TokenTree::Leaf(_) => 1,
        TokenTree::Group { trees, .. } => {
            2 + trees.iter().map(tree_token_len).sum::<usize>()
        }
    }
}

/// Fragment capture using the real Rust 2021 parser for non-trivial fragments.
fn capture_fragment(
    frag: FragmentSpec,
    input: &[TokenTree],
    at: usize,
    stop_tok: Option<&TokenKind>,
) -> Option<(Vec<TokenTree>, usize)> {
    match frag {
        FragmentSpec::Tt => input.get(at).map(|t| (vec![t.clone()], 1)),
        FragmentSpec::Ident => match input.get(at) {
            Some(TokenTree::Leaf(t))
                if matches!(t.kind, TokenKind::Ident(_) | TokenKind::RawIdent(_)) =>
            {
                Some((vec![input[at].clone()], 1))
            }
            _ => None,
        },
        FragmentSpec::Lifetime => match input.get(at) {
            Some(TokenTree::Leaf(t)) if matches!(t.kind, TokenKind::Lifetime(_)) => {
                Some((vec![input[at].clone()], 1))
            }
            _ => None,
        },
        FragmentSpec::Literal => match input.get(at) {
            Some(TokenTree::Leaf(t))
                if matches!(
                    t.kind,
                    TokenKind::Int { .. }
                        | TokenKind::Float { .. }
                        | TokenKind::Str { .. }
                        | TokenKind::ByteStr { .. }
                        | TokenKind::Char(_)
                        | TokenKind::Byte(_)
                        | TokenKind::Kw(Kw::True | Kw::False)
                ) =>
            {
                Some((vec![input[at].clone()], 1))
            }
            _ => None,
        },
        FragmentSpec::Block => match input.get(at) {
            Some(TokenTree::Group {
                delim: Delim::Brace,
                ..
            }) => Some((vec![input[at].clone()], 1)),
            _ => None,
        },
        FragmentSpec::Vis => {
            if at >= input.len() {
                return Some((Vec::new(), 0));
            }
            let flat = flatten(input[at..].to_vec());
            let mut p = Parser::new(flat);
            let _ = p.parse_vis_public();
            let consumed_toks = p.pos();
            if consumed_toks == 0 {
                return Some((Vec::new(), 0));
            }
            map_toks_to_trees(&input[at..], consumed_toks)
        }
        FragmentSpec::Expr
        | FragmentSpec::Ty
        | FragmentSpec::Pat
        | FragmentSpec::PatParam
        | FragmentSpec::Path
        | FragmentSpec::Stmt
        | FragmentSpec::Item
        | FragmentSpec::Meta => {
            if at >= input.len() {
                return None;
            }
            // Respect explicit next-token delimiter if present at top level.
            let slice_end = if let Some(sk) = stop_tok {
                input[at..]
                    .iter()
                    .position(|t| matches!(t, TokenTree::Leaf(tok) if &tok.kind == sk))
                    .map(|p| at + p)
                    .unwrap_or(input.len())
            } else {
                input.len()
            };
            if slice_end <= at {
                return None;
            }
            let slice = &input[at..slice_end];
            let flat = flatten(slice.to_vec());
            let mut p = Parser::new(flat);
            let ok = match frag {
                FragmentSpec::Expr => p.parse_expr_public().is_ok(),
                FragmentSpec::Ty => p.parse_ty().is_ok(),
                FragmentSpec::Pat | FragmentSpec::PatParam => p.parse_pat().is_ok(),
                FragmentSpec::Path | FragmentSpec::Meta => p.parse_path_public().is_ok(),
                FragmentSpec::Stmt => p.parse_stmt_public().is_ok(),
                FragmentSpec::Item => p.parse_item_public().is_some(),
                _ => false,
            };
            let consumed_toks = p.pos();
            if ok && consumed_toks > 0 && p.errors.is_empty() {
                if let Some(res) = map_toks_to_trees(slice, consumed_toks) {
                    return Some(res);
                }
            }
            // Fallback: single tree if parser hit an ambiguity in partial macro token stream.
            Some((vec![input[at].clone()], 1))
        }
    }
}

fn map_toks_to_trees(slice: &[TokenTree], consumed_toks: usize) -> Option<(Vec<TokenTree>, usize)> {
    let mut acc = 0usize;
    let mut count = 0usize;
    for tt in slice {
        let len = tree_token_len(tt);
        if acc + len > consumed_toks && count > 0 {
            break;
        }
        acc += len;
        count += 1;
        if acc >= consumed_toks {
            break;
        }
    }
    if count == 0 {
        None
    } else {
        Some((slice[..count].to_vec(), count))
    }
}

/// Project repetition binding-sets onto the variables of the body.
fn merge_repetitions(body: &[Matcher], reps: Vec<Bindings>, binds: &mut Bindings) {
    let mut vars: Vec<String> = Vec::new();
    collect_vars(body, &mut vars);
    for v in vars {
        let projected: Vec<Bindings> = reps
            .iter()
            .map(|r| {
                let mut one = Bindings::new();
                if let Some(c) = r.get(&v) {
                    one.insert(v.clone(), c.clone());
                }
                one
            })
            .collect();
        binds.insert(v, Captured::Rep(projected));
    }
}

/// Collect all metavar names in a matcher body.
fn collect_vars(m: &[Matcher], out: &mut Vec<String>) {
    for el in m {
        match el {
            Matcher::MetaVar { name, .. } => {
                if !out.contains(name) {
                    out.push(name.clone());
                }
            }
            Matcher::Group { body, .. } | Matcher::Repetition { body, .. } => {
                collect_vars(body, out);
            }
            Matcher::Token(_) => {}
        }
    }
}

/// Transcribe a rule RHS under bindings, expanding `$var` and `$(...)*`.
pub fn transcribe(
    tmpl: &[TokenTree],
    binds: &Bindings,
    span: Span,
) -> Result<Vec<TokenTree>, MacroError> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < tmpl.len() {
        match &tmpl[i] {
            TokenTree::Leaf(t) if t.kind == TokenKind::Dollar => {
                i += 1;
                match tmpl.get(i) {
                    Some(TokenTree::Leaf(v)) => {
                        match binds.get(&v.text) {
                            Some(Captured::Single(trees)) => {
                                out.extend(retag_spans(trees, span));
                            }
                            Some(Captured::Rep(_)) => {
                                return Err(MacroError::RepetitionLengthMismatch {
                                    vars: vec![v.text.clone()],
                                    span,
                                });
                            }
                            None => {
                                return Err(MacroError::NoRuleMatched {
                                    name: v.text.clone(),
                                    span,
                                });
                            }
                        }
                        i += 1;
                    }
                    Some(TokenTree::Group {
                        delim: Delim::Paren,
                        trees: body,
                        ..
                    }) => {
                        i += 1;
                        let sep = match tmpl.get(i) {
                            Some(TokenTree::Leaf(s))
                                if !matches!(
                                    s.kind,
                                    TokenKind::Star | TokenKind::Plus | TokenKind::Question
                                ) =>
                            {
                                i += 1;
                                Some(s.clone())
                            }
                            _ => None,
                        };
                        let _quant = tmpl.get(i).cloned();
                        i += 1;
                        let mut vars = Vec::new();
                        collect_vars_tt(body, &mut vars);
                        let lens: Vec<usize> = vars
                            .iter()
                            .filter_map(|v| match binds.get(v) {
                                Some(Captured::Rep(r)) => Some(r.len()),
                                _ => None,
                            })
                            .collect();
                        let n = lens.first().copied().unwrap_or(0);
                        if lens.iter().any(|l| *l != n) {
                            return Err(MacroError::RepetitionLengthMismatch { vars, span });
                        }
                        for k in 0..n {
                            let mut inner = binds.clone();
                            for v in &vars {
                                if let Some(Captured::Rep(r)) = binds.get(v) {
                                    for (ik, iv) in &r[k] {
                                        inner.insert(ik.clone(), iv.clone());
                                    }
                                }
                            }
                            out.extend(transcribe(body, &inner, span)?);
                            if k + 1 < n {
                                if let Some(s) = &sep {
                                    out.push(TokenTree::Leaf(s.clone()));
                                }
                            }
                        }
                    }
                    _ => {
                        return Err(MacroError::MalformedDefinition {
                            why: "dangling $".into(),
                            span,
                        });
                    }
                }
            }
            TokenTree::Group {
                delim,
                trees,
                span: gs,
            } => {
                out.push(TokenTree::Group {
                    delim: *delim,
                    trees: transcribe(trees, binds, *gs)?,
                    span: *gs,
                });
                i += 1;
            }
            TokenTree::Leaf(t) => {
                let mut cloned = t.clone();
                if cloned.span == Span::default() {
                    cloned.span = span;
                }
                out.push(TokenTree::Leaf(cloned));
                i += 1;
            }
        }
    }
    Ok(out)
}

/// Simplified def-site hygiene: preserve original span where non-default, else tag with rule span.
fn retag_spans(trees: &[TokenTree], rule_span: Span) -> Vec<TokenTree> {
    trees
        .iter()
        .map(|tt| match tt {
            TokenTree::Leaf(tok) => {
                let mut c = tok.clone();
                if c.span == Span::default() {
                    c.span = rule_span;
                }
                TokenTree::Leaf(c)
            }
            TokenTree::Group { delim, trees, span } => TokenTree::Group {
                delim: *delim,
                trees: retag_spans(trees, rule_span),
                span: if *span == Span::default() {
                    rule_span
                } else {
                    *span
                },
            },
        })
        .collect()
}

/// Collect metavar names appearing as `$name` in transcription trees.
fn collect_vars_tt(trees: &[TokenTree], out: &mut Vec<String>) {
    let mut i = 0;
    while i < trees.len() {
        match &trees[i] {
            TokenTree::Leaf(t) if t.kind == TokenKind::Dollar => {
                if let Some(TokenTree::Leaf(v)) = trees.get(i + 1) {
                    if !out.contains(&v.text) {
                        out.push(v.text.clone());
                    }
                    i += 1;
                } else if let Some(TokenTree::Group { trees: body, .. }) = trees.get(i + 1) {
                    collect_vars_tt(body, out);
                    i += 1;
                }
            }
            TokenTree::Group { trees: body, .. } => collect_vars_tt(body, out),
            TokenTree::Leaf(_) => {}
        }
        i += 1;
    }
}

/// Expand all macros in a module (item-position AND expression-position, textual scoping).
pub fn expand_module(module: RustModule, host: &dyn MacroHost) -> Result<RustModule, MacroError> {
    let mut registry: HashMap<String, MacroRulesDef> = HashMap::new();
    let items = expand_items(module.items, &mut registry, host, 0)?;
    Ok(RustModule {
        attrs: module.attrs,
        items,
        span: module.span,
    })
}

fn expand_items(
    items: Vec<Item>,
    registry: &mut HashMap<String, MacroRulesDef>,
    host: &dyn MacroHost,
    depth: u32,
) -> Result<Vec<Item>, MacroError> {
    let mut out_items = Vec::with_capacity(items.len());
    for mut item in items {
        match item.kind {
            ItemKind::MacroRules(def) => {
                registry.insert(def.name.clone(), def);
            }
            ItemKind::MacroCall(inv) => {
                let expanded = expand_invocation(&inv, registry, host, depth)?;
                out_items.push(Item {
                    id: item.id,
                    attrs: item.attrs,
                    kind: ItemKind::ExpandedTokens(flatten(expanded)),
                    span: item.span,
                });
            }
            ItemKind::Fn(mut f) => {
                if let Some(b) = f.body {
                    f.body = Some(expand_block(b, registry, host, depth)?);
                }
                item.kind = ItemKind::Fn(f);
                out_items.push(item);
            }
            ItemKind::Impl(mut imp) => {
                let mut new_assoc = Vec::with_capacity(imp.items.len());
                for assoc in imp.items {
                    match assoc {
                        AssocItem::Fn(mut f) => {
                            if let Some(b) = f.body {
                                f.body = Some(expand_block(b, registry, host, depth)?);
                            }
                            new_assoc.push(AssocItem::Fn(f));
                        }
                        other => new_assoc.push(other),
                    }
                }
                imp.items = new_assoc;
                item.kind = ItemKind::Impl(imp);
                out_items.push(item);
            }
            ItemKind::Mod {
                vis,
                name,
                body: Some(inner),
            } => {
                let macro_use = item
                    .attrs
                    .iter()
                    .any(|a| a.path.segments.last().map(|s| s.ident.as_str()) == Some("macro_use"));
                let mut child_reg = registry.clone();
                let expanded_inner = expand_items(inner, &mut child_reg, host, depth)?;
                if macro_use {
                    registry.extend(child_reg);
                }
                item.kind = ItemKind::Mod {
                    vis,
                    name,
                    body: Some(expanded_inner),
                };
                out_items.push(item);
            }
            other => {
                item.kind = other;
                out_items.push(item);
            }
        }
    }
    Ok(out_items)
}

fn expand_block(
    mut b: Block,
    registry: &mut HashMap<String, MacroRulesDef>,
    host: &dyn MacroHost,
    depth: u32,
) -> Result<Block, MacroError> {
    let mut new_stmts = Vec::with_capacity(b.stmts.len());
    for stmt in b.stmts {
        match stmt.kind {
            StmtKind::Item(Item {
                kind: ItemKind::MacroRules(def),
                ..
            }) => {
                registry.insert(def.name.clone(), def);
            }
            StmtKind::Let {
                pat,
                ty,
                init,
                else_blk,
            } => {
                let init = match init {
                    Some(e) => Some(expand_expr(e, registry, host, depth)?),
                    None => None,
                };
                let else_blk = match else_blk {
                    Some(eb) => Some(expand_block(eb, registry, host, depth)?),
                    None => None,
                };
                new_stmts.push(Stmt {
                    kind: StmtKind::Let {
                        pat,
                        ty,
                        init,
                        else_blk,
                    },
                    span: stmt.span,
                });
            }
            StmtKind::Expr(e, semi) => {
                let e = expand_expr(e, registry, host, depth)?;
                new_stmts.push(Stmt {
                    kind: StmtKind::Expr(e, semi),
                    span: stmt.span,
                });
            }
            other => new_stmts.push(Stmt {
                kind: other,
                span: stmt.span,
            }),
        }
    }
    b.stmts = new_stmts;
    if let Some(tail) = b.tail {
        b.tail = Some(Box::new(expand_expr(*tail, registry, host, depth)?));
    }
    Ok(b)
}

fn expand_expr(
    mut e: Expr,
    registry: &mut HashMap<String, MacroRulesDef>,
    host: &dyn MacroHost,
    depth: u32,
) -> Result<Expr, MacroError> {
    match e.kind {
        ExprKind::MacroCall(inv) => {
            let name = inv
                .path
                .segments
                .last()
                .map(|s| s.ident.as_str())
                .unwrap_or("");
            // Opaque-with-contract builtins stay as MacroCall so lower.rs attaches contracts.
            if !registry.contains_key(name)
                && matches!(
                    recognize_builtin(name),
                    Some((_, BuiltinAction::OpaqueWithContract))
                )
            {
                e.kind = ExprKind::MacroCall(inv);
                return Ok(e);
            }
            let trees = expand_invocation(&inv, registry, host, depth)?;
            let mut flat = flatten(trees);
            flat.push(Token {
                kind: TokenKind::Eof,
                span: inv.span,
                text: String::new(),
            });
            let mut p = Parser::new(flat);
            if let Ok(parsed) = p.parse_expr_public() {
                if p.errors.is_empty() {
                    return expand_expr(parsed, registry, host, depth + 1);
                }
            }
            e.kind = ExprKind::MacroCall(inv);
            Ok(e)
        }
        ExprKind::Block(b) => {
            e.kind = ExprKind::Block(expand_block(b, registry, host, depth)?);
            Ok(e)
        }
        ExprKind::UnsafeBlock(b) => {
            e.kind = ExprKind::UnsafeBlock(expand_block(b, registry, host, depth)?);
            Ok(e)
        }
        ExprKind::If {
            cond,
            then_blk,
            else_blk,
        } => {
            let cond = Box::new(expand_expr(*cond, registry, host, depth)?);
            let then_blk = expand_block(then_blk, registry, host, depth)?;
            let else_blk = match else_blk {
                Some(eb) => Some(Box::new(expand_expr(*eb, registry, host, depth)?)),
                None => None,
            };
            e.kind = ExprKind::If {
                cond,
                then_blk,
                else_blk,
            };
            Ok(e)
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let lhs = Box::new(expand_expr(*lhs, registry, host, depth)?);
            let rhs = Box::new(expand_expr(*rhs, registry, host, depth)?);
            e.kind = ExprKind::Binary { op, lhs, rhs };
            Ok(e)
        }
        ExprKind::Call { func, args } => {
            let func = Box::new(expand_expr(*func, registry, host, depth)?);
            let mut new_args = Vec::with_capacity(args.len());
            for a in args {
                new_args.push(expand_expr(a, registry, host, depth)?);
            }
            e.kind = ExprKind::Call {
                func,
                args: new_args,
            };
            Ok(e)
        }
        other => {
            e.kind = other;
            Ok(e)
        }
    }
}

/// Expand one invocation: user-defined first, then builtin table.
pub fn expand_invocation(
    inv: &MacroInvocation,
    registry: &HashMap<String, MacroRulesDef>,
    host: &dyn MacroHost,
    depth: u32,
) -> Result<Vec<TokenTree>, MacroError> {
    if depth >= 64 {
        return Err(MacroError::DepthExceeded {
            name: inv
                .path
                .segments
                .last()
                .map(|s| s.ident.clone())
                .unwrap_or_default(),
            span: inv.span,
        });
    }
    let name = inv
        .path
        .segments
        .last()
        .map(|s| s.ident.as_str())
        .unwrap_or("");
    if let Some(def) = registry.get(name) {
        for rule in &def.rules {
            if let Some(binds) = match_rule(&rule.matcher, &inv.tokens) {
                return transcribe(&rule.transcriber, &binds, inv.span);
            }
        }
        return Err(MacroError::NoRuleMatched {
            name: name.to_string(),
            span: inv.span,
        });
    }
    if let Some((builtin, action)) = recognize_builtin(name) {
        return expand_builtin(builtin, action, inv, host, depth);
    }
    // SECURITY: unknown derive/attribute/proc macros are refused in-tier.
    Err(MacroError::UnknownMacro {
        name: name.to_string(),
        span: inv.span,
    })
}

/// Helper: tokenize a synthesized Rust source snippet into `Vec<TokenTree>`.
fn synth_trees(src: &str, span: Span) -> Vec<TokenTree> {
    let (toks, _) = tokenize(src);
    let mut p = Parser::new(toks);
    let trees = build_trees(&mut p, &TokenKind::Eof);
    retag_spans(&trees, span)
}

/// Helper: render token trees back to verbatim source text.
fn trees_to_source(trees: &[TokenTree]) -> String {
    let flat = flatten(trees.to_vec());
    let mut out = String::new();
    for (i, tok) in flat.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if !tok.text.is_empty() {
            out.push_str(&tok.text);
        } else {
            out.push_str(match tok.kind {
                TokenKind::LParen => "(",
                TokenKind::RParen => ")",
                TokenKind::LBrace => "{",
                TokenKind::RBrace => "}",
                TokenKind::LBracket => "[",
                TokenKind::RBracket => "]",
                _ => "",
            });
        }
    }
    out
}

/// Split top-level token trees on a delimiter token (e.g. `,` or `;`).
fn split_top_level(trees: &[TokenTree], sep: &TokenKind) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut cur = Vec::new();
    for tt in trees {
        if matches!(tt, TokenTree::Leaf(t) if &t.kind == sep) {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(tt.clone());
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

/// Builtin dispatch: concrete desugars, pure evaluation, host IO, opaque contracts, rejections.
fn expand_builtin(
    b: BuiltinMacro,
    action: BuiltinAction,
    inv: &MacroInvocation,
    host: &dyn MacroHost,
    _depth: u32,
) -> Result<Vec<TokenTree>, MacroError> {
    match action {
        BuiltinAction::Desugar => match b {
            BuiltinMacro::Assert | BuiltinMacro::DebugAssert => {
                let parts = split_top_level(&inv.tokens, &TokenKind::Comma);
                let cond = parts
                    .first()
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "false".to_string());
                let code = format!("{{ if !({cond}) {{ panic!(\"assertion failed\") }} }}");
                Ok(synth_trees(&code, inv.span))
            }
            BuiltinMacro::AssertEq | BuiltinMacro::DebugAssertEq => {
                let parts = split_top_level(&inv.tokens, &TokenKind::Comma);
                let lhs = parts
                    .first()
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "()".into());
                let rhs = parts
                    .get(1)
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "()".into());
                let code = format!(
                    "{{ match (&({lhs}), &({rhs})) {{ (l, r) => if !(*l == *r) {{ panic!(\"assertion failed: left == right\") }} }} }}"
                );
                Ok(synth_trees(&code, inv.span))
            }
            BuiltinMacro::AssertNe | BuiltinMacro::DebugAssertNe => {
                let parts = split_top_level(&inv.tokens, &TokenKind::Comma);
                let lhs = parts
                    .first()
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "()".into());
                let rhs = parts
                    .get(1)
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "()".into());
                let code = format!(
                    "{{ match (&({lhs}), &({rhs})) {{ (l, r) => if *l == *r {{ panic!(\"assertion failed: left != right\") }} }} }}"
                );
                Ok(synth_trees(&code, inv.span))
            }
            BuiltinMacro::Vec => {
                if inv.tokens.is_empty() {
                    return Ok(synth_trees("Vec::new()", inv.span));
                }
                let semi_parts = split_top_level(&inv.tokens, &TokenKind::Semi);
                if semi_parts.len() == 2 {
                    let elem = trees_to_source(&semi_parts[0]);
                    let count = trees_to_source(&semi_parts[1]);
                    let code = format!(
                        "{{ let mut v = Vec::new(); let mut i = 0usize; while i < ({count}) {{ v.push(({elem}).clone()); i += 1usize; }} v }}"
                    );
                    return Ok(synth_trees(&code, inv.span));
                }
                let elems = split_top_level(&inv.tokens, &TokenKind::Comma);
                let mut code = String::from("{ let mut v = Vec::new(); ");
                for el in elems {
                    let s = trees_to_source(&el);
                    code.push_str(&format!("v.push({s}); "));
                }
                code.push_str("v }");
                Ok(synth_trees(&code, inv.span))
            }
            BuiltinMacro::BoxNew => {
                let inner = trees_to_source(&inv.tokens);
                Ok(synth_trees(&format!("Box::new({inner})"), inv.span))
            }
            BuiltinMacro::Matches => {
                let parts = split_top_level(&inv.tokens, &TokenKind::Comma);
                let expr = parts
                    .first()
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "()".into());
                let pat = parts
                    .get(1)
                    .map(|p| trees_to_source(p))
                    .unwrap_or_else(|| "_".into());
                let code = format!("match ({expr}) {{ {pat} => true, _ => false }}");
                Ok(synth_trees(&code, inv.span))
            }
            _ => Ok(inv.tokens.clone()),
        },
        BuiltinAction::PureEval => match b {
            BuiltinMacro::Stringify => {
                let text = trees_to_source(&inv.tokens);
                Ok(vec![TokenTree::Leaf(Token {
                    kind: TokenKind::Str {
                        value: text.clone(),
                        kind: StrKind::Normal,
                    },
                    span: inv.span,
                    text: format!("\"{text}\""),
                })])
            }
            BuiltinMacro::Concat => {
                let parts = split_top_level(&inv.tokens, &TokenKind::Comma);
                let mut acc = String::new();
                for part in parts {
                    if let Some(TokenTree::Leaf(tok)) = part.first() {
                        match &tok.kind {
                            TokenKind::Str { value, .. } => acc.push_str(value),
                            TokenKind::Char(c) => acc.push(*c),
                            TokenKind::Int { value, .. } => acc.push_str(&value.to_string()),
                            TokenKind::Float { text, .. } => acc.push_str(text),
                            TokenKind::Kw(Kw::True) => acc.push_str("true"),
                            TokenKind::Kw(Kw::False) => acc.push_str("false"),
                            _ => acc.push_str(&tok.text),
                        }
                    }
                }
                Ok(vec![TokenTree::Leaf(Token {
                    kind: TokenKind::Str {
                        value: acc.clone(),
                        kind: StrKind::Normal,
                    },
                    span: inv.span,
                    text: format!("\"{acc}\""),
                })])
            }
            BuiltinMacro::Line => {
                let ln = u128::from(inv.span.start.line.max(1));
                Ok(vec![TokenTree::Leaf(Token {
                    kind: TokenKind::Int {
                        value: ln,
                        base: 10,
                        suffix: Some(crate::lexer::IntSuffix::U32),
                        overflow: false,
                    },
                    span: inv.span,
                    text: format!("{ln}u32"),
                })])
            }
            BuiltinMacro::Column => {
                let col = u128::from(inv.span.start.col.max(1));
                Ok(vec![TokenTree::Leaf(Token {
                    kind: TokenKind::Int {
                        value: col,
                        base: 10,
                        suffix: Some(crate::lexer::IntSuffix::U32),
                        overflow: false,
                    },
                    span: inv.span,
                    text: format!("{col}u32"),
                })])
            }
            BuiltinMacro::File => Ok(vec![TokenTree::Leaf(Token {
                kind: TokenKind::Str {
                    value: "<verified-unit>".into(),
                    kind: StrKind::Normal,
                },
                span: inv.span,
                text: "\"<verified-unit>\"".into(),
            })]),
            BuiltinMacro::ModulePath => Ok(vec![TokenTree::Leaf(Token {
                kind: TokenKind::Str {
                    value: "crate".into(),
                    kind: StrKind::Normal,
                },
                span: inv.span,
                text: "\"crate\"".into(),
            })]),
            BuiltinMacro::Cfg => {
                let src = trees_to_source(&inv.tokens);
                let val = src.contains("debug_assertions")
                    || src.contains("unix")
                    || src.contains("linux")
                    || src.contains("x86_64");
                Ok(vec![TokenTree::Leaf(Token {
                    kind: TokenKind::Kw(if val { Kw::True } else { Kw::False }),
                    span: inv.span,
                    text: if val { "true" } else { "false" }.into(),
                })])
            }
            _ => Ok(inv.tokens.clone()),
        },
        BuiltinAction::HostIo => {
            let arg_str = inv
                .tokens
                .first()
                .and_then(|tt| match tt {
                    TokenTree::Leaf(Token {
                        kind: TokenKind::Str { value, .. },
                        ..
                    }) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            match b {
                BuiltinMacro::Include | BuiltinMacro::IncludeStr | BuiltinMacro::IncludeBytes => {
                    let bytes = host.read_file(arg_str, inv.span)?;
                    if b == BuiltinMacro::IncludeBytes {
                        Ok(vec![TokenTree::Leaf(Token {
                            kind: TokenKind::ByteStr {
                                value: bytes,
                                kind: StrKind::Normal,
                            },
                            span: inv.span,
                            text: "b\"\"".into(),
                        })])
                    } else {
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        if b == BuiltinMacro::IncludeStr {
                            Ok(vec![TokenTree::Leaf(Token {
                                kind: TokenKind::Str {
                                    value: text.clone(),
                                    kind: StrKind::Normal,
                                },
                                span: inv.span,
                                text: format!("\"{text}\""),
                            })])
                        } else {
                            Ok(synth_trees(&text, inv.span))
                        }
                    }
                }
                BuiltinMacro::Env | BuiltinMacro::OptionEnv => match host.env_var(arg_str, inv.span)?
                {
                    Some(v) => Ok(vec![TokenTree::Leaf(Token {
                        kind: TokenKind::Str {
                            value: v.clone(),
                            kind: StrKind::Normal,
                        },
                        span: inv.span,
                        text: format!("\"{v}\""),
                    })]),
                    None => Err(MacroError::HostServiceUnavailable {
                        name: format!("env({arg_str})"),
                        span: inv.span,
                    }),
                },
                _ => Err(MacroError::HostServiceUnavailable {
                    name: format!("{b:?}"),
                    span: inv.span,
                }),
            }
        }
        BuiltinAction::OpaqueWithContract => Ok(inv.tokens.clone()),
        BuiltinAction::Reject => Err(MacroError::NoRuleMatched {
            name: format!("{b:?} rejected in verified code"),
            span: inv.span,
        }),
    }
}

/// Flatten trees back to a token vector for re-parsing.
pub fn flatten(trees: Vec<TokenTree>) -> Vec<Token> {
    let mut out = Vec::new();
    for t in trees {
        match t {
            TokenTree::Leaf(tok) => out.push(tok),
            TokenTree::Group {
                delim,
                trees: body,
                span,
            } => {
                let (o, c, ot, ct) = match delim {
                    Delim::Paren => (TokenKind::LParen, TokenKind::RParen, "(", ")"),
                    Delim::Brace => (TokenKind::LBrace, TokenKind::RBrace, "{", "}"),
                    Delim::Bracket => (TokenKind::LBracket, TokenKind::RBracket, "[", "]"),
                };
                out.push(Token {
                    kind: o,
                    span,
                    text: ot.to_string(),
                });
                out.extend(flatten(body));
                out.push(Token {
                    kind: c,
                    span,
                    text: ct.to_string(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_set_rejects_expr_plus() {
        let m = vec![
            Matcher::MetaVar {
                name: "e".into(),
                frag: FragmentSpec::Expr,
            },
            Matcher::Token(TokenKind::Plus),
        ];
        assert!(check_follow_sets(&m, Span::default()).is_err());
    }
}
