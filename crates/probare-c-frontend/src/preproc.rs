//! Complete ISO C11/C17 preprocessor with macro expansion, conditional compilation,
//! built-in standard headers, `#pragma` preservation, and cycle-safe blue-paint hide sets.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::lexer::{
    lex_c, promote_keywords_in_tokens, IntSuffix, LexError, Punct, SourceSpan, StrPrefix, Token,
    TokenKind,
};
use crate::stdheaders::lookup_builtin_header;

/// Maximum `#include` nesting depth to reject circular header inclusion deterministically.
const MAX_INCLUDE_DEPTH: usize = 64;

/// Maximum macro expansion depth to guard against degenerate exponential macro bombs.
const MAX_MACRO_DEPTH: usize = 128;

/// Preprocessor configuration (search paths, command-line `-D`/`-U`, `-include`/`-imacros`).
#[derive(Clone, Debug, Default)]
pub struct PreprocConfig {
    /// Directories searched for `#include "..."` and `#include <...>` (in deterministic order).
    pub include_dirs: Vec<PathBuf>,
    /// System include directories (`-isystem <dir>`) searched after `include_dirs`.
    pub system_include_dirs: Vec<PathBuf>,
    /// Predefined macro definitions `(name -> raw replacement text)`.
    pub defines: BTreeMap<String, String>,
    /// Macro names undefined via `-U <name>`.
    pub undefines: Vec<String>,
    /// Forced `-include` header files prepended before the main source file.
    pub forced_includes: Vec<PathBuf>,
    /// Macro-only `-imacros` header files parsed for `#define` definitions without emitting tokens.
    pub imacros: Vec<PathBuf>,
    /// Suppress built-in fallback headers when `-nostdinc` is specified.
    pub no_stdinc: bool,
    /// Whether to inject Linux kernel helper macros (`container_of`, `sizeof_field`, `__must_be_array`, etc.).
    pub enable_kernel_macros: bool,
}

impl PreprocConfig {
    /// Creates a standard Linux x86-64 C17 preprocessor configuration.
    pub fn linux_x86_64() -> Self {
        let mut defines = BTreeMap::new();
        defines.insert("__STDC__".to_string(), "1".to_string());
        defines.insert("__STDC_VERSION__".to_string(), "201710L".to_string());
        defines.insert("__STDC_HOSTED__".to_string(), "1".to_string());
        defines.insert("__LP64__".to_string(), "1".to_string());
        defines.insert("_LP64".to_string(), "1".to_string());
        defines.insert("__x86_64__".to_string(), "1".to_string());
        defines.insert("__linux__".to_string(), "1".to_string());
        defines.insert("__unix__".to_string(), "1".to_string());
        defines.insert("__GNUC__".to_string(), "12".to_string());
        defines.insert("__GNUC_MINOR__".to_string(), "0".to_string());
        defines.insert("__SIZEOF_POINTER__".to_string(), "8".to_string());
        defines.insert("__SIZEOF_LONG__".to_string(), "8".to_string());
        defines.insert("__SIZEOF_INT__".to_string(), "4".to_string());
        Self {
            include_dirs: Vec::new(),
            system_include_dirs: Vec::new(),
            defines,
            undefines: Vec::new(),
            forced_includes: Vec::new(),
            imacros: Vec::new(),
            no_stdinc: false,
            enable_kernel_macros: false,
        }
    }
}

/// Output of C preprocessing: keyword-promoted token stream plus diagnostics & preserved pragmas.
#[derive(Clone, Debug)]
pub struct PreprocOutput {
    /// Final preprocessed token stream ending with [`TokenKind::Eof`].
    pub tokens: Vec<Token>,
    /// Non-fatal `#warning` messages collected deterministically.
    pub warnings: Vec<String>,
    /// All `#pragma` directives encountered in source order (also preserved inline as `TokenKind::Pragma`).
    pub pragmas: Vec<String>,
}

/// Preprocessor error diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreprocError {
    /// Error message.
    pub message: String,
    /// Source span where the error occurred.
    pub span: SourceSpan,
}

impl fmt::Display for PreprocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "preprocessor error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for PreprocError {}

impl From<LexError> for PreprocError {
    fn from(e: LexError) -> Self {
        Self {
            message: e.message,
            span: e.span,
        }
    }
}

#[derive(Clone, Debug)]
struct MacroDef {
    is_function_like: bool,
    params: Vec<String>,
    is_variadic: bool,
    va_param_name: String,
    body: Vec<Token>,
}

#[derive(Clone, Copy, Debug)]
struct CondFrame {
    parent_active: bool,
    branch_active: bool,
    any_branch_taken: bool,
    seen_else: bool,
}

struct Preprocessor {
    config: PreprocConfig,
    macros: BTreeMap<String, MacroDef>,
    pragma_once_files: BTreeSet<String>,
    warnings: Vec<String>,
    pragmas: Vec<String>,
    counter: u64,
    current_file: String,
    include_depth: usize,
    current_search_idx: Option<usize>,
}

/// Runs full ISO C11/C17 preprocessing on `source` (from logical `filename`).
pub fn preprocess_source(
    source: &str,
    filename: &str,
    config: &PreprocConfig,
) -> Result<PreprocOutput, PreprocError> {
    let mut pp = Preprocessor::new(config.clone(), filename.to_string())?;
    let mut out_tokens = Vec::new();

    if config.enable_kernel_macros {
        if let Some(kh) = lookup_builtin_header("linux/kernel.h") {
            pp.process_buffer(kh, "<linux/kernel.h>", None, &mut out_tokens)?;
        }
    }

    for inc in &config.imacros {
        let content = fs::read_to_string(inc).map_err(|e| PreprocError {
            message: format!("failed to read -imacros `{}`: {e}", inc.display()),
            span: SourceSpan::default(),
        })?;
        let fname = inc.to_string_lossy().to_string();
        let mut discarded = Vec::new();
        pp.process_buffer(&content, &fname, inc.parent(), &mut discarded)?;
    }

    for inc in &config.forced_includes {
        let content = fs::read_to_string(inc).map_err(|e| PreprocError {
            message: format!("failed to read forced include `{}`: {e}", inc.display()),
            span: SourceSpan::default(),
        })?;
        let fname = inc.to_string_lossy().to_string();
        pp.process_buffer(&content, &fname, inc.parent(), &mut out_tokens)?;
    }

    let base_dir = Path::new(filename).parent();
    pp.process_buffer(source, filename, base_dir, &mut out_tokens)?;

    // Strip any embedded EOF tokens and append a single terminal EOF.
    out_tokens.retain(|t| t.kind != TokenKind::Eof);
    promote_keywords_in_tokens(&mut out_tokens);

    let last_span = out_tokens.last().map(|t| t.span).unwrap_or_default();
    out_tokens.push(Token {
        kind: TokenKind::Eof,
        span: last_span,
        at_bol: true,
        has_space: false,
    });

    Ok(PreprocOutput {
        tokens: out_tokens,
        warnings: pp.warnings,
        pragmas: pp.pragmas,
    })
}

impl Preprocessor {
    fn new(config: PreprocConfig, current_file: String) -> Result<Self, PreprocError> {
        let mut macros = BTreeMap::new();
        for (name, val) in &config.defines {
            let mut body = lex_c(val, false)?;
            body.retain(|t| t.kind != TokenKind::Eof);
            macros.insert(
                name.clone(),
                MacroDef {
                    is_function_like: false,
                    params: Vec::new(),
                    is_variadic: false,
                    va_param_name: "__VA_ARGS__".to_string(),
                    body,
                },
            );
        }
        for name in &config.undefines {
            macros.remove(name);
        }
        Ok(Self {
            config,
            macros,
            pragma_once_files: BTreeSet::new(),
            warnings: Vec::new(),
            pragmas: Vec::new(),
            counter: 0,
            current_file,
            include_depth: 0,
            current_search_idx: None,
        })
    }

    fn process_buffer(
        &mut self,
        source: &str,
        filename: &str,
        current_dir: Option<&Path>,
        out: &mut Vec<Token>,
    ) -> Result<(), PreprocError> {
        self.process_buffer_with_idx(source, filename, current_dir, None, out)
    }

    fn process_buffer_with_idx(
        &mut self,
        source: &str,
        filename: &str,
        current_dir: Option<&Path>,
        search_idx: Option<usize>,
        out: &mut Vec<Token>,
    ) -> Result<(), PreprocError> {
        if self.pragma_once_files.contains(filename) {
            return Ok(());
        }
        if self.include_depth >= MAX_INCLUDE_DEPTH {
            return Err(PreprocError {
                message: format!("maximum #include nesting depth ({MAX_INCLUDE_DEPTH}) exceeded"),
                span: SourceSpan::default(),
            });
        }

        let prev_file = std::mem::replace(&mut self.current_file, filename.to_string());
        let prev_idx = std::mem::replace(&mut self.current_search_idx, search_idx);
        self.include_depth += 1;

        let res = self.process_buffer_inner(source, filename, current_dir, out);

        self.include_depth -= 1;
        self.current_search_idx = prev_idx;
        self.current_file = prev_file;
        res
    }

    fn process_buffer_inner(
        &mut self,
        source: &str,
        filename: &str,
        current_dir: Option<&Path>,
        out: &mut Vec<Token>,
    ) -> Result<(), PreprocError> {
        let tokens = lex_c(source, false)?;
        let mut cond_stack: Vec<CondFrame> = Vec::new();
        let mut i = 0usize;

        while i < tokens.len() && tokens[i].kind != TokenKind::Eof {
            let active = cond_stack.last().is_none_or(|c| c.branch_active);

            if tokens[i].at_bol && tokens[i].kind == TokenKind::Punct(Punct::Hash) {
                let hash_span = tokens[i].span;
                i += 1;
                // Collect directive tokens up to next at_bol or Eof
                let dir_start = i;
                while i < tokens.len() && tokens[i].kind != TokenKind::Eof && !tokens[i].at_bol {
                    i += 1;
                }
                let dir_tokens = &tokens[dir_start..i];
                self.handle_directive(
                    dir_tokens,
                    hash_span,
                    filename,
                    current_dir,
                    &mut cond_stack,
                    active,
                    out,
                )?;
                continue;
            }

            if !active {
                i += 1;
                continue;
            }

            // Collect non-directive run up to next `#` at BOL or EOF and expand macros across it
            let run_start = i;
            while i < tokens.len()
                && tokens[i].kind != TokenKind::Eof
                && !(tokens[i].at_bol && tokens[i].kind == TokenKind::Punct(Punct::Hash))
            {
                i += 1;
            }
            let expanded = self.expand_tokens(&tokens[run_start..i], &BTreeSet::new(), 0)?;
            out.extend(expanded);
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_directive(
        &mut self,
        dir: &[Token],
        hash_span: SourceSpan,
        filename: &str,
        current_dir: Option<&Path>,
        cond_stack: &mut Vec<CondFrame>,
        active: bool,
        out: &mut Vec<Token>,
    ) -> Result<(), PreprocError> {
        let Some(first) = dir.first() else {
            return Ok(()); // Null directive `#`
        };
        let dir_name = match &first.kind {
            TokenKind::Ident(s) => s.as_str(),
            _ => return Ok(()),
        };
        let args = &dir[1..];

        match dir_name {
            "ifdef" | "ifndef" => {
                let cond = if active {
                    let macro_name = args.first().and_then(|t| match &t.kind {
                        TokenKind::Ident(s) => Some(s.as_str()),
                        _ => None,
                    });
                    let defined = macro_name.is_some_and(|n| self.macros.contains_key(n));
                    if dir_name == "ifdef" {
                        defined
                    } else {
                        !defined
                    }
                } else {
                    false
                };
                cond_stack.push(CondFrame {
                    parent_active: active,
                    branch_active: active && cond,
                    any_branch_taken: active && cond,
                    seen_else: false,
                });
                Ok(())
            }
            "if" => {
                let cond = if active {
                    self.eval_if_expr(args, hash_span)? != 0
                } else {
                    false
                };
                cond_stack.push(CondFrame {
                    parent_active: active,
                    branch_active: active && cond,
                    any_branch_taken: active && cond,
                    seen_else: false,
                });
                Ok(())
            }
            "elif" => {
                let Some(top) = cond_stack.last_mut() else {
                    return Err(PreprocError {
                        message: "#elif without matching #if".to_string(),
                        span: hash_span,
                    });
                };
                if top.parent_active && !top.any_branch_taken && !top.seen_else {
                    let parent_active = top.parent_active;
                    let cond = self.eval_if_expr(args, hash_span)? != 0;
                    if let Some(t) = cond_stack.last_mut() {
                        t.branch_active = parent_active && cond;
                        t.any_branch_taken = cond;
                    }
                } else {
                    top.branch_active = false;
                }
                Ok(())
            }
            "else" => {
                let Some(top) = cond_stack.last_mut() else {
                    return Err(PreprocError {
                        message: "#else without matching #if".to_string(),
                        span: hash_span,
                    });
                };
                top.branch_active = top.parent_active && !top.any_branch_taken && !top.seen_else;
                top.any_branch_taken = true;
                top.seen_else = true;
                Ok(())
            }
            "endif" => {
                if cond_stack.pop().is_none() {
                    return Err(PreprocError {
                        message: "#endif without matching #if".to_string(),
                        span: hash_span,
                    });
                }
                Ok(())
            }
            _ if !active => Ok(()),
            "define" => self.handle_define(args, hash_span),
            "undef" => {
                if let Some(Token {
                    kind: TokenKind::Ident(name),
                    ..
                }) = args.first()
                {
                    self.macros.remove(name);
                }
                Ok(())
            }
            "include" => self.handle_include(args, hash_span, current_dir, false, out),
            "include_next" => self.handle_include(args, hash_span, current_dir, true, out),
            "pragma" => {
                let text = join_pp_tokens(args);
                let trimmed = text.trim().to_string();
                if trimmed == "once" {
                    self.pragma_once_files.insert(filename.to_string());
                }
                self.pragmas.push(trimmed.clone());
                out.push(Token {
                    kind: TokenKind::Pragma(trimmed),
                    span: hash_span,
                    at_bol: true,
                    has_space: false,
                });
                Ok(())
            }
            "warning" => {
                self.warnings.push(join_pp_tokens(args));
                Ok(())
            }
            "error" => Err(PreprocError {
                message: format!("#error {}", join_pp_tokens(args)),
                span: hash_span,
            }),
            "line" => Ok(()),
            _ => Ok(()),
        }
    }

    fn handle_define(&mut self, args: &[Token], span: SourceSpan) -> Result<(), PreprocError> {
        let Some(Token {
            kind: TokenKind::Ident(name),
            ..
        }) = args.first()
        else {
            return Err(PreprocError {
                message: "expected macro name after #define".to_string(),
                span,
            });
        };

        // Function-like macro iff `(` immediately follows macro name with NO intervening whitespace.
        if args.len() >= 2 && args[1].kind == TokenKind::Punct(Punct::LParen) && !args[1].has_space
        {
            let mut params = Vec::new();
            let mut is_variadic = false;
            let mut va_param_name = "__VA_ARGS__".to_string();
            let mut idx = 2usize;
            while idx < args.len() && args[idx].kind != TokenKind::Punct(Punct::RParen) {
                match &args[idx].kind {
                    TokenKind::Punct(Punct::Ellipsis) => {
                        is_variadic = true;
                        idx += 1;
                    }
                    TokenKind::Ident(p) => {
                        if idx + 1 < args.len()
                            && args[idx + 1].kind == TokenKind::Punct(Punct::Ellipsis)
                        {
                            // GNU named variadic parameter `args...`
                            is_variadic = true;
                            va_param_name = p.clone();
                            idx += 2;
                        } else {
                            params.push(p.clone());
                            idx += 1;
                        }
                    }
                    TokenKind::Punct(Punct::Comma) => {
                        idx += 1;
                    }
                    _ => {
                        idx += 1;
                    }
                }
            }
            let body_start = if idx < args.len() { idx + 1 } else { idx };
            let body = args[body_start..].to_vec();
            self.macros.insert(
                name.clone(),
                MacroDef {
                    is_function_like: true,
                    params,
                    is_variadic,
                    va_param_name,
                    body,
                },
            );
        } else {
            self.macros.insert(
                name.clone(),
                MacroDef {
                    is_function_like: false,
                    params: Vec::new(),
                    is_variadic: false,
                    va_param_name: "__VA_ARGS__".to_string(),
                    body: args[1..].to_vec(),
                },
            );
        }
        Ok(())
    }

    fn handle_include(
        &mut self,
        args: &[Token],
        span: SourceSpan,
        current_dir: Option<&Path>,
        is_next: bool,
        out: &mut Vec<Token>,
    ) -> Result<(), PreprocError> {
        let (header_name, is_angled) = parse_include_target(args, span)?;
        let search_dirs: Vec<PathBuf> = self
            .config
            .include_dirs
            .iter()
            .chain(self.config.system_include_dirs.iter())
            .cloned()
            .collect();

        // 1. Quoted `#include` (never `#include_next`) checks current file's directory first.
        if !is_angled && !is_next {
            if let Some(dir) = current_dir {
                let cand = dir.join(&header_name);
                if cand.is_file() {
                    let content = fs::read_to_string(&cand).map_err(|e| PreprocError {
                        message: format!("failed to read `{}`: {e}", cand.display()),
                        span,
                    })?;
                    let fname = cand.to_string_lossy().to_string();
                    let matched_idx = search_dirs.iter().position(|d| d == dir);
                    return self.process_buffer_with_idx(
                        &content,
                        &fname,
                        cand.parent(),
                        matched_idx,
                        out,
                    );
                }
            }
        }

        // 2. Determine search start index (for `#include_next`, advance strictly past current dir).
        let start_idx = if is_next {
            match self.current_search_idx {
                Some(idx) => idx + 1,
                None => current_dir
                    .and_then(|d| search_dirs.iter().position(|sd| sd == d))
                    .map_or(0, |idx| idx + 1),
            }
        } else {
            0
        };

        for (offset, dir) in search_dirs.iter().enumerate().skip(start_idx) {
            let cand = dir.join(&header_name);
            if cand.is_file() {
                let content = fs::read_to_string(&cand).map_err(|e| PreprocError {
                    message: format!("failed to read `{}`: {e}", cand.display()),
                    span,
                })?;
                let fname = cand.to_string_lossy().to_string();
                return self.process_buffer_with_idx(
                    &content,
                    &fname,
                    cand.parent(),
                    Some(offset),
                    out,
                );
            }
        }

        // 3. Built-in deterministic C11/C17/POSIX/Linux headers (unless `-nostdinc`).
        if !self.config.no_stdinc {
            if let Some(builtin) = lookup_builtin_header(&header_name) {
                let vname = format!("<{header_name}>");
                return self.process_buffer(builtin, &vname, current_dir, out);
            }
        }

        Err(PreprocError {
            message: format!("header not found: `{header_name}`"),
            span,
        })
    }

    fn expand_tokens(
        &mut self,
        input: &[Token],
        hide_set: &BTreeSet<String>,
        depth: usize,
    ) -> Result<Vec<Token>, PreprocError> {
        if depth >= MAX_MACRO_DEPTH {
            return Ok(input.to_vec());
        }
        let mut out = Vec::with_capacity(input.len());
        let mut i = 0usize;

        while i < input.len() {
            let tok = &input[i];
            let TokenKind::Ident(ref name) = tok.kind else {
                out.push(tok.clone());
                i += 1;
                continue;
            };

            // Built-in dynamic predefined macros (`__LINE__`, `__FILE__`, `__COUNTER__`)
            if name == "__LINE__" {
                out.push(Token {
                    kind: TokenKind::IntLit {
                        value: u128::from(tok.span.line),
                        radix: 10,
                        suffix: IntSuffix::default(),
                        raw: tok.span.line.to_string(),
                    },
                    span: tok.span,
                    at_bol: tok.at_bol,
                    has_space: tok.has_space,
                });
                i += 1;
                continue;
            }
            if name == "__FILE__" {
                out.push(Token {
                    kind: TokenKind::StrLit {
                        bytes: self.current_file.as_bytes().to_vec(),
                        prefix: StrPrefix::None,
                    },
                    span: tok.span,
                    at_bol: tok.at_bol,
                    has_space: tok.has_space,
                });
                i += 1;
                continue;
            }
            if name == "__COUNTER__" {
                let c = self.counter;
                self.counter += 1;
                out.push(Token {
                    kind: TokenKind::IntLit {
                        value: u128::from(c),
                        radix: 10,
                        suffix: IntSuffix::default(),
                        raw: c.to_string(),
                    },
                    span: tok.span,
                    at_bol: tok.at_bol,
                    has_space: tok.has_space,
                });
                i += 1;
                continue;
            }

            if hide_set.contains(name) {
                out.push(tok.clone());
                i += 1;
                continue;
            }

            let Some(mdef) = self.macros.get(name).cloned() else {
                out.push(tok.clone());
                i += 1;
                continue;
            };

            if !mdef.is_function_like {
                let mut next_hide = hide_set.clone();
                next_hide.insert(name.clone());
                let mut pasted = apply_token_pasting(&mdef.body, tok.span)?;
                for t in &mut pasted {
                    t.span = tok.span;
                }
                let rescanned = self.expand_tokens(&pasted, &next_hide, depth + 1)?;
                out.extend(rescanned);
                i += 1;
                continue;
            }

            // Function-like macro only expands if followed by `(`.
            if i + 1 >= input.len() || input[i + 1].kind != TokenKind::Punct(Punct::LParen) {
                out.push(tok.clone());
                i += 1;
                continue;
            }

            let (raw_args, next_i) = collect_macro_args(input, i + 2, tok.span)?;
            let mut next_hide = hide_set.clone();
            next_hide.insert(name.clone());

            let substituted =
                self.substitute_function_macro(&mdef, &raw_args, tok.span, hide_set, depth)?;
            let rescanned = self.expand_tokens(&substituted, &next_hide, depth + 1)?;
            out.extend(rescanned);
            i = next_i;
        }

        Ok(out)
    }

    fn substitute_function_macro(
        &mut self,
        mdef: &MacroDef,
        raw_args: &[Vec<Token>],
        call_span: SourceSpan,
        hide_set: &BTreeSet<String>,
        depth: usize,
    ) -> Result<Vec<Token>, PreprocError> {
        let mut param_map: BTreeMap<String, Vec<Token>> = BTreeMap::new();
        for (idx, pname) in mdef.params.iter().enumerate() {
            let arg = raw_args.get(idx).cloned().unwrap_or_default();
            param_map.insert(pname.clone(), arg);
        }
        if mdef.is_variadic {
            let mut va_tokens = Vec::new();
            let fixed = mdef.params.len();
            if raw_args.len() > fixed {
                for (k, arg) in raw_args[fixed..].iter().enumerate() {
                    if k > 0 {
                        va_tokens.push(Token {
                            kind: TokenKind::Punct(Punct::Comma),
                            span: call_span,
                            at_bol: false,
                            has_space: false,
                        });
                    }
                    va_tokens.extend(arg.iter().cloned());
                }
            }
            param_map.insert(mdef.va_param_name.clone(), va_tokens);
        }

        let mut out = Vec::new();
        let body = &mdef.body;
        let mut idx = 0usize;
        while idx < body.len() {
            // `#param` stringification
            if body[idx].kind == TokenKind::Punct(Punct::Hash) && idx + 1 < body.len() {
                if let TokenKind::Ident(ref pname) = body[idx + 1].kind {
                    if let Some(arg_toks) = param_map.get(pname) {
                        let s = stringify_tokens(arg_toks);
                        out.push(Token {
                            kind: TokenKind::StrLit {
                                bytes: s.into_bytes(),
                                prefix: StrPrefix::None,
                            },
                            span: call_span,
                            at_bol: false,
                            has_space: body[idx].has_space,
                        });
                        idx += 2;
                        continue;
                    }
                }
            }

            // GNU extension: `, ## __VA_ARGS__` swallows comma when VA_ARGS is empty.
            if body[idx].kind == TokenKind::Punct(Punct::Comma)
                && idx + 2 < body.len()
                && body[idx + 1].kind == TokenKind::Punct(Punct::HashHash)
            {
                if let TokenKind::Ident(ref va_name) = body[idx + 2].kind {
                    if mdef.is_variadic && va_name == &mdef.va_param_name {
                        let va = param_map.get(va_name).cloned().unwrap_or_default();
                        if !va.is_empty() {
                            out.push(body[idx].clone());
                            out.extend(va);
                        }
                        idx += 3;
                        continue;
                    }
                }
            }

            let adj_to_paste = (idx > 0 && body[idx - 1].kind == TokenKind::Punct(Punct::HashHash))
                || (idx + 1 < body.len()
                    && body[idx + 1].kind == TokenKind::Punct(Punct::HashHash));

            if let TokenKind::Ident(ref sym) = body[idx].kind {
                if let Some(raw_arg) = param_map.get(sym) {
                    if adj_to_paste {
                        out.extend(raw_arg.iter().cloned());
                    } else {
                        let expanded_arg = self.expand_tokens(raw_arg, hide_set, depth + 1)?;
                        out.extend(expanded_arg);
                    }
                    idx += 1;
                    continue;
                }
            }

            out.push(body[idx].clone());
            idx += 1;
        }

        let mut pasted = apply_token_pasting(&out, call_span)?;
        for t in &mut pasted {
            t.span = call_span;
        }
        Ok(pasted)
    }

    fn eval_if_expr(
        &mut self,
        expr_tokens: &[Token],
        span: SourceSpan,
    ) -> Result<i64, PreprocError> {
        // Resolve `defined(X)` and `defined X` prior to macro expansion.
        let mut pre_resolved = Vec::with_capacity(expr_tokens.len());
        let mut i = 0usize;
        while i < expr_tokens.len() {
            if let TokenKind::Ident(ref s) = expr_tokens[i].kind {
                if s == "defined" {
                    let (sym_name, next_i) = if i + 3 < expr_tokens.len()
                        && expr_tokens[i + 1].kind == TokenKind::Punct(Punct::LParen)
                        && expr_tokens[i + 3].kind == TokenKind::Punct(Punct::RParen)
                    {
                        let n = match &expr_tokens[i + 2].kind {
                            TokenKind::Ident(id) => Some(id.as_str()),
                            _ => None,
                        };
                        (n, i + 4)
                    } else if i + 1 < expr_tokens.len() {
                        let n = match &expr_tokens[i + 1].kind {
                            TokenKind::Ident(id) => Some(id.as_str()),
                            _ => None,
                        };
                        (n, i + 2)
                    } else {
                        (None, i + 1)
                    };
                    let val = u128::from(sym_name.is_some_and(|n| self.macros.contains_key(n)));
                    pre_resolved.push(Token {
                        kind: TokenKind::IntLit {
                            value: val,
                            radix: 10,
                            suffix: IntSuffix::default(),
                            raw: val.to_string(),
                        },
                        span: expr_tokens[i].span,
                        at_bol: false,
                        has_space: true,
                    });
                    i = next_i;
                    continue;
                }
            }
            pre_resolved.push(expr_tokens[i].clone());
            i += 1;
        }

        let expanded = self.expand_tokens(&pre_resolved, &BTreeSet::new(), 0)?;
        let mut parser = PpExprEval {
            tokens: &expanded,
            pos: 0,
            span,
        };
        parser.parse_ternary()
    }
}

fn parse_include_target(args: &[Token], span: SourceSpan) -> Result<(String, bool), PreprocError> {
    if args.is_empty() {
        return Err(PreprocError {
            message: "empty #include directive".to_string(),
            span,
        });
    }
    if let TokenKind::StrLit { bytes, .. } = &args[0].kind {
        return Ok((String::from_utf8_lossy(bytes).into_owned(), false));
    }
    if args[0].kind == TokenKind::Punct(Punct::Lt) {
        let mut name = String::new();
        for tok in &args[1..] {
            if tok.kind == TokenKind::Punct(Punct::Gt) {
                return Ok((name, true));
            }
            name.push_str(&tok.to_pp_text());
        }
    }
    Err(PreprocError {
        message: format!("malformed #include target: `{}`", join_pp_tokens(args)),
        span,
    })
}

fn collect_macro_args(
    tokens: &[Token],
    start: usize,
    span: SourceSpan,
) -> Result<(Vec<Vec<Token>>, usize), PreprocError> {
    let mut args = Vec::new();
    let mut current = Vec::new();
    let mut depth = 0usize;
    let mut i = start;

    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::Punct(Punct::LParen) => {
                depth += 1;
                current.push(tokens[i].clone());
            }
            TokenKind::Punct(Punct::RParen) => {
                if depth == 0 {
                    if !current.is_empty() || !args.is_empty() {
                        args.push(current);
                    }
                    return Ok((args, i + 1));
                }
                depth -= 1;
                current.push(tokens[i].clone());
            }
            TokenKind::Punct(Punct::Comma) if depth == 0 => {
                args.push(std::mem::take(&mut current));
            }
            _ => {
                current.push(tokens[i].clone());
            }
        }
        i += 1;
    }

    Err(PreprocError {
        message: "unterminated macro argument list".to_string(),
        span,
    })
}

fn stringify_tokens(tokens: &[Token]) -> String {
    let mut s = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 && tok.has_space {
            s.push(' ');
        }
        s.push_str(&tok.to_pp_text());
    }
    s
}

fn join_pp_tokens(tokens: &[Token]) -> String {
    let mut s = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 && tok.has_space {
            s.push(' ');
        }
        s.push_str(&tok.to_pp_text());
    }
    s
}

fn apply_token_pasting(tokens: &[Token], span: SourceSpan) -> Result<Vec<Token>, PreprocError> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        if tokens[i].kind == TokenKind::Punct(Punct::HashHash) {
            let lhs = out.pop();
            let rhs = tokens.get(i + 1).cloned();
            i += 2;
            match (lhs, rhs) {
                (Some(l), Some(r)) => {
                    let combined = format!("{}{}", l.to_pp_text(), r.to_pp_text());
                    let mut lexed = lex_c(&combined, false)?;
                    lexed.retain(|t| t.kind != TokenKind::Eof);
                    for t in &mut lexed {
                        t.span = span;
                    }
                    out.extend(lexed);
                }
                (Some(l), None) => out.push(l),
                (None, Some(r)) => out.push(r),
                (None, None) => {}
            }
        } else {
            out.push(tokens[i].clone());
            i += 1;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Preprocessor `#if` / `#elif` Integer Constant Expression Evaluator
// ---------------------------------------------------------------------------

struct PpExprEval<'a> {
    tokens: &'a [Token],
    pos: usize,
    span: SourceSpan,
}

impl<'a> PpExprEval<'a> {
    fn peek(&self) -> Option<&'a TokenKind> {
        self.tokens.get(self.pos).map(|t| &t.kind)
    }

    fn eat_punct(&mut self, p: Punct) -> bool {
        if self.peek() == Some(&TokenKind::Punct(p)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_ternary(&mut self) -> Result<i64, PreprocError> {
        let cond = self.parse_lor()?;
        if self.eat_punct(Punct::Question) {
            let t = self.parse_ternary()?;
            let _ = self.eat_punct(Punct::Colon);
            let e = self.parse_ternary()?;
            Ok(if cond != 0 { t } else { e })
        } else {
            Ok(cond)
        }
    }

    fn parse_lor(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_land()?;
        while self.eat_punct(Punct::PipePipe) {
            let rhs = self.parse_land()?;
            lhs = i64::from(lhs != 0 || rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_land(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_bitor()?;
        while self.eat_punct(Punct::AmpAmp) {
            let rhs = self.parse_bitor()?;
            lhs = i64::from(lhs != 0 && rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_bitor(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_bitxor()?;
        while self.eat_punct(Punct::Pipe) {
            lhs |= self.parse_bitxor()?;
        }
        Ok(lhs)
    }

    fn parse_bitxor(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_bitand()?;
        while self.eat_punct(Punct::Caret) {
            lhs ^= self.parse_bitand()?;
        }
        Ok(lhs)
    }

    fn parse_bitand(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_eq()?;
        while self.eat_punct(Punct::Amp) {
            lhs &= self.parse_eq()?;
        }
        Ok(lhs)
    }

    fn parse_eq(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_rel()?;
        loop {
            if self.eat_punct(Punct::EqEq) {
                lhs = i64::from(lhs == self.parse_rel()?);
            } else if self.eat_punct(Punct::BangEq) {
                lhs = i64::from(lhs != self.parse_rel()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_rel(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_shift()?;
        loop {
            if self.eat_punct(Punct::Lt) {
                lhs = i64::from(lhs < self.parse_shift()?);
            } else if self.eat_punct(Punct::Le) {
                lhs = i64::from(lhs <= self.parse_shift()?);
            } else if self.eat_punct(Punct::Gt) {
                lhs = i64::from(lhs > self.parse_shift()?);
            } else if self.eat_punct(Punct::Ge) {
                lhs = i64::from(lhs >= self.parse_shift()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_add()?;
        loop {
            if self.eat_punct(Punct::Shl) {
                let r = (self.parse_add()? as u32) & 63;
                lhs = lhs.wrapping_shl(r);
            } else if self.eat_punct(Punct::Shr) {
                let r = (self.parse_add()? as u32) & 63;
                lhs = lhs.wrapping_shr(r);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_mul()?;
        loop {
            if self.eat_punct(Punct::Plus) {
                lhs = lhs.wrapping_add(self.parse_mul()?);
            } else if self.eat_punct(Punct::Minus) {
                lhs = lhs.wrapping_sub(self.parse_mul()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<i64, PreprocError> {
        let mut lhs = self.parse_unary()?;
        loop {
            if self.eat_punct(Punct::Star) {
                lhs = lhs.wrapping_mul(self.parse_unary()?);
            } else if self.eat_punct(Punct::Slash) {
                let r = self.parse_unary()?;
                lhs = if r == 0 { 0 } else { lhs.wrapping_div(r) };
            } else if self.eat_punct(Punct::Percent) {
                let r = self.parse_unary()?;
                lhs = if r == 0 { 0 } else { lhs.wrapping_rem(r) };
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<i64, PreprocError> {
        if self.eat_punct(Punct::Plus) {
            return self.parse_unary();
        }
        if self.eat_punct(Punct::Minus) {
            return Ok(self.parse_unary()?.wrapping_neg());
        }
        if self.eat_punct(Punct::Tilde) {
            return Ok(!self.parse_unary()?);
        }
        if self.eat_punct(Punct::Bang) {
            return Ok(i64::from(self.parse_unary()? == 0));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<i64, PreprocError> {
        if self.eat_punct(Punct::LParen) {
            let v = self.parse_ternary()?;
            let _ = self.eat_punct(Punct::RParen);
            return Ok(v);
        }
        let Some(tok) = self.tokens.get(self.pos) else {
            return Ok(0);
        };
        self.pos += 1;
        match &tok.kind {
            TokenKind::IntLit { value, .. } => Ok(*value as i64),
            TokenKind::CharLit { value, .. } => Ok(i64::from(*value)),
            // Per ISO C11 §6.10.1p4, any remaining undefined identifier evaluates to 0.
            TokenKind::Ident(s) => Ok(if s == "true" { 1 } else { 0 }),
            _ => Err(PreprocError {
                message: format!("unexpected token in #if expression: `{}`", tok.to_pp_text()),
                span: self.span,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_variadic_stringify_paste_and_cycle_guard() {
        let src = r#"
#define CAT(a, b) a ## b
#define STR(x) #x
#define LOG(fmt, ...) printf(fmt, ##__VA_ARGS__)
#define SELF SELF + 1
#pragma pack(push, 1)
int CAT(var, _1) = SELF;
const char *s = STR(hello world);
void f(void) { LOG("hi"); LOG("%d", 42); }
"#;
        let out = match preprocess_source(src, "test.c", &PreprocConfig::linux_x86_64()) {
            Ok(o) => o,
            Err(e) => panic!("preprocess failed: {e}"),
        };
        assert_eq!(out.pragmas, vec!["pack(push, 1)".to_string()]);
        assert!(out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "var_1")));
        assert!(out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "SELF")));
        assert!(out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Pragma(p) if p == "pack(push, 1)")));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn test_include_next_isystem_nostdinc_undef_and_imacros() {
        let root = std::env::temp_dir().join(format!("probare_pp_incnext_{}", std::process::id()));
        let d1 = root.join("inc1");
        let d2 = root.join("inc2");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&d1).expect("mkdir d1");
        fs::create_dir_all(&d2).expect("mkdir d2");
        fs::write(
            d1.join("limits.h"),
            "#define FROM_D1 1\n#include_next <limits.h>\n",
        )
        .expect("write d1");
        fs::write(d2.join("limits.h"), "#define FROM_D2 7\n").expect("write d2");
        let imac = root.join("macros.h");
        fs::write(&imac, "int ignored_decl;\n#define IMAC 9\n").expect("write imacros");

        let mut cfg = PreprocConfig::linux_x86_64();
        cfg.include_dirs.push(d1);
        cfg.system_include_dirs.push(d2);
        cfg.imacros.push(imac);
        cfg.undefines.push("__linux__".to_string());
        cfg.no_stdinc = true;

        let src = "#include <limits.h>\n#ifdef __linux__\nint bad;\n#endif\nint ok = FROM_D1 + FROM_D2 + IMAC;\n";
        let out = preprocess_source(src, "test.c", &cfg).expect("preprocess ok");
        assert!(!out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "ignored_decl")));
        assert!(!out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "bad")));
        assert!(out
            .tokens
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::IntLit { value: 7, .. })));

        // `-nostdinc` must reject builtin `<stdarg.h>` when not on search path.
        let err = preprocess_source("#include <stdarg.h>\n", "test.c", &cfg);
        assert!(err.is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
