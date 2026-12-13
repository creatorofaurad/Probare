//! Scope-aware ISO C11/C17 + GNU/Clang + Linux kernel recursive-descent & Pratt parser.
//!
//! Handles all 121 keywords, full declarators (nested pointers, arrays, function pointers),
//! typedef scope disambiguation, all 14+ expression precedence levels, `_Generic`,
//! `__attribute__`, `asm volatile`, compound literals, designated initializers,
//! `_Static_assert`, and preserved `#pragma` directives.

use std::collections::BTreeSet;
use std::fmt;

use crate::ast::*;
use crate::keywords::Keyword;
use crate::lexer::{Punct, SourceSpan, StrPrefix, Token, TokenKind};

/// Parser error diagnostic with source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// Human-readable syntax error message.
    pub message: String,
    /// Exact source span of the unexpected token.
    pub span: SourceSpan,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parse error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for ParseError {}

/// Parses a preprocessed, keyword-promoted token slice into a [`TranslationUnit`].
pub fn parse_tokens(tokens: &[Token], filename: &str) -> Result<TranslationUnit, ParseError> {
    let mut parser = Parser::new(tokens);
    let mut items = Vec::new();
    while !parser.at_eof() {
        items.push(parser.parse_external_decl()?);
    }
    Ok(TranslationUnit {
        filename: filename.to_string(),
        items,
    })
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    /// Lexical stack of active `typedef` names for C grammar disambiguation.
    typedef_scopes: Vec<BTreeSet<String>>,
    /// Lexical stack of declared variable/parameter names (so C11 identifiers like `nullptr` work).
    var_scopes: Vec<BTreeSet<String>>,
}

/// Declarator suffix wrapper built inside-out per ISO C11 §6.7.6.
enum DeclSuffix {
    Pointer(TypeQuals),
    Array(ArraySize),
    Function {
        params: Vec<ParamDecl>,
        is_variadic: bool,
    },
}

struct ParsedDeclarator {
    name: Option<String>,
    wrappers: Vec<DeclSuffix>,
    attrs: Vec<Attribute>,
    span: SourceSpan,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        let mut root_typedefs = BTreeSet::new();
        root_typedefs.insert("__builtin_va_list".to_string());
        Self {
            tokens,
            pos: 0,
            typedef_scopes: vec![root_typedefs],
            var_scopes: vec![BTreeSet::new()],
        }
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .unwrap_or(&EOF_TOKEN)
    }

    fn peek_nth(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .or_else(|| self.tokens.last())
            .unwrap_or(&EOF_TOKEN)
    }

    fn at_eof(&self) -> bool {
        self.peek().kind == TokenKind::Eof
    }

    fn bump(&mut self) -> &Token {
        let idx = self.pos.min(self.tokens.len().saturating_sub(1));
        if self.pos < self.tokens.len() && self.tokens[self.pos].kind != TokenKind::Eof {
            self.pos += 1;
        }
        self.tokens.get(idx).unwrap_or(&EOF_TOKEN)
    }

    fn span(&self) -> SourceSpan {
        self.peek().span
    }

    fn at_punct(&self, p: Punct) -> bool {
        self.peek().kind == TokenKind::Punct(p)
    }

    fn eat_punct(&mut self, p: Punct) -> bool {
        if self.at_punct(p) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, p: Punct) -> Result<SourceSpan, ParseError> {
        let sp = self.span();
        if self.eat_punct(p) {
            Ok(sp)
        } else {
            Err(ParseError {
                message: format!(
                    "expected `{}`, found `{}`",
                    p.as_str(),
                    self.peek().to_pp_text()
                ),
                span: sp,
            })
        }
    }

    fn at_kw(&self, kw: Keyword) -> bool {
        self.peek().kind == TokenKind::Keyword(kw)
    }

    fn eat_kw(&mut self, kw: Keyword) -> bool {
        if self.at_kw(kw) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn push_scope(&mut self) {
        self.typedef_scopes.push(BTreeSet::new());
        self.var_scopes.push(BTreeSet::new());
    }

    fn pop_scope(&mut self) {
        if self.typedef_scopes.len() > 1 {
            self.typedef_scopes.pop();
        }
        if self.var_scopes.len() > 1 {
            self.var_scopes.pop();
        }
    }

    fn register_typedef(&mut self, name: &str) {
        if let Some(scope) = self.typedef_scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }

    fn register_var(&mut self, name: &str) {
        if let Some(scope) = self.var_scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }

    fn is_declared_var(&self, name: &str) -> bool {
        self.var_scopes.iter().rev().any(|s| s.contains(name))
    }

    fn is_typedef_name(&self, name: &str) -> bool {
        self.typedef_scopes.iter().rev().any(|s| s.contains(name))
    }

    /// Consumes zero or more `__attribute__((...))` or `__extension__` annotations.
    fn parse_attributes(&mut self, out: &mut Vec<Attribute>) -> Result<(), ParseError> {
        loop {
            match self.peek().kind {
                TokenKind::Keyword(Keyword::Extension) => {
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Attribute | Keyword::Attribute2) => {
                    let sp = self.span();
                    self.bump();
                    self.expect_punct(Punct::LParen)?;
                    self.expect_punct(Punct::LParen)?;
                    while !self.at_eof() && !self.at_punct(Punct::RParen) {
                        if self.eat_punct(Punct::Comma) {
                            continue;
                        }
                        let attr_sp = self.span();
                        let raw_name = match &self.peek().kind {
                            TokenKind::Ident(s) => {
                                let n = s.clone();
                                self.bump();
                                n
                            }
                            TokenKind::Keyword(kw) => {
                                let n = kw.as_str().to_string();
                                self.bump();
                                n
                            }
                            _ => {
                                self.bump();
                                continue;
                            }
                        };
                        let clean_name = raw_name
                            .strip_prefix("__")
                            .and_then(|s| s.strip_suffix("__"))
                            .unwrap_or(&raw_name)
                            .to_string();
                        let mut args = Vec::new();
                        if self.eat_punct(Punct::LParen) {
                            let mut depth = 1usize;
                            let mut cur = String::new();
                            while !self.at_eof() && depth > 0 {
                                match self.peek().kind {
                                    TokenKind::Punct(Punct::LParen) => {
                                        depth += 1;
                                        cur.push('(');
                                        self.bump();
                                    }
                                    TokenKind::Punct(Punct::RParen) => {
                                        depth -= 1;
                                        if depth > 0 {
                                            cur.push(')');
                                        }
                                        self.bump();
                                    }
                                    TokenKind::Punct(Punct::Comma) if depth == 1 => {
                                        args.push(cur.trim().to_string());
                                        cur.clear();
                                        self.bump();
                                    }
                                    _ => {
                                        if !cur.is_empty() {
                                            cur.push(' ');
                                        }
                                        cur.push_str(&self.peek().to_pp_text());
                                        self.bump();
                                    }
                                }
                            }
                            if !cur.trim().is_empty() {
                                args.push(cur.trim().to_string());
                            }
                        }
                        out.push(Attribute {
                            name: clean_name,
                            args,
                            span: attr_sp,
                        });
                    }
                    self.expect_punct(Punct::RParen)?;
                    self.expect_punct(Punct::RParen)?;
                    let _ = sp;
                }
                TokenKind::Keyword(
                    kw @ (Keyword::KernelMustCheck
                    | Keyword::KernelAlwaysInline
                    | Keyword::KernelInit
                    | Keyword::KernelExit
                    | Keyword::KernelCold
                    | Keyword::KernelHot
                    | Keyword::KernelPacked
                    | Keyword::KernelReadMostly
                    | Keyword::KernelMaybeUnused
                    | Keyword::KernelAsmlinkage),
                ) => {
                    let sp = self.span();
                    self.bump();
                    out.push(Attribute {
                        name: kw.as_str().to_string(),
                        args: Vec::new(),
                        span: sp,
                    });
                }
                _ => break,
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Top-level external declarations
    // -----------------------------------------------------------------------

    fn parse_external_decl(&mut self) -> Result<ExternalDecl, ParseError> {
        let sp = self.span();
        if let TokenKind::Pragma(raw) = self.peek().kind.clone() {
            self.bump();
            return Ok(ExternalDecl::Pragma(PragmaDirective::from_raw(raw, sp)));
        }
        if self.eat_punct(Punct::Semi) {
            return Ok(ExternalDecl::Empty(sp));
        }
        if self.at_kw(Keyword::StaticAssert) || self.at_kw(Keyword::StaticAssertLower) {
            let (cond, message) = self.parse_static_assert()?;
            return Ok(ExternalDecl::StaticAssert {
                cond,
                message,
                span: sp,
            });
        }
        if matches!(self.peek().kind, TokenKind::Keyword(kw) if kw.is_asm()) {
            let asm = self.parse_asm_stmt()?;
            return Ok(ExternalDecl::TopLevelAsm {
                template: asm.template,
                span: asm.span,
            });
        }

        let spec = self.parse_decl_spec()?;

        // Tag-only declaration (`struct Foo { int x; };`)
        if self.eat_punct(Punct::Semi) {
            return Ok(ExternalDecl::Declaration(Declaration {
                spec,
                declarators: Vec::new(),
                span: sp,
            }));
        }

        let first_decl = self.parse_declarator(false)?;
        let first_ty = apply_declarator_wrappers(spec.base_type.clone(), &first_decl.wrappers);

        // Function definition: declarator yields `CType::Function` followed by `{` (or K&R param decls + `{`).
        if let CType::Function {
            ret,
            params,
            is_variadic,
        } = &first_ty
        {
            if self.at_punct(Punct::LBrace) {
                let func_name = first_decl.name.unwrap_or_else(|| "__anon_fn".to_string());
                self.push_scope();
                let body = self.parse_compound_stmt()?;
                self.pop_scope();
                return Ok(ExternalDecl::FunctionDef(FunctionDef {
                    name: func_name,
                    spec,
                    return_type: (**ret).clone(),
                    params: params.clone(),
                    is_variadic: *is_variadic,
                    body,
                    span: sp,
                }));
            }
        }

        // Otherwise standard declaration (possibly comma-separated list of init-declarators)
        let mut declarators = Vec::new();
        let is_typedef = spec.storage == Some(StorageClass::Typedef);

        let first_name = first_decl.name.unwrap_or_default();
        if is_typedef && !first_name.is_empty() {
            self.register_typedef(&first_name);
        } else if !first_name.is_empty() {
            self.register_var(&first_name);
        }
        let first_init = if self.eat_punct(Punct::Eq) {
            Some(self.parse_initializer()?)
        } else {
            None
        };
        let mut first_attrs = first_decl.attrs;
        self.parse_attributes(&mut first_attrs)?;
        // Support GCC `asm("symbol")` alias suffix on declarations
        if matches!(self.peek().kind, TokenKind::Keyword(kw) if kw.is_asm()) {
            self.skip_asm_label()?;
        }
        declarators.push(InitDeclarator {
            name: first_name,
            ty: first_ty,
            init: first_init,
            attributes: first_attrs,
            span: first_decl.span,
        });

        while self.eat_punct(Punct::Comma) {
            let decl = self.parse_declarator(false)?;
            let ty = apply_declarator_wrappers(spec.base_type.clone(), &decl.wrappers);
            let name = decl.name.unwrap_or_default();
            if is_typedef && !name.is_empty() {
                self.register_typedef(&name);
            } else if !name.is_empty() {
                self.register_var(&name);
            }
            let init = if self.eat_punct(Punct::Eq) {
                Some(self.parse_initializer()?)
            } else {
                None
            };
            let mut attrs = decl.attrs;
            self.parse_attributes(&mut attrs)?;
            declarators.push(InitDeclarator {
                name,
                ty,
                init,
                attributes: attrs,
                span: decl.span,
            });
        }

        self.expect_punct(Punct::Semi)?;
        Ok(ExternalDecl::Declaration(Declaration {
            spec,
            declarators,
            span: sp,
        }))
    }

    fn skip_asm_label(&mut self) -> Result<(), ParseError> {
        self.bump(); // asm
        self.expect_punct(Punct::LParen)?;
        while !self.at_eof() && !self.at_punct(Punct::RParen) {
            self.bump();
        }
        self.expect_punct(Punct::RParen)?;
        Ok(())
    }

    fn parse_static_assert(&mut self) -> Result<(Expr, Option<String>), ParseError> {
        self.bump(); // _Static_assert / static_assert
        self.expect_punct(Punct::LParen)?;
        let cond = self.parse_assign_expr()?;
        let msg = if self.eat_punct(Punct::Comma) {
            let s = self.parse_concat_string()?;
            Some(String::from_utf8_lossy(&s.0).into_owned())
        } else {
            None
        };
        self.expect_punct(Punct::RParen)?;
        let _ = self.eat_punct(Punct::Semi);
        Ok((cond, msg))
    }

    // -----------------------------------------------------------------------
    // Declaration specifiers & types
    // -----------------------------------------------------------------------

    fn is_type_or_decl_start(&self) -> bool {
        match &self.peek().kind {
            TokenKind::Keyword(kw) => {
                matches!(
                    kw,
                    Keyword::Auto
                        | Keyword::Register
                        | Keyword::Static
                        | Keyword::Extern
                        | Keyword::Typedef
                        | Keyword::ThreadLocal
                        | Keyword::ThreadLocalLower
                        | Keyword::GnuThread
                        | Keyword::Constexpr
                        | Keyword::Inline
                        | Keyword::GnuInline
                        | Keyword::GnuInline2
                        | Keyword::Noreturn
                        | Keyword::Alignas
                        | Keyword::AlignasLower
                        | Keyword::Void
                        | Keyword::Bool
                        | Keyword::BoolLower
                        | Keyword::Char
                        | Keyword::Short
                        | Keyword::Int
                        | Keyword::Long
                        | Keyword::Signed
                        | Keyword::GnuSigned
                        | Keyword::GnuSigned2
                        | Keyword::Unsigned
                        | Keyword::Float
                        | Keyword::Double
                        | Keyword::Int128
                        | Keyword::Float16
                        | Keyword::Float32
                        | Keyword::Float64
                        | Keyword::Float128
                        | Keyword::Float80
                        | Keyword::GnuFloat128
                        | Keyword::Bf16
                        | Keyword::Decimal32
                        | Keyword::Decimal64
                        | Keyword::Decimal128
                        | Keyword::BitInt
                        | Keyword::Complex
                        | Keyword::GnuComplex
                        | Keyword::GnuComplex2
                        | Keyword::Imaginary
                        | Keyword::Struct
                        | Keyword::Union
                        | Keyword::Enum
                        | Keyword::Typeof
                        | Keyword::TypeofUnqual
                        | Keyword::GnuTypeof
                        | Keyword::GnuTypeof2
                        | Keyword::AutoType
                        | Keyword::BuiltinVaList
                        | Keyword::Attribute
                        | Keyword::Attribute2
                        | Keyword::Extension
                        | Keyword::KernelMustCheck
                        | Keyword::KernelAlwaysInline
                        | Keyword::KernelInit
                        | Keyword::KernelExit
                        | Keyword::KernelCold
                        | Keyword::KernelHot
                        | Keyword::KernelPacked
                        | Keyword::KernelReadMostly
                        | Keyword::KernelMaybeUnused
                        | Keyword::KernelAsmlinkage
                ) || kw.is_qualifier()
            }
            TokenKind::Ident(name) => self.is_typedef_name(name),
            _ => false,
        }
    }

    fn parse_decl_spec(&mut self) -> Result<DeclSpec, ParseError> {
        let mut spec = DeclSpec::default();
        let mut quals = TypeQuals::default();

        let mut saw_void = false;
        let mut saw_bool = false;
        let mut saw_char = false;
        let mut saw_short = false;
        let mut saw_int = false;
        let mut long_count = 0u8;
        let mut saw_int128 = false;
        let mut saw_signed = false;
        let mut saw_unsigned = false;
        let mut saw_float = false;
        let mut saw_double = false;
        let mut saw_complex = false;
        let mut explicit_type: Option<CType> = None;

        loop {
            self.parse_attributes(&mut spec.attributes)?;
            match &self.peek().kind {
                TokenKind::Keyword(Keyword::Typedef) => {
                    spec.storage = Some(StorageClass::Typedef);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Extern) => {
                    spec.storage = Some(StorageClass::Extern);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Static) => {
                    spec.storage = Some(StorageClass::Static);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Auto) => {
                    spec.storage = Some(StorageClass::Auto);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Register) => {
                    spec.storage = Some(StorageClass::Register);
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::ThreadLocal | Keyword::ThreadLocalLower | Keyword::GnuThread,
                ) => {
                    spec.storage = Some(StorageClass::ThreadLocal);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Constexpr) => {
                    quals.is_const = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Inline | Keyword::GnuInline | Keyword::GnuInline2) => {
                    spec.is_inline = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Noreturn) => {
                    spec.is_noreturn = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Alignas | Keyword::AlignasLower) => {
                    self.bump();
                    self.expect_punct(Punct::LParen)?;
                    if self.is_type_or_decl_start() {
                        let _ = self.parse_type_name()?;
                        spec.align_as = Some(8);
                    } else {
                        let e = self.parse_assign_expr()?;
                        if let ExprKind::IntLit { value, .. } = e.kind {
                            spec.align_as = Some(value as u32);
                        }
                    }
                    self.expect_punct(Punct::RParen)?;
                }
                TokenKind::Keyword(Keyword::Const | Keyword::GnuConst | Keyword::GnuConst2) => {
                    quals.is_const = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Volatile | Keyword::GnuVolatile | Keyword::GnuVolatile2,
                ) => {
                    quals.is_volatile = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Restrict | Keyword::GnuRestrict | Keyword::GnuRestrict2,
                ) => {
                    quals.is_restrict = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Atomic) => {
                    self.bump();
                    if self.eat_punct(Punct::LParen) {
                        let inner = self.parse_type_name()?;
                        self.expect_punct(Punct::RParen)?;
                        explicit_type = Some(inner);
                    }
                    quals.is_atomic = true;
                }
                TokenKind::Keyword(Keyword::KernelUser) => {
                    quals.kernel_user = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelSpace) => {
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelIomem) => {
                    quals.kernel_iomem = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelForce) => {
                    quals.kernel_force = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelBitwise) => {
                    quals.kernel_bitwise = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelRcu) => {
                    quals.kernel_rcu = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelPercpu) => {
                    quals.kernel_percpu = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Void) => {
                    saw_void = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Bool | Keyword::BoolLower) => {
                    saw_bool = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Char) => {
                    saw_char = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Short) => {
                    saw_short = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Int) => {
                    saw_int = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Long) => {
                    long_count = long_count.saturating_add(1);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Int128) => {
                    saw_int128 = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Signed | Keyword::GnuSigned | Keyword::GnuSigned2) => {
                    saw_signed = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Unsigned) => {
                    saw_unsigned = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Float
                    | Keyword::Float16
                    | Keyword::Float32
                    | Keyword::Bf16
                    | Keyword::Decimal32,
                ) => {
                    saw_float = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Double
                    | Keyword::Float64
                    | Keyword::Float128
                    | Keyword::Float80
                    | Keyword::GnuFloat128
                    | Keyword::Decimal64
                    | Keyword::Decimal128,
                ) => {
                    saw_double = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Complex
                    | Keyword::GnuComplex
                    | Keyword::GnuComplex2
                    | Keyword::Imaginary,
                ) => {
                    saw_complex = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::BitInt) => {
                    self.bump();
                    self.expect_punct(Punct::LParen)?;
                    let _ = self.parse_assign_expr()?;
                    self.expect_punct(Punct::RParen)?;
                    saw_int = true;
                }
                TokenKind::Keyword(Keyword::BuiltinVaList) => {
                    explicit_type = Some(CType::VaList);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::AutoType) => {
                    explicit_type = Some(CType::Int);
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Struct | Keyword::Union) => {
                    let is_union = self.at_kw(Keyword::Union);
                    let rec = self.parse_record_spec(is_union)?;
                    explicit_type = Some(if is_union {
                        CType::Union(rec)
                    } else {
                        CType::Struct(rec)
                    });
                }
                TokenKind::Keyword(Keyword::Enum) => {
                    let en = self.parse_enum_spec()?;
                    explicit_type = Some(CType::Enum(en));
                }
                TokenKind::Keyword(
                    Keyword::Typeof
                    | Keyword::TypeofUnqual
                    | Keyword::GnuTypeof
                    | Keyword::GnuTypeof2,
                ) => {
                    self.bump();
                    self.expect_punct(Punct::LParen)?;
                    let ty = if self.is_type_or_decl_start() {
                        self.parse_type_name()?
                    } else {
                        CType::TypeofExpr(Box::new(self.parse_expr()?))
                    };
                    self.expect_punct(Punct::RParen)?;
                    explicit_type = Some(ty);
                }
                TokenKind::Ident(name)
                    if explicit_type.is_none()
                        && !saw_void
                        && !saw_bool
                        && !saw_char
                        && !saw_short
                        && !saw_int
                        && long_count == 0
                        && !saw_int128
                        && !saw_signed
                        && !saw_unsigned
                        && !saw_float
                        && !saw_double
                        && self.is_typedef_name(name) =>
                {
                    let td = name.clone();
                    self.bump();
                    explicit_type = Some(CType::TypedefName(td));
                }
                _ => break,
            }
        }

        for attr in &spec.attributes {
            if attr.name == "noreturn" {
                spec.is_noreturn = true;
            }
            if attr.name == "always_inline" || attr.name == "__always_inline" {
                spec.is_inline = true;
            }
        }

        let mut base = if let Some(ty) = explicit_type {
            ty
        } else if saw_void {
            CType::Void
        } else if saw_bool {
            CType::Bool
        } else if saw_float {
            CType::Float
        } else if saw_double {
            if long_count >= 1 {
                CType::LongDouble
            } else {
                CType::Double
            }
        } else if saw_char {
            if saw_unsigned {
                CType::UChar
            } else if saw_signed {
                CType::SChar
            } else {
                CType::Char
            }
        } else if saw_short {
            if saw_unsigned {
                CType::UShort
            } else {
                CType::Short
            }
        } else if saw_int128 {
            if saw_unsigned {
                CType::UInt128
            } else {
                CType::Int128
            }
        } else if long_count >= 2 {
            if saw_unsigned {
                CType::ULongLong
            } else {
                CType::LongLong
            }
        } else if long_count == 1 {
            if saw_unsigned {
                CType::ULong
            } else {
                CType::Long
            }
        } else if saw_unsigned {
            CType::UInt
        } else {
            CType::Int
        };

        if saw_complex {
            base = CType::Complex(Box::new(base));
        }

        spec.base_type = base.with_quals(quals);
        Ok(spec)
    }

    fn parse_record_spec(&mut self, _is_union: bool) -> Result<RecordDef, ParseError> {
        let sp = self.span();
        self.bump(); // struct / union
        let mut attrs = Vec::new();
        self.parse_attributes(&mut attrs)?;
        let tag = match &self.peek().kind {
            TokenKind::Ident(name) => {
                let t = name.clone();
                self.bump();
                Some(t)
            }
            _ => None,
        };
        self.parse_attributes(&mut attrs)?;

        let fields = if self.eat_punct(Punct::LBrace) {
            let mut flds = Vec::new();
            while !self.at_eof() && !self.at_punct(Punct::RBrace) {
                if self.eat_punct(Punct::Semi) {
                    continue;
                }
                if self.at_kw(Keyword::StaticAssert) || self.at_kw(Keyword::StaticAssertLower) {
                    let _ = self.parse_static_assert()?;
                    continue;
                }
                if let TokenKind::Pragma(_) = self.peek().kind {
                    self.bump();
                    continue;
                }
                let fspec = self.parse_decl_spec()?;
                if self.eat_punct(Punct::Semi) {
                    // Anonymous nested struct/union member
                    flds.push(RecordField {
                        name: None,
                        ty: fspec.base_type,
                        bitfield: None,
                        span: self.span(),
                    });
                    continue;
                }
                loop {
                    let fsp = self.span();
                    let (name, ty) = if self.at_punct(Punct::Colon) {
                        (None, fspec.base_type.clone())
                    } else {
                        let d = self.parse_declarator(false)?;
                        let t = apply_declarator_wrappers(fspec.base_type.clone(), &d.wrappers);
                        (d.name, t)
                    };
                    let bitfield = if self.eat_punct(Punct::Colon) {
                        Some(self.parse_ternary_expr()?)
                    } else {
                        None
                    };
                    let mut fattrs = Vec::new();
                    self.parse_attributes(&mut fattrs)?;
                    flds.push(RecordField {
                        name,
                        ty,
                        bitfield,
                        span: fsp,
                    });
                    if !self.eat_punct(Punct::Comma) {
                        break;
                    }
                }
                self.expect_punct(Punct::Semi)?;
            }
            self.expect_punct(Punct::RBrace)?;
            self.parse_attributes(&mut attrs)?;
            Some(flds)
        } else {
            None
        };

        let is_packed = attrs
            .iter()
            .any(|a| a.name == "packed" || a.name == "__packed");
        Ok(RecordDef {
            tag,
            fields,
            is_packed,
            span: sp,
        })
    }

    fn parse_enum_spec(&mut self) -> Result<EnumDef, ParseError> {
        let sp = self.span();
        self.bump(); // enum
        let mut attrs = Vec::new();
        self.parse_attributes(&mut attrs)?;
        let tag = match &self.peek().kind {
            TokenKind::Ident(name) => {
                let t = name.clone();
                self.bump();
                Some(t)
            }
            _ => None,
        };
        let variants = if self.eat_punct(Punct::LBrace) {
            let mut vars = Vec::new();
            while !self.at_eof() && !self.at_punct(Punct::RBrace) {
                let vsp = self.span();
                let name = self.parse_ident_name()?;
                let mut vattrs = Vec::new();
                self.parse_attributes(&mut vattrs)?;
                let value = if self.eat_punct(Punct::Eq) {
                    Some(self.parse_assign_expr()?)
                } else {
                    None
                };
                vars.push(EnumVariant {
                    name,
                    value,
                    span: vsp,
                });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
            self.expect_punct(Punct::RBrace)?;
            Some(vars)
        } else {
            None
        };
        Ok(EnumDef {
            tag,
            variants,
            span: sp,
        })
    }

    // -----------------------------------------------------------------------
    // Declarators & type names (handles nested pointers, arrays, fn pointers)
    // -----------------------------------------------------------------------

    fn parse_pointer_quals(&mut self) -> Result<TypeQuals, ParseError> {
        let mut q = TypeQuals::default();
        let mut dummy_attrs = Vec::new();
        loop {
            self.parse_attributes(&mut dummy_attrs)?;
            match self.peek().kind {
                TokenKind::Keyword(Keyword::Const | Keyword::GnuConst | Keyword::GnuConst2) => {
                    q.is_const = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Volatile | Keyword::GnuVolatile | Keyword::GnuVolatile2,
                ) => {
                    q.is_volatile = true;
                    self.bump();
                }
                TokenKind::Keyword(
                    Keyword::Restrict | Keyword::GnuRestrict | Keyword::GnuRestrict2,
                ) => {
                    q.is_restrict = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Atomic) => {
                    q.is_atomic = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelUser) => {
                    q.kernel_user = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelSpace) => {
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelIomem) => {
                    q.kernel_iomem = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelForce) => {
                    q.kernel_force = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelBitwise) => {
                    q.kernel_bitwise = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelRcu) => {
                    q.kernel_rcu = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::KernelPercpu) => {
                    q.kernel_percpu = true;
                    self.bump();
                }
                _ => break,
            }
        }
        Ok(q)
    }

    fn parse_declarator(&mut self, allow_abstract: bool) -> Result<ParsedDeclarator, ParseError> {
        let sp = self.span();
        let mut attrs = Vec::new();
        self.parse_attributes(&mut attrs)?;

        // Collect leading pointer prefixes `* quals`
        let mut ptrs = Vec::new();
        while self.eat_punct(Punct::Star) {
            let pq = self.parse_pointer_quals()?;
            ptrs.push(DeclSuffix::Pointer(pq));
        }

        // Direct declarator core: `(inner_decl)` or `ident` or abstract empty
        let (mut inner_name, mut inner_wrappers) =
            if self.at_punct(Punct::LParen) && self.is_grouped_declarator(allow_abstract) {
                self.bump(); // `(`
                let inner = self.parse_declarator(allow_abstract)?;
                self.expect_punct(Punct::RParen)?;
                attrs.extend(inner.attrs);
                (inner.name, inner.wrappers)
            } else if let TokenKind::Ident(s) = &self.peek().kind {
                if !allow_abstract || !self.is_typedef_name(s) {
                    let name = s.clone();
                    self.bump();
                    (Some(name), Vec::new())
                } else {
                    (None, Vec::new())
                }
            } else if matches!(
                self.peek().kind,
                TokenKind::Keyword(
                    Keyword::Nullptr
                        | Keyword::AlignasLower
                        | Keyword::AlignofLower
                        | Keyword::ThreadLocalLower
                        | Keyword::Constexpr
                )
            ) {
                // In ISO C11/C17, C23 keywords such as `nullptr` are valid ordinary identifiers.
                let name = self.peek().to_pp_text();
                self.bump();
                (Some(name), Vec::new())
            } else {
                (None, Vec::new())
            };

        // Direct declarator suffixes: `[size]` and `(params...)`
        let mut suffixes = Vec::new();
        loop {
            if self.eat_punct(Punct::LBracket) {
                // Skip optional C99 `static` / type qualifiers inside array parameter brackets
                while matches!(self.peek().kind, TokenKind::Keyword(Keyword::Static))
                    || matches!(self.peek().kind, TokenKind::Keyword(kw) if kw.is_qualifier())
                {
                    self.bump();
                }
                let size = if self.eat_punct(Punct::RBracket) {
                    ArraySize::Incomplete
                } else if self.eat_punct(Punct::Star) {
                    self.expect_punct(Punct::RBracket)?;
                    ArraySize::Incomplete
                } else {
                    let e = self.parse_assign_expr()?;
                    self.expect_punct(Punct::RBracket)?;
                    if let Some(val) = eval_const_int_expr(&e) {
                        ArraySize::Fixed(val.max(0) as u64)
                    } else {
                        ArraySize::Expr(Box::new(e))
                    }
                };
                suffixes.push(DeclSuffix::Array(size));
            } else if self.eat_punct(Punct::LParen) {
                let (params, is_variadic) = self.parse_param_list()?;
                self.expect_punct(Punct::RParen)?;
                suffixes.push(DeclSuffix::Function {
                    params,
                    is_variadic,
                });
            } else {
                break;
            }
        }
        self.parse_attributes(&mut attrs)?;

        // Combine in inside-out derivation order:
        // inner_wrappers apply closest to identifier, then suffixes, then outer pointers.
        // Because `apply_declarator_wrappers` folds right-to-left (outermost to innermost),
        // we store `[inner_wrappers..., suffixes..., ptrs (reversed)...]`.
        inner_wrappers.extend(suffixes);
        ptrs.reverse();
        inner_wrappers.extend(ptrs);

        if inner_name.is_none() && !allow_abstract {
            // Permit parameter-style abstract fallback inside ambiguous contexts cleanly.
            inner_name = None;
        }

        Ok(ParsedDeclarator {
            name: inner_name,
            wrappers: inner_wrappers,
            attrs,
            span: sp,
        })
    }

    fn is_grouped_declarator(&self, _allow_abstract: bool) -> bool {
        let next = self.peek_nth(1);
        match &next.kind {
            TokenKind::Punct(Punct::RParen) => false, // Empty param list `()`
            TokenKind::Punct(Punct::Star | Punct::LBracket | Punct::LParen) => true,
            TokenKind::Keyword(Keyword::Attribute | Keyword::Attribute2) => true,
            TokenKind::Ident(s) => !self.is_typedef_name(s),
            _ => false,
        }
    }

    fn parse_param_list(&mut self) -> Result<(Vec<ParamDecl>, bool), ParseError> {
        let mut params = Vec::new();
        let mut is_variadic = false;

        if self.at_punct(Punct::RParen) {
            return Ok((params, false));
        }

        loop {
            if self.eat_punct(Punct::Ellipsis) {
                is_variadic = true;
                break;
            }
            let psp = self.span();
            let pspec = self.parse_decl_spec()?;
            let decl = self.parse_declarator(true)?;
            let ty = apply_declarator_wrappers(pspec.base_type, &decl.wrappers);
            params.push(ParamDecl {
                name: decl.name,
                ty,
                span: psp,
            });
            if !self.eat_punct(Punct::Comma) {
                break;
            }
        }

        // Single `(void)` parameter list means 0 parameters in C.
        if params.len() == 1
            && params[0].name.is_none()
            && matches!(params[0].ty.unqualified(), CType::Void)
            && !is_variadic
        {
            params.clear();
        }

        Ok((params, is_variadic))
    }

    fn parse_type_name(&mut self) -> Result<CType, ParseError> {
        let spec = self.parse_decl_spec()?;
        let decl = self.parse_declarator(true)?;
        Ok(apply_declarator_wrappers(spec.base_type, &decl.wrappers))
    }

    // -----------------------------------------------------------------------
    // Initializers
    // -----------------------------------------------------------------------

    fn parse_initializer(&mut self) -> Result<Initializer, ParseError> {
        if self.eat_punct(Punct::LBrace) {
            let mut items = Vec::new();
            while !self.at_eof() && !self.at_punct(Punct::RBrace) {
                let mut designators = Vec::new();
                while self.at_punct(Punct::LBracket) || self.at_punct(Punct::Dot) {
                    if self.eat_punct(Punct::LBracket) {
                        let lo = self.parse_ternary_expr()?;
                        let hi = if self.eat_punct(Punct::Ellipsis) {
                            Some(self.parse_ternary_expr()?)
                        } else {
                            None
                        };
                        self.expect_punct(Punct::RBracket)?;
                        designators.push(Designator::Index(lo, hi));
                    } else if self.eat_punct(Punct::Dot) {
                        let field = self.parse_ident_name()?;
                        designators.push(Designator::Field(field));
                    }
                }
                if !designators.is_empty() {
                    let _ = self.eat_punct(Punct::Eq);
                }
                let init = self.parse_initializer()?;
                items.push(InitializerItem { designators, init });
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
            }
            self.expect_punct(Punct::RBrace)?;
            Ok(Initializer::List(items))
        } else {
            Ok(Initializer::Expr(self.parse_assign_expr()?))
        }
    }

    // -----------------------------------------------------------------------
    // Statements
    // -----------------------------------------------------------------------

    fn parse_compound_stmt(&mut self) -> Result<Stmt, ParseError> {
        let sp = self.expect_punct(Punct::LBrace)?;
        self.push_scope();
        let mut items = Vec::new();
        while !self.at_eof() && !self.at_punct(Punct::RBrace) {
            items.push(self.parse_block_item()?);
        }
        self.expect_punct(Punct::RBrace)?;
        self.pop_scope();
        Ok(Stmt::Compound { items, span: sp })
    }

    fn parse_block_item(&mut self) -> Result<BlockItem, ParseError> {
        let sp = self.span();
        if let TokenKind::Pragma(raw) = self.peek().kind.clone() {
            self.bump();
            return Ok(BlockItem::Stmt(Stmt::Pragma(PragmaDirective::from_raw(
                raw, sp,
            ))));
        }
        if self.at_kw(Keyword::StaticAssert) || self.at_kw(Keyword::StaticAssertLower) {
            let (cond, message) = self.parse_static_assert()?;
            return Ok(BlockItem::StaticAssert {
                cond,
                message,
                span: sp,
            });
        }
        if self.at_kw(Keyword::GnuLabel) {
            // GNU `__label__ l1, l2;`
            self.bump();
            while !self.at_eof() && !self.eat_punct(Punct::Semi) {
                self.bump();
            }
            return Ok(BlockItem::Stmt(Stmt::Expr {
                expr: None,
                span: sp,
            }));
        }

        // Careful: a label `typedef_name:` is a labeled statement, not a declaration.
        let is_label = matches!(self.peek().kind, TokenKind::Ident(_))
            && self.peek_nth(1).kind == TokenKind::Punct(Punct::Colon);

        if !is_label && self.is_type_or_decl_start() {
            let decl = self.parse_local_declaration()?;
            return Ok(BlockItem::Decl(decl));
        }

        Ok(BlockItem::Stmt(self.parse_stmt()?))
    }

    fn parse_local_declaration(&mut self) -> Result<Declaration, ParseError> {
        let sp = self.span();
        let spec = self.parse_decl_spec()?;
        if self.eat_punct(Punct::Semi) {
            return Ok(Declaration {
                spec,
                declarators: Vec::new(),
                span: sp,
            });
        }
        let is_typedef = spec.storage == Some(StorageClass::Typedef);
        let mut declarators = Vec::new();
        loop {
            let decl = self.parse_declarator(false)?;
            let ty = apply_declarator_wrappers(spec.base_type.clone(), &decl.wrappers);
            let name = decl.name.unwrap_or_default();
            if is_typedef && !name.is_empty() {
                self.register_typedef(&name);
            } else if !name.is_empty() {
                self.register_var(&name);
            }
            let init = if self.eat_punct(Punct::Eq) {
                Some(self.parse_initializer()?)
            } else {
                None
            };
            let mut attrs = decl.attrs;
            self.parse_attributes(&mut attrs)?;
            declarators.push(InitDeclarator {
                name,
                ty,
                init,
                attributes: attrs,
                span: decl.span,
            });
            if !self.eat_punct(Punct::Comma) {
                break;
            }
        }
        self.expect_punct(Punct::Semi)?;
        Ok(Declaration {
            spec,
            declarators,
            span: sp,
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let sp = self.span();
        if let TokenKind::Pragma(raw) = self.peek().kind.clone() {
            self.bump();
            return Ok(Stmt::Pragma(PragmaDirective::from_raw(raw, sp)));
        }
        if self.at_punct(Punct::LBrace) {
            return self.parse_compound_stmt();
        }
        if self.eat_punct(Punct::Semi) {
            return Ok(Stmt::Expr {
                expr: None,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::If) {
            self.expect_punct(Punct::LParen)?;
            let cond = self.parse_expr()?;
            self.expect_punct(Punct::RParen)?;
            let then_branch = Box::new(self.parse_stmt()?);
            let else_branch = if self.eat_kw(Keyword::Else) {
                Some(Box::new(self.parse_stmt()?))
            } else {
                None
            };
            return Ok(Stmt::If {
                cond,
                then_branch,
                else_branch,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::Switch) {
            self.expect_punct(Punct::LParen)?;
            let expr = self.parse_expr()?;
            self.expect_punct(Punct::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Stmt::Switch {
                expr,
                body,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::Case) {
            let low = self.parse_ternary_expr()?;
            let high = if self.eat_punct(Punct::Ellipsis) {
                Some(self.parse_ternary_expr()?)
            } else {
                None
            };
            self.expect_punct(Punct::Colon)?;
            let stmt = Box::new(self.parse_stmt()?);
            return Ok(Stmt::Case {
                low,
                high,
                stmt,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::Default) {
            self.expect_punct(Punct::Colon)?;
            let stmt = Box::new(self.parse_stmt()?);
            return Ok(Stmt::Default { stmt, span: sp });
        }
        if self.eat_kw(Keyword::While) {
            self.expect_punct(Punct::LParen)?;
            let cond = self.parse_expr()?;
            self.expect_punct(Punct::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Stmt::While {
                cond,
                body,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::Do) {
            let body = Box::new(self.parse_stmt()?);
            if !self.eat_kw(Keyword::While) {
                return Err(ParseError {
                    message: "expected `while` after `do` body".to_string(),
                    span: self.span(),
                });
            }
            self.expect_punct(Punct::LParen)?;
            let cond = self.parse_expr()?;
            self.expect_punct(Punct::RParen)?;
            self.expect_punct(Punct::Semi)?;
            return Ok(Stmt::DoWhile {
                body,
                cond,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::For) {
            self.expect_punct(Punct::LParen)?;
            self.push_scope();
            let init = if self.eat_punct(Punct::Semi) {
                None
            } else if self.is_type_or_decl_start() {
                let d = self.parse_local_declaration()?;
                Some(Box::new(ForInit::Decl(d)))
            } else {
                let e = self.parse_expr()?;
                self.expect_punct(Punct::Semi)?;
                Some(Box::new(ForInit::Expr(e)))
            };
            let cond = if self.at_punct(Punct::Semi) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.expect_punct(Punct::Semi)?;
            let step = if self.at_punct(Punct::RParen) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.expect_punct(Punct::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            self.pop_scope();
            return Ok(Stmt::For {
                init,
                cond,
                step,
                body,
                span: sp,
            });
        }
        if self.eat_kw(Keyword::Goto) {
            if self.eat_punct(Punct::Star) {
                let target = self.parse_expr()?;
                self.expect_punct(Punct::Semi)?;
                return Ok(Stmt::ComputedGoto { target, span: sp });
            }
            let label = self.parse_ident_name()?;
            self.expect_punct(Punct::Semi)?;
            return Ok(Stmt::Goto { label, span: sp });
        }
        if self.eat_kw(Keyword::Break) {
            self.expect_punct(Punct::Semi)?;
            return Ok(Stmt::Break(sp));
        }
        if self.eat_kw(Keyword::Continue) {
            self.expect_punct(Punct::Semi)?;
            return Ok(Stmt::Continue(sp));
        }
        if self.eat_kw(Keyword::Return) {
            let value = if self.at_punct(Punct::Semi) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.expect_punct(Punct::Semi)?;
            return Ok(Stmt::Return { value, span: sp });
        }
        if matches!(self.peek().kind, TokenKind::Keyword(kw) if kw.is_asm()) {
            return Ok(Stmt::Asm(self.parse_asm_stmt()?));
        }

        // Labeled statement `ident: stmt`
        if let TokenKind::Ident(name) = self.peek().kind.clone() {
            if self.peek_nth(1).kind == TokenKind::Punct(Punct::Colon) {
                self.bump();
                self.bump();
                let mut lattrs = Vec::new();
                self.parse_attributes(&mut lattrs)?;
                let stmt = if self.at_punct(Punct::RBrace) {
                    Stmt::Expr {
                        expr: None,
                        span: self.span(),
                    }
                } else {
                    self.parse_stmt()?
                };
                return Ok(Stmt::Label {
                    name,
                    stmt: Box::new(stmt),
                    span: sp,
                });
            }
        }

        let expr = self.parse_expr()?;
        self.expect_punct(Punct::Semi)?;
        Ok(Stmt::Expr {
            expr: Some(expr),
            span: sp,
        })
    }

    fn parse_asm_stmt(&mut self) -> Result<AsmStmt, ParseError> {
        let sp = self.span();
        self.bump(); // asm / __asm / __asm__
        let mut is_volatile = false;
        let mut is_inline = false;
        let mut is_goto = false;
        loop {
            match self.peek().kind {
                TokenKind::Keyword(
                    Keyword::Volatile | Keyword::GnuVolatile | Keyword::GnuVolatile2,
                ) => {
                    is_volatile = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Inline | Keyword::GnuInline | Keyword::GnuInline2) => {
                    is_inline = true;
                    self.bump();
                }
                TokenKind::Keyword(Keyword::Goto) => {
                    is_goto = true;
                    self.bump();
                }
                _ => break,
            }
        }
        self.expect_punct(Punct::LParen)?;
        let (tpl_bytes, _) = self.parse_concat_string()?;
        let template = String::from_utf8_lossy(&tpl_bytes).into_owned();

        let mut outputs = Vec::new();
        let mut inputs = Vec::new();
        let mut clobbers = Vec::new();
        let mut goto_labels = Vec::new();

        if self.eat_punct(Punct::Colon) {
            outputs = self.parse_asm_operands()?;
            if self.eat_punct(Punct::Colon) {
                inputs = self.parse_asm_operands()?;
                if self.eat_punct(Punct::Colon) {
                    while !self.at_eof()
                        && !self.at_punct(Punct::Colon)
                        && !self.at_punct(Punct::RParen)
                    {
                        let (cb, _) = self.parse_concat_string()?;
                        clobbers.push(String::from_utf8_lossy(&cb).into_owned());
                        if !self.eat_punct(Punct::Comma) {
                            break;
                        }
                    }
                    if self.eat_punct(Punct::Colon) {
                        while !self.at_eof() && !self.at_punct(Punct::RParen) {
                            goto_labels.push(self.parse_ident_name()?);
                            if !self.eat_punct(Punct::Comma) {
                                break;
                            }
                        }
                    }
                }
            }
        }
        self.expect_punct(Punct::RParen)?;
        let _ = self.eat_punct(Punct::Semi);

        Ok(AsmStmt {
            is_volatile,
            is_inline,
            is_goto,
            template,
            outputs,
            inputs,
            clobbers,
            goto_labels,
            span: sp,
        })
    }

    fn parse_asm_operands(&mut self) -> Result<Vec<AsmOperand>, ParseError> {
        let mut ops = Vec::new();
        while !self.at_eof() && !self.at_punct(Punct::Colon) && !self.at_punct(Punct::RParen) {
            let symbolic_name = if self.eat_punct(Punct::LBracket) {
                let n = self.parse_ident_name()?;
                self.expect_punct(Punct::RBracket)?;
                Some(n)
            } else {
                None
            };
            let (cbytes, _) = self.parse_concat_string()?;
            let constraint = String::from_utf8_lossy(&cbytes).into_owned();
            self.expect_punct(Punct::LParen)?;
            let expr = self.parse_expr()?;
            self.expect_punct(Punct::RParen)?;
            ops.push(AsmOperand {
                symbolic_name,
                constraint,
                expr,
            });
            if !self.eat_punct(Punct::Comma) {
                break;
            }
        }
        Ok(ops)
    }

    // -----------------------------------------------------------------------
    // Expressions (all 14+ C11 precedence levels)
    // -----------------------------------------------------------------------

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_assign_expr()?;
        while self.eat_punct(Punct::Comma) {
            let rhs = self.parse_assign_expr()?;
            let sp = lhs.span;
            lhs = Expr {
                kind: ExprKind::Binary {
                    op: BinaryOp::Comma,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span: sp,
            };
        }
        Ok(lhs)
    }

    fn parse_assign_expr(&mut self) -> Result<Expr, ParseError> {
        let lhs = self.parse_ternary_expr()?;
        let op = match self.peek().kind {
            TokenKind::Punct(Punct::Eq) => Some(BinaryOp::Assign),
            TokenKind::Punct(Punct::PlusEq) => Some(BinaryOp::AddAssign),
            TokenKind::Punct(Punct::MinusEq) => Some(BinaryOp::SubAssign),
            TokenKind::Punct(Punct::StarEq) => Some(BinaryOp::MulAssign),
            TokenKind::Punct(Punct::SlashEq) => Some(BinaryOp::DivAssign),
            TokenKind::Punct(Punct::PercentEq) => Some(BinaryOp::RemAssign),
            TokenKind::Punct(Punct::ShlEq) => Some(BinaryOp::ShlAssign),
            TokenKind::Punct(Punct::ShrEq) => Some(BinaryOp::ShrAssign),
            TokenKind::Punct(Punct::AmpEq) => Some(BinaryOp::BitAndAssign),
            TokenKind::Punct(Punct::CaretEq) => Some(BinaryOp::BitXorAssign),
            TokenKind::Punct(Punct::PipeEq) => Some(BinaryOp::BitOrAssign),
            _ => None,
        };
        if let Some(assign_op) = op {
            let sp = lhs.span;
            self.bump();
            let rhs = self.parse_assign_expr()?; // Right-associative
            Ok(Expr {
                kind: ExprKind::Binary {
                    op: assign_op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span: sp,
            })
        } else {
            Ok(lhs)
        }
    }

    fn parse_ternary_expr(&mut self) -> Result<Expr, ParseError> {
        let cond = self.parse_binary_expr(1)?;
        if self.eat_punct(Punct::Question) {
            let sp = cond.span;
            let then_expr = if self.at_punct(Punct::Colon) {
                None // GNU Elvis `cond ?: else`
            } else {
                Some(Box::new(self.parse_expr()?))
            };
            self.expect_punct(Punct::Colon)?;
            let else_expr = self.parse_ternary_expr()?;
            Ok(Expr {
                kind: ExprKind::Conditional {
                    cond: Box::new(cond),
                    then_expr,
                    else_expr: Box::new(else_expr),
                },
                span: sp,
            })
        } else {
            Ok(cond)
        }
    }

    /// Pratt binary expression parser covering precedence levels 1 (`||`) through 10 (`* / %`).
    fn parse_binary_expr(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_cast_expr()?;
        loop {
            let Some((op, prec)) = peek_binary_op(&self.peek().kind) else {
                break;
            };
            if prec < min_prec {
                break;
            }
            let sp = lhs.span;
            self.bump();
            let rhs = self.parse_binary_expr(prec + 1)?;
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span: sp,
            };
        }
        Ok(lhs)
    }

    fn parse_cast_expr(&mut self) -> Result<Expr, ParseError> {
        let sp = self.span();
        if self.at_kw(Keyword::Extension) {
            self.bump();
            return self.parse_cast_expr();
        }
        if self.at_punct(Punct::LParen) && self.peek_is_type_cast() {
            let saved = self.pos;
            self.bump(); // `(`
            if let Ok(ty) = self.parse_type_name() {
                if self.eat_punct(Punct::RParen) {
                    if self.at_punct(Punct::LBrace) {
                        // C99/C11 compound literal `(Type){ ... }` followed by optional postfix ops
                        let init = Box::new(self.parse_initializer()?);
                        let base = Expr {
                            kind: ExprKind::CompoundLiteral { ty, init },
                            span: sp,
                        };
                        return self.parse_postfix_tail(base);
                    }
                    let expr = self.parse_cast_expr()?;
                    return Ok(Expr {
                        kind: ExprKind::Cast {
                            ty,
                            expr: Box::new(expr),
                        },
                        span: sp,
                    });
                }
            }
            self.pos = saved;
        }
        self.parse_unary_expr()
    }

    fn peek_is_type_cast(&self) -> bool {
        let next = self.peek_nth(1);
        match &next.kind {
            TokenKind::Keyword(kw) => {
                matches!(
                    kw,
                    Keyword::Void
                        | Keyword::Bool
                        | Keyword::BoolLower
                        | Keyword::Char
                        | Keyword::Short
                        | Keyword::Int
                        | Keyword::Long
                        | Keyword::Signed
                        | Keyword::GnuSigned
                        | Keyword::GnuSigned2
                        | Keyword::Unsigned
                        | Keyword::Float
                        | Keyword::Double
                        | Keyword::Int128
                        | Keyword::Float16
                        | Keyword::Float32
                        | Keyword::Float64
                        | Keyword::Float128
                        | Keyword::Float80
                        | Keyword::GnuFloat128
                        | Keyword::Complex
                        | Keyword::GnuComplex
                        | Keyword::GnuComplex2
                        | Keyword::Struct
                        | Keyword::Union
                        | Keyword::Enum
                        | Keyword::Typeof
                        | Keyword::TypeofUnqual
                        | Keyword::GnuTypeof
                        | Keyword::GnuTypeof2
                        | Keyword::BuiltinVaList
                ) || kw.is_qualifier()
            }
            TokenKind::Ident(s) => self.is_typedef_name(s),
            _ => false,
        }
    }

    fn parse_unary_expr(&mut self) -> Result<Expr, ParseError> {
        let sp = self.span();
        match self.peek().kind {
            TokenKind::Keyword(Keyword::Extension) => {
                self.bump();
                self.parse_unary_expr()
            }
            TokenKind::Punct(Punct::PlusPlus) => {
                self.bump();
                let operand = self.parse_unary_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::PreInc,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::MinusMinus) => {
                self.bump();
                let operand = self.parse_unary_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::PreDec,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::AmpAmp) => {
                // GNU label-as-value `&&label`
                self.bump();
                let label = self.parse_ident_name()?;
                Ok(Expr {
                    kind: ExprKind::LabelAddr(label),
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Amp) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::AddrOf,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Star) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Plus) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Plus,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Minus) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Tilde) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::BitNot,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::Bang) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::LogNot,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::GnuReal | Keyword::GnuReal2) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::RealPart,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::GnuImag | Keyword::GnuImag2) => {
                self.bump();
                let operand = self.parse_cast_expr()?;
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::ImagPart,
                        operand: Box::new(operand),
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::Sizeof) => {
                self.bump();
                if self.at_punct(Punct::LParen) && self.peek_is_type_cast() {
                    let saved = self.pos;
                    self.bump();
                    if let Ok(ty) = self.parse_type_name() {
                        if self.eat_punct(Punct::RParen) {
                            if self.at_punct(Punct::LBrace) {
                                // `sizeof (Type){...}` is sizeof(compound_literal)
                                let init = Box::new(self.parse_initializer()?);
                                let cl = Expr {
                                    kind: ExprKind::CompoundLiteral { ty, init },
                                    span: sp,
                                };
                                return Ok(Expr {
                                    kind: ExprKind::SizeofExpr(Box::new(cl)),
                                    span: sp,
                                });
                            }
                            return Ok(Expr {
                                kind: ExprKind::SizeofType(ty),
                                span: sp,
                            });
                        }
                    }
                    self.pos = saved;
                }
                let e = self.parse_unary_expr()?;
                Ok(Expr {
                    kind: ExprKind::SizeofExpr(Box::new(e)),
                    span: sp,
                })
            }
            TokenKind::Keyword(
                Keyword::Alignof
                | Keyword::AlignofLower
                | Keyword::GnuAlignof
                | Keyword::GnuAlignof2,
            ) => {
                self.bump();
                if self.at_punct(Punct::LParen) && self.peek_is_type_cast() {
                    self.bump();
                    let ty = self.parse_type_name()?;
                    self.expect_punct(Punct::RParen)?;
                    Ok(Expr {
                        kind: ExprKind::AlignofType(ty),
                        span: sp,
                    })
                } else {
                    let e = self.parse_unary_expr()?;
                    Ok(Expr {
                        kind: ExprKind::AlignofExpr(Box::new(e)),
                        span: sp,
                    })
                }
            }
            _ => self.parse_postfix_expr(),
        }
    }

    fn parse_postfix_expr(&mut self) -> Result<Expr, ParseError> {
        let base = self.parse_primary_expr()?;
        self.parse_postfix_tail(base)
    }

    fn parse_postfix_tail(&mut self, mut expr: Expr) -> Result<Expr, ParseError> {
        loop {
            let sp = expr.span;
            if self.eat_punct(Punct::LBracket) {
                let index = self.parse_expr()?;
                self.expect_punct(Punct::RBracket)?;
                expr = Expr {
                    kind: ExprKind::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    },
                    span: sp,
                };
            } else if self.eat_punct(Punct::LParen) {
                let mut args = Vec::new();
                if !self.at_punct(Punct::RParen) {
                    loop {
                        args.push(self.parse_assign_expr()?);
                        if !self.eat_punct(Punct::Comma) {
                            break;
                        }
                    }
                }
                self.expect_punct(Punct::RParen)?;
                expr = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    span: sp,
                };
            } else if self.eat_punct(Punct::Dot) {
                let field = self.parse_member_name()?;
                expr = Expr {
                    kind: ExprKind::Member {
                        base: Box::new(expr),
                        field,
                        is_arrow: false,
                    },
                    span: sp,
                };
            } else if self.eat_punct(Punct::Arrow) {
                let field = self.parse_member_name()?;
                expr = Expr {
                    kind: ExprKind::Member {
                        base: Box::new(expr),
                        field,
                        is_arrow: true,
                    },
                    span: sp,
                };
            } else if self.eat_punct(Punct::PlusPlus) {
                expr = Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::PostInc,
                        operand: Box::new(expr),
                    },
                    span: sp,
                };
            } else if self.eat_punct(Punct::MinusMinus) {
                expr = Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::PostDec,
                        operand: Box::new(expr),
                    },
                    span: sp,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary_expr(&mut self) -> Result<Expr, ParseError> {
        let sp = self.span();
        match self.peek().kind.clone() {
            TokenKind::Ident(name) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::Ident(name),
                    span: sp,
                })
            }
            TokenKind::IntLit { value, suffix, .. } => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::IntLit { value, suffix },
                    span: sp,
                })
            }
            TokenKind::FloatLit { value, suffix, .. } => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::FloatLit { value, suffix },
                    span: sp,
                })
            }
            TokenKind::CharLit { value, .. } => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::CharLit(value),
                    span: sp,
                })
            }
            TokenKind::StrLit { .. } => {
                let (bytes, prefix) = self.parse_concat_string()?;
                Ok(Expr {
                    kind: ExprKind::StrLit { bytes, prefix },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::True) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::IntLit {
                        value: 1,
                        suffix: crate::lexer::IntSuffix::default(),
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::Nullptr) => {
                self.bump();
                if self.is_declared_var("nullptr") {
                    Ok(Expr {
                        kind: ExprKind::Ident("nullptr".to_string()),
                        span: sp,
                    })
                } else {
                    Ok(Expr {
                        kind: ExprKind::IntLit {
                            value: 0,
                            suffix: crate::lexer::IntSuffix::default(),
                        },
                        span: sp,
                    })
                }
            }
            TokenKind::Keyword(Keyword::False | Keyword::GnuNull) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::IntLit {
                        value: 0,
                        suffix: crate::lexer::IntSuffix::default(),
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(
                Keyword::FuncName | Keyword::FunctionName | Keyword::PrettyFunctionName,
            ) => {
                let kw_s = self.peek().to_pp_text();
                self.bump();
                Ok(Expr {
                    kind: ExprKind::StrLit {
                        bytes: kw_s.into_bytes(),
                        prefix: StrPrefix::None,
                    },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::Generic) => self.parse_generic_selection(),
            TokenKind::Keyword(Keyword::BuiltinOffsetof) => {
                self.bump();
                self.expect_punct(Punct::LParen)?;
                let ty = self.parse_type_name()?;
                self.expect_punct(Punct::Comma)?;
                let mut fields = vec![self.parse_member_name()?];
                while self.eat_punct(Punct::Dot) {
                    fields.push(self.parse_member_name()?);
                }
                self.expect_punct(Punct::RParen)?;
                Ok(Expr {
                    kind: ExprKind::BuiltinOffsetof { ty, fields },
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::BuiltinTypesCompatibleP) => {
                self.bump();
                self.expect_punct(Punct::LParen)?;
                let t1 = self.parse_type_name()?;
                self.expect_punct(Punct::Comma)?;
                let t2 = self.parse_type_name()?;
                self.expect_punct(Punct::RParen)?;
                Ok(Expr {
                    kind: ExprKind::BuiltinTypesCompatibleP(t1, t2),
                    span: sp,
                })
            }
            TokenKind::Keyword(Keyword::BuiltinChooseExpr) => {
                self.bump();
                self.expect_punct(Punct::LParen)?;
                let cond = self.parse_assign_expr()?;
                self.expect_punct(Punct::Comma)?;
                let then_expr = self.parse_assign_expr()?;
                self.expect_punct(Punct::Comma)?;
                let else_expr = self.parse_assign_expr()?;
                self.expect_punct(Punct::RParen)?;
                Ok(Expr {
                    kind: ExprKind::BuiltinChooseExpr {
                        cond: Box::new(cond),
                        then_expr: Box::new(then_expr),
                        else_expr: Box::new(else_expr),
                    },
                    span: sp,
                })
            }
            TokenKind::Punct(Punct::LParen) => {
                self.bump();
                // GNU statement expression `({ ... })`
                if self.at_punct(Punct::LBrace) {
                    let compound = self.parse_compound_stmt()?;
                    self.expect_punct(Punct::RParen)?;
                    let items = match compound {
                        Stmt::Compound { items, .. } => items,
                        _ => Vec::new(),
                    };
                    return Ok(Expr {
                        kind: ExprKind::StmtExpr(items),
                        span: sp,
                    });
                }
                let inner = self.parse_expr()?;
                self.expect_punct(Punct::RParen)?;
                Ok(inner)
            }
            _ => Err(ParseError {
                message: format!("expected expression, found `{}`", self.peek().to_pp_text()),
                span: sp,
            }),
        }
    }

    fn parse_generic_selection(&mut self) -> Result<Expr, ParseError> {
        let sp = self.span();
        self.bump(); // `_Generic`
        self.expect_punct(Punct::LParen)?;
        let controlling = self.parse_assign_expr()?;
        let mut associations = Vec::new();
        while self.eat_punct(Punct::Comma) {
            let ty = if self.eat_kw(Keyword::Default) {
                None
            } else {
                Some(self.parse_type_name()?)
            };
            self.expect_punct(Punct::Colon)?;
            let expr = self.parse_assign_expr()?;
            associations.push(GenericAssoc { ty, expr });
        }
        self.expect_punct(Punct::RParen)?;
        Ok(Expr {
            kind: ExprKind::Generic {
                controlling: Box::new(controlling),
                associations,
            },
            span: sp,
        })
    }

    fn parse_concat_string(&mut self) -> Result<(Vec<u8>, StrPrefix), ParseError> {
        let sp = self.span();
        let mut out = Vec::new();
        let mut prefix = StrPrefix::None;
        let mut count = 0usize;
        while let TokenKind::StrLit { bytes, prefix: pfx } = &self.peek().kind {
            if count == 0 || prefix == StrPrefix::None {
                prefix = *pfx;
            }
            out.extend_from_slice(bytes);
            count += 1;
            self.bump();
        }
        if count == 0 {
            return Err(ParseError {
                message: format!(
                    "expected string literal, found `{}`",
                    self.peek().to_pp_text()
                ),
                span: sp,
            });
        }
        Ok((out, prefix))
    }

    fn parse_ident_name(&mut self) -> Result<String, ParseError> {
        let sp = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.bump();
                Ok(name)
            }
            _ => Err(ParseError {
                message: format!("expected identifier, found `{}`", self.peek().to_pp_text()),
                span: sp,
            }),
        }
    }

    fn parse_member_name(&mut self) -> Result<String, ParseError> {
        let sp = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.bump();
                Ok(name)
            }
            TokenKind::Keyword(kw) => {
                let name = kw.as_str().to_string();
                self.bump();
                Ok(name)
            }
            _ => Err(ParseError {
                message: format!("expected member name, found `{}`", self.peek().to_pp_text()),
                span: sp,
            }),
        }
    }
}

fn apply_declarator_wrappers(mut ty: CType, wrappers: &[DeclSuffix]) -> CType {
    for w in wrappers.iter().rev() {
        ty = match w {
            DeclSuffix::Pointer(quals) => CType::Pointer {
                pointee: Box::new(ty),
                quals: *quals,
            },
            DeclSuffix::Array(size) => CType::Array {
                elem: Box::new(ty),
                size: size.clone(),
            },
            DeclSuffix::Function {
                params,
                is_variadic,
            } => CType::Function {
                ret: Box::new(ty),
                params: params.clone(),
                is_variadic: *is_variadic,
            },
        };
    }
    ty
}

fn peek_binary_op(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    match kind {
        TokenKind::Punct(Punct::PipePipe) => Some((BinaryOp::LogOr, 1)),
        TokenKind::Punct(Punct::AmpAmp) => Some((BinaryOp::LogAnd, 2)),
        TokenKind::Punct(Punct::Pipe) => Some((BinaryOp::BitOr, 3)),
        TokenKind::Punct(Punct::Caret) => Some((BinaryOp::BitXor, 4)),
        TokenKind::Punct(Punct::Amp) => Some((BinaryOp::BitAnd, 5)),
        TokenKind::Punct(Punct::EqEq) => Some((BinaryOp::Eq, 6)),
        TokenKind::Punct(Punct::BangEq) => Some((BinaryOp::Ne, 6)),
        TokenKind::Punct(Punct::Lt) => Some((BinaryOp::Lt, 7)),
        TokenKind::Punct(Punct::Le) => Some((BinaryOp::Le, 7)),
        TokenKind::Punct(Punct::Gt) => Some((BinaryOp::Gt, 7)),
        TokenKind::Punct(Punct::Ge) => Some((BinaryOp::Ge, 7)),
        TokenKind::Punct(Punct::Shl) => Some((BinaryOp::Shl, 8)),
        TokenKind::Punct(Punct::Shr) => Some((BinaryOp::Shr, 8)),
        TokenKind::Punct(Punct::Plus) => Some((BinaryOp::Add, 9)),
        TokenKind::Punct(Punct::Minus) => Some((BinaryOp::Sub, 9)),
        TokenKind::Punct(Punct::Star) => Some((BinaryOp::Mul, 10)),
        TokenKind::Punct(Punct::Slash) => Some((BinaryOp::Div, 10)),
        TokenKind::Punct(Punct::Percent) => Some((BinaryOp::Rem, 10)),
        _ => None,
    }
}

/// Evaluates compile-time constant integer expressions (used for array dimensions & enum values).
pub fn eval_const_int_expr(expr: &Expr) -> Option<i128> {
    match &expr.kind {
        ExprKind::IntLit { value, .. } => Some(*value as i128),
        ExprKind::CharLit(v) => Some(i128::from(*v)),
        ExprKind::Unary { op, operand } => {
            let v = eval_const_int_expr(operand)?;
            match op {
                UnaryOp::Plus => Some(v),
                UnaryOp::Neg => Some(v.wrapping_neg()),
                UnaryOp::BitNot => Some(!v),
                UnaryOp::LogNot => Some(i128::from(v == 0)),
                _ => None,
            }
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let l = eval_const_int_expr(lhs)?;
            let r = eval_const_int_expr(rhs)?;
            match op {
                BinaryOp::Add => Some(l.wrapping_add(r)),
                BinaryOp::Sub => Some(l.wrapping_sub(r)),
                BinaryOp::Mul => Some(l.wrapping_mul(r)),
                BinaryOp::Div if r != 0 => Some(l.wrapping_div(r)),
                BinaryOp::Rem if r != 0 => Some(l.wrapping_rem(r)),
                BinaryOp::Shl => Some(l.wrapping_shl((r as u32) & 63)),
                BinaryOp::Shr => Some(l.wrapping_shr((r as u32) & 63)),
                BinaryOp::BitAnd => Some(l & r),
                BinaryOp::BitOr => Some(l | r),
                BinaryOp::BitXor => Some(l ^ r),
                BinaryOp::Eq => Some(i128::from(l == r)),
                BinaryOp::Ne => Some(i128::from(l != r)),
                BinaryOp::Lt => Some(i128::from(l < r)),
                BinaryOp::Le => Some(i128::from(l <= r)),
                BinaryOp::Gt => Some(i128::from(l > r)),
                BinaryOp::Ge => Some(i128::from(l >= r)),
                BinaryOp::LogAnd => Some(i128::from(l != 0 && r != 0)),
                BinaryOp::LogOr => Some(i128::from(l != 0 || r != 0)),
                _ => None,
            }
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            let c = eval_const_int_expr(cond)?;
            if c != 0 {
                match then_expr {
                    Some(t) => eval_const_int_expr(t),
                    None => Some(c),
                }
            } else {
                eval_const_int_expr(else_expr)
            }
        }
        ExprKind::Cast { ty, expr } => {
            let v = eval_const_int_expr(expr)?;
            if matches!(ty.unqualified(), CType::Bool) {
                Some(i128::from(v != 0))
            } else {
                Some(v)
            }
        }
        _ => None,
    }
}

static EOF_TOKEN: Token = Token {
    kind: TokenKind::Eof,
    span: SourceSpan {
        start: 0,
        end: 0,
        line: 0,
        col: 0,
    },
    at_bol: true,
    has_space: false,
};
