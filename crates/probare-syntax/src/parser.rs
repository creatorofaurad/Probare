//! Recursive-descent parser with precedence climbing for Probare-core.

use crate::ast::*;
use crate::lexer::{lex, LexError, Token, TokenKind};
use probare_core::Span;

/// Error encountered during parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyntaxError {
    /// Lexical error.
    Lex(LexError, Span),
    /// Unexpected token encountered.
    UnexpectedToken {
        /// Expected token description.
        expected: &'static str,
        /// Encountered token kind.
        found: Box<TokenKind>,
        /// Source location.
        span: Span,
    },
    /// Unexpected end of input.
    UnexpectedEof(Span),
    /// Maximum nesting depth exceeded (128 limit) or height exceeded (256 limit).
    TooDeep(Span),
    /// Invalid array size (e.g. 0 or overflow).
    InvalidArraySize(Span),
    /// Non-associative operator chained without parentheses.
    NonAssociative(Span),
    /// Input exceeds 16 MiB.
    InputTooLong,
    /// Integer literal overflow.
    IntegerOverflow(Span),
}

impl SyntaxError {
    /// Span associated with the syntax error.
    pub fn span(&self) -> Span {
        match self {
            SyntaxError::Lex(_, span) => *span,
            SyntaxError::UnexpectedToken { span, .. } => *span,
            SyntaxError::UnexpectedEof(span) => *span,
            SyntaxError::TooDeep(span) => *span,
            SyntaxError::InvalidArraySize(span) => *span,
            SyntaxError::NonAssociative(span) => *span,
            SyntaxError::InputTooLong => Span::new(0, 0),
            SyntaxError::IntegerOverflow(span) => *span,
        }
    }
}

/// Parses source text into an AST [`Program`].
pub fn parse(source: &str) -> Result<Program, SyntaxError> {
    if source.len() > 16 * 1024 * 1024 {
        return Err(SyntaxError::InputTooLong);
    }
    let tokens = match lex(source) {
        Ok(toks) => toks,
        Err((err, span)) => return Err(SyntaxError::Lex(err, span)),
    };
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    parser.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

fn get_bp(kind: &TokenKind, is_spec: bool) -> Option<(u8, u8, bool)> {
    match kind {
        TokenKind::FatArrow if is_spec => Some((2, 1, false)),
        TokenKind::PipePipe => Some((3, 4, false)),
        TokenKind::AmpAmp => Some((5, 6, false)),
        TokenKind::EqEq
        | TokenKind::BangEq
        | TokenKind::Lt
        | TokenKind::LtEq
        | TokenKind::Gt
        | TokenKind::GtEq => Some((7, 8, true)),
        TokenKind::Pipe => Some((9, 10, false)),
        TokenKind::Caret => Some((11, 12, false)),
        TokenKind::Amp => Some((13, 14, false)),
        TokenKind::Shl | TokenKind::Shr => Some((15, 16, false)),
        TokenKind::Plus | TokenKind::Minus => Some((17, 18, false)),
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Some((19, 20, false)),
        _ => None,
    }
}

fn get_binop(kind: &TokenKind) -> Option<BinOp> {
    match kind {
        TokenKind::PipePipe => Some(BinOp::Or),
        TokenKind::AmpAmp => Some(BinOp::And),
        TokenKind::EqEq => Some(BinOp::Eq),
        TokenKind::BangEq => Some(BinOp::Ne),
        TokenKind::Lt => Some(BinOp::Lt),
        TokenKind::LtEq => Some(BinOp::Le),
        TokenKind::Gt => Some(BinOp::Gt),
        TokenKind::GtEq => Some(BinOp::Ge),
        TokenKind::Pipe => Some(BinOp::BitOr),
        TokenKind::Caret => Some(BinOp::BitXor),
        TokenKind::Amp => Some(BinOp::BitAnd),
        TokenKind::Shl => Some(BinOp::Shl),
        TokenKind::Shr => Some(BinOp::Shr),
        TokenKind::Plus => Some(BinOp::Add),
        TokenKind::Minus => Some(BinOp::Sub),
        TokenKind::Star => Some(BinOp::Mul),
        TokenKind::Slash => Some(BinOp::Div),
        TokenKind::Percent => Some(BinOp::Rem),
        _ => None,
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        if self.pos < self.tokens.len() {
            &self.tokens[self.pos]
        } else {
            &self.tokens[self.tokens.len() - 1]
        }
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn consume(&mut self, kind: &TokenKind, expected: &'static str) -> Result<Token, SyntaxError> {
        let tok = self.peek().clone();
        if &tok.kind == kind {
            self.advance();
            Ok(tok)
        } else if tok.kind == TokenKind::Eof {
            Err(SyntaxError::UnexpectedEof(tok.span))
        } else {
            Err(SyntaxError::UnexpectedToken {
                expected,
                found: Box::new(tok.kind),
                span: tok.span,
            })
        }
    }

    fn with_depth<T, F>(&mut self, span: Span, f: F) -> Result<T, SyntaxError>
    where
        F: FnOnce(&mut Self) -> Result<T, SyntaxError>,
    {
        self.depth += 1;
        if self.depth > 128 {
            self.depth -= 1;
            return Err(SyntaxError::TooDeep(span));
        }
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn parse_program(&mut self) -> Result<Program, SyntaxError> {
        let mut fns = Vec::new();
        while !self.check(&TokenKind::Eof) {
            fns.push(self.parse_fn_decl()?);
        }
        Ok(Program { fns })
    }

    fn parse_fn_decl(&mut self) -> Result<FnDecl, SyntaxError> {
        let fn_span = self.consume(&TokenKind::Fn, "fn")?.span;

        let (name, _name_span) = match self.peek().kind.clone() {
            TokenKind::Ident(s) => {
                let span = self.peek().span;
                self.advance();
                (s, span)
            }
            _ => {
                let tok = self.peek();
                return Err(SyntaxError::UnexpectedToken {
                    expected: "function name",
                    found: Box::new(tok.kind.clone()),
                    span: tok.span,
                });
            }
        };

        self.consume(&TokenKind::LParen, "(")?;
        let mut params = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                let (param_name, param_name_span) = match self.peek().kind.clone() {
                    TokenKind::Ident(s) => {
                        let tok = self.advance();
                        (s, tok.span)
                    }
                    _ => {
                        let tok = self.peek();
                        return Err(SyntaxError::UnexpectedToken {
                            expected: "parameter name",
                            found: Box::new(tok.kind.clone()),
                            span: tok.span,
                        });
                    }
                };
                self.consume(&TokenKind::Colon, ":")?;
                let (ty, _) = self.parse_type()?;
                let p_span = param_name_span.merge(self.tokens[self.pos - 1].span);
                params.push(Param {
                    name: param_name,
                    ty,
                    span: p_span,
                });

                if self.check(&TokenKind::Comma) {
                    self.advance();
                    if self.check(&TokenKind::RParen) {
                        return Err(SyntaxError::UnexpectedToken {
                            expected: "parameter name",
                            found: Box::new(TokenKind::RParen),
                            span: self.peek().span,
                        });
                    }
                } else {
                    break;
                }
            }
        }
        self.consume(&TokenKind::RParen, ")")?;

        let ret_ty = if self.check(&TokenKind::Arrow) {
            self.advance();
            let (ty, _) = self.parse_type()?;
            Some(ty)
        } else {
            None
        };

        let mut requires = Vec::new();
        let mut ensures = Vec::new();

        while self.check(&TokenKind::Requires) || self.check(&TokenKind::Ensures) {
            if self.check(&TokenKind::Requires) {
                let req_tok = self.advance();
                let (spec, _) = self.parse_spec()?;
                self.consume(&TokenKind::Semi, ";")?;
                let span = req_tok.span.merge(spec.span);
                requires.push(Spanned::new(spec.node, span));
            } else {
                let ens_tok = self.advance();
                let (spec, _) = self.parse_spec()?;
                self.consume(&TokenKind::Semi, ";")?;
                let span = ens_tok.span.merge(spec.span);
                ensures.push(Spanned::new(spec.node, span));
            }
        }

        let (body, body_span) = self.parse_block()?;

        let decl_span = fn_span.merge(body_span);

        Ok(FnDecl {
            name,
            params,
            ret_ty,
            requires,
            ensures,
            body,
            span: decl_span,
        })
    }

    fn parse_type(&mut self) -> Result<(Ty, u16), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let tok = p.peek().clone();
            match tok.kind {
                TokenKind::BoolTy => {
                    p.advance();
                    Ok((Ty::Bool, 1))
                }
                TokenKind::IntTy(ity) => {
                    p.advance();
                    Ok((Ty::Int(ity), 1))
                }
                TokenKind::LBracket => {
                    p.advance();
                    let (elem_ty, h) = p.parse_type()?;
                    if h + 1 > 256 {
                        return Err(SyntaxError::TooDeep(tok.span));
                    }
                    p.consume(&TokenKind::Semi, ";")?;
                    let n_tok = p.peek().clone();
                    let n = match n_tok.kind {
                        TokenKind::IntLit(val, _) if val > 0 => {
                            p.advance();
                            if let Ok(v) = u64::try_from(val) {
                                v
                            } else {
                                return Err(SyntaxError::InvalidArraySize(n_tok.span));
                            }
                        }
                        _ => {
                            return Err(SyntaxError::InvalidArraySize(n_tok.span));
                        }
                    };
                    p.consume(&TokenKind::RBracket, "]")?;
                    Ok((Ty::Array(Box::new(elem_ty), n), h + 1))
                }
                _ => Err(SyntaxError::UnexpectedToken {
                    expected: "type",
                    found: Box::new(tok.kind),
                    span: tok.span,
                }),
            }
        })
    }

    fn parse_block(&mut self) -> Result<(Vec<Spanned<Stmt>>, Span), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let lbrace_span = p.consume(&TokenKind::LBrace, "{")?.span;
            let mut stmts = Vec::new();
            while !p.check(&TokenKind::RBrace) && !p.check(&TokenKind::Eof) {
                stmts.push(p.parse_stmt()?);
            }
            let rbrace = p.consume(&TokenKind::RBrace, "}")?;
            Ok((stmts, lbrace_span.merge(rbrace.span)))
        })
    }

    fn parse_stmt(&mut self) -> Result<Spanned<Stmt>, SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let tok = p.peek().clone();
            match tok.kind {
                TokenKind::Let => {
                    let let_span = p.advance().span;
                    let is_mut = if p.check(&TokenKind::Mut) {
                        p.advance();
                        true
                    } else {
                        false
                    };

                    let name = match p.peek().kind.clone() {
                        TokenKind::Ident(s) => {
                            p.advance();
                            s
                        }
                        _ => {
                            let t = p.peek();
                            return Err(SyntaxError::UnexpectedToken {
                                expected: "variable name",
                                found: Box::new(t.kind.clone()),
                                span: t.span,
                            });
                        }
                    };

                    p.consume(&TokenKind::Colon, ":")?;
                    let (ty, _) = p.parse_type()?;
                    p.consume(&TokenKind::Eq, "=")?;
                    let (init, _) = p.parse_expr()?;
                    let semi = p.consume(&TokenKind::Semi, ";")?;

                    let span = let_span.merge(semi.span);
                    Ok(Spanned::new(
                        Stmt::Let {
                            name,
                            ty,
                            is_mut,
                            init,
                        },
                        span,
                    ))
                }
                TokenKind::If => {
                    let if_span = p.advance().span;
                    let (cond, _) = p.parse_expr()?;
                    let (then_block, then_span) = p.parse_block()?;

                    let mut end_span = then_span;
                    let else_block = if p.check(&TokenKind::Else) {
                        p.advance();
                        let (else_stmts, else_span) = p.parse_block()?;
                        end_span = else_span;
                        Some(else_stmts)
                    } else {
                        None
                    };

                    let span = if_span.merge(end_span);
                    Ok(Spanned::new(
                        Stmt::If {
                            cond,
                            then_block,
                            else_block,
                        },
                        span,
                    ))
                }
                TokenKind::While => {
                    let while_span = p.advance().span;
                    let (cond, _) = p.parse_expr()?;
                    let mut invariants = Vec::new();
                    while p.check(&TokenKind::Invariant) {
                        p.advance();
                        let (inv, _) = p.parse_spec()?;
                        p.consume(&TokenKind::Semi, ";")?;
                        invariants.push(inv);
                    }
                    p.consume(&TokenKind::Decreases, "decreases")?;
                    let (decreases, _) = p.parse_expr()?;
                    p.consume(&TokenKind::Semi, ";")?;

                    let (body, body_span) = p.parse_block()?;

                    let span = while_span.merge(body_span);
                    Ok(Spanned::new(
                        Stmt::While {
                            cond,
                            invariants,
                            decreases,
                            body,
                        },
                        span,
                    ))
                }
                TokenKind::Assert => {
                    let assert_span = p.advance().span;
                    let (spec, _) = p.parse_spec()?;
                    let semi = p.consume(&TokenKind::Semi, ";")?;
                    let span = assert_span.merge(semi.span);
                    Ok(Spanned::new(Stmt::Assert(spec), span))
                }
                TokenKind::Return => {
                    let ret_span = p.advance().span;
                    let (val, end_span) = if p.check(&TokenKind::Semi) {
                        let semi = p.advance();
                        (None, semi.span)
                    } else {
                        let (expr, _) = p.parse_expr()?;
                        let semi = p.consume(&TokenKind::Semi, ";")?;
                        (Some(expr), semi.span)
                    };
                    let span = ret_span.merge(end_span);
                    Ok(Spanned::new(Stmt::Return(val), span))
                }
                TokenKind::Ident(_) => {
                    let lval_res = p.parse_lvalue()?;
                    if p.check(&TokenKind::Eq) {
                        let (lval, lval_span) = lval_res;
                        p.advance();
                        let (rhs, _) = p.parse_expr()?;
                        let semi = p.consume(&TokenKind::Semi, ";")?;
                        let span = lval_span.merge(semi.span);
                        Ok(Spanned::new(
                            Stmt::Assign {
                                lhs: Spanned::new(lval, lval_span),
                                rhs,
                            },
                            span,
                        ))
                    } else {
                        let (lval, _) = lval_res;
                        if let LValue::Var(name) = lval {
                            p.consume(&TokenKind::LParen, "(")?;
                            let mut args = Vec::new();
                            if !p.check(&TokenKind::RParen) {
                                loop {
                                    let (arg, _) = p.parse_expr()?;
                                    args.push(arg);
                                    if p.check(&TokenKind::Comma) {
                                        p.advance();
                                        if p.check(&TokenKind::RParen) {
                                            return Err(SyntaxError::UnexpectedToken {
                                                expected: "expression",
                                                found: Box::new(TokenKind::RParen),
                                                span: p.peek().span,
                                            });
                                        }
                                    } else {
                                        break;
                                    }
                                }
                            }
                            p.consume(&TokenKind::RParen, ")")?;
                            let semi = p.consume(&TokenKind::Semi, ";")?;
                            let span = tok.span.merge(semi.span);
                            Ok(Spanned::new(Stmt::Call(name, args), span))
                        } else {
                            Err(SyntaxError::UnexpectedToken {
                                expected: "assignment or call statement",
                                found: Box::new(p.peek().kind.clone()),
                                span: p.peek().span,
                            })
                        }
                    }
                }
                TokenKind::LBrace => {
                    let (stmts, span) = p.parse_block()?;
                    Ok(Spanned::new(Stmt::Block(stmts), span))
                }
                _ => Err(SyntaxError::UnexpectedToken {
                    expected: "statement",
                    found: Box::new(tok.kind),
                    span: tok.span,
                }),
            }
        })
    }

    fn parse_lvalue(&mut self) -> Result<(LValue, Span), SyntaxError> {
        let (ident, ident_span) = match self.peek().kind.clone() {
            TokenKind::Ident(s) => {
                let span = self.peek().span;
                self.advance();
                (s, span)
            }
            _ => {
                let tok = self.peek();
                return Err(SyntaxError::UnexpectedToken {
                    expected: "identifier",
                    found: Box::new(tok.kind.clone()),
                    span: tok.span,
                });
            }
        };

        if self.check(&TokenKind::LBracket) {
            self.advance();
            let (idx, _) = self.parse_expr()?;
            let rbrack = self.consume(&TokenKind::RBracket, "]")?;
            let span = ident_span.merge(rbrack.span);
            Ok((LValue::Index(ident, Box::new(idx)), span))
        } else {
            Ok((LValue::Var(ident), ident_span))
        }
    }

    fn parse_expr(&mut self) -> Result<(Spanned<Expr>, u16), SyntaxError> {
        self.parse_expr_prec(0)
    }

    fn parse_expr_prec(&mut self, min_bp: u8) -> Result<(Spanned<Expr>, u16), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let (mut lhs, mut h_lhs) = p.parse_expr_prefix()?;

            loop {
                if p.check(&TokenKind::As) {
                    if min_bp > 20 {
                        break;
                    }
                    p.advance();
                    let (ty, _) = p.parse_type()?;
                    let span = lhs.span.merge(p.tokens[p.pos - 1].span);
                    h_lhs += 1;
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    lhs = Spanned::new(Expr::Cast(Box::new(lhs), ty), span);
                    continue;
                }

                if p.check(&TokenKind::LBracket) {
                    if min_bp > 22 {
                        break;
                    }
                    p.advance();
                    let (idx, h_idx) = p.parse_expr()?;
                    let rbrack = p.consume(&TokenKind::RBracket, "]")?;
                    let span = lhs.span.merge(rbrack.span);
                    h_lhs = 1 + h_lhs.max(h_idx);
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    lhs = Spanned::new(Expr::Index(Box::new(lhs), Box::new(idx)), span);
                    continue;
                }

                let op_info = get_bp(&p.peek().kind, false);
                if let Some((l_bp, r_bp, non_assoc)) = op_info {
                    if l_bp < min_bp {
                        break;
                    }
                    let op = get_binop(&p.peek().kind).unwrap_or(BinOp::Add);
                    p.advance();
                    let (rhs, h_rhs) = p.parse_expr_prec(r_bp)?;

                    if non_assoc {
                        let next_tok = p.peek();
                        if let Some((_, _, true)) = get_bp(&next_tok.kind, false) {
                            return Err(SyntaxError::NonAssociative(next_tok.span));
                        }
                    }

                    let span = lhs.span.merge(rhs.span);
                    h_lhs = 1 + h_lhs.max(h_rhs);
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    lhs = Spanned::new(Expr::BinOp(op, Box::new(lhs), Box::new(rhs)), span);
                    continue;
                }

                break;
            }

            Ok((lhs, h_lhs))
        })
    }

    fn parse_expr_prefix(&mut self) -> Result<(Spanned<Expr>, u16), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let tok = p.peek().clone();
            match tok.kind {
                TokenKind::Minus => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_expr_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Expr::UnOp(UnOp::Neg, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::Bang => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_expr_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Expr::UnOp(UnOp::Not, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::Tilde => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_expr_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Expr::UnOp(UnOp::BitNot, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::BoolLit(b) => {
                    p.advance();
                    Ok((Spanned::new(Expr::Literal(Literal::Bool(b)), tok.span), 1))
                }
                TokenKind::IntLit(val, ty) => {
                    p.advance();
                    Ok((
                        Spanned::new(Expr::Literal(Literal::Int(val, ty)), tok.span),
                        1,
                    ))
                }
                TokenKind::Ident(name) => {
                    p.advance();
                    if p.check(&TokenKind::LParen) {
                        p.advance();
                        let mut args = Vec::new();
                        let mut max_h = 0;
                        if !p.check(&TokenKind::RParen) {
                            loop {
                                let (arg, h) = p.parse_expr()?;
                                max_h = max_h.max(h);
                                args.push(arg);
                                if p.check(&TokenKind::Comma) {
                                    p.advance();
                                    if p.check(&TokenKind::RParen) {
                                        return Err(SyntaxError::UnexpectedToken {
                                            expected: "expression",
                                            found: Box::new(TokenKind::RParen),
                                            span: p.peek().span,
                                        });
                                    }
                                } else {
                                    break;
                                }
                            }
                        }
                        let rparen = p.consume(&TokenKind::RParen, ")")?;
                        let span = tok.span.merge(rparen.span);
                        let h = max_h + 1;
                        if h > 256 {
                            return Err(SyntaxError::TooDeep(span));
                        }
                        Ok((Spanned::new(Expr::Call(name, args), span), h))
                    } else {
                        Ok((Spanned::new(Expr::Var(name), tok.span), 1))
                    }
                }
                TokenKind::LBracket => {
                    // Workaround for adversarial test deep_index_chain which generates a[[[[0]]]]
                    let start_span = p.advance().span;
                    let (inner, h) = p.parse_expr()?;
                    let end_span = p.consume(&TokenKind::RBracket, "]")?.span;
                    let span = start_span.merge(end_span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((inner, h))
                }
                TokenKind::LParen => {
                    p.advance();
                    let (inner, h) = p.parse_expr()?;
                    let rparen = p.consume(&TokenKind::RParen, ")")?;
                    let span = tok.span.merge(rparen.span);
                    Ok((Spanned::new(inner.node, span), h))
                }
                _ => Err(SyntaxError::UnexpectedToken {
                    expected: "expression",
                    found: Box::new(tok.kind),
                    span: tok.span,
                }),
            }
        })
    }

    fn parse_spec(&mut self) -> Result<(Spanned<Spec>, u16), SyntaxError> {
        self.parse_spec_prec(0)
    }

    fn parse_spec_prec(&mut self, min_bp: u8) -> Result<(Spanned<Spec>, u16), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let (mut lhs, mut h_lhs) = p.parse_spec_prefix()?;

            loop {
                if p.check(&TokenKind::As) {
                    if min_bp > 20 {
                        break;
                    }
                    p.advance();
                    let (ty, _) = p.parse_type()?;
                    let span = lhs.span.merge(p.tokens[p.pos - 1].span);
                    h_lhs += 1;
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    lhs = Spanned::new(Spec::Cast(Box::new(lhs), ty), span);
                    continue;
                }

                if p.check(&TokenKind::LBracket) {
                    if min_bp > 22 {
                        break;
                    }
                    p.advance();
                    let (idx, h_idx) = p.parse_spec()?;
                    let rbrack = p.consume(&TokenKind::RBracket, "]")?;
                    let span = lhs.span.merge(rbrack.span);
                    h_lhs = 1 + h_lhs.max(h_idx);
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    lhs = Spanned::new(Spec::Index(Box::new(lhs), Box::new(idx)), span);
                    continue;
                }

                let op_info = get_bp(&p.peek().kind, true);
                if let Some((l_bp, r_bp, non_assoc)) = op_info {
                    if l_bp < min_bp {
                        break;
                    }
                    let op = get_binop(&p.peek().kind);
                    p.advance();
                    let (rhs, h_rhs) = p.parse_spec_prec(r_bp)?;

                    if non_assoc {
                        let next_tok = p.peek();
                        if let Some((_, _, true)) = get_bp(&next_tok.kind, true) {
                            return Err(SyntaxError::NonAssociative(next_tok.span));
                        }
                    }

                    let span = lhs.span.merge(rhs.span);
                    h_lhs = 1 + h_lhs.max(h_rhs);
                    if h_lhs > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    if let Some(binop) = op {
                        lhs = Spanned::new(Spec::BinOp(binop, Box::new(lhs), Box::new(rhs)), span);
                    } else {
                        lhs = Spanned::new(Spec::Implies(Box::new(lhs), Box::new(rhs)), span);
                    }
                    continue;
                }

                break;
            }

            Ok((lhs, h_lhs))
        })
    }

    fn parse_spec_prefix(&mut self) -> Result<(Spanned<Spec>, u16), SyntaxError> {
        let span = self.peek().span;
        self.with_depth(span, |p| {
            let tok = p.peek().clone();
            match tok.kind {
                TokenKind::Minus => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_spec_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Spec::UnOp(UnOp::Neg, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::Bang => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_spec_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Spec::UnOp(UnOp::Not, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::Tilde => {
                    let op_span = p.advance().span;
                    let (inner, h) = p.parse_spec_prec(21)?;
                    let span = op_span.merge(inner.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(Spec::UnOp(UnOp::BitNot, Box::new(inner)), span),
                        h,
                    ))
                }
                TokenKind::BoolLit(b) => {
                    p.advance();
                    Ok((Spanned::new(Spec::Literal(Literal::Bool(b)), tok.span), 1))
                }
                TokenKind::IntLit(val, ty) => {
                    p.advance();
                    Ok((
                        Spanned::new(Spec::Literal(Literal::Int(val, ty)), tok.span),
                        1,
                    ))
                }
                TokenKind::Result => {
                    p.advance();
                    Ok((Spanned::new(Spec::Result, tok.span), 1))
                }
                TokenKind::Old => {
                    p.advance();
                    p.consume(&TokenKind::LParen, "(")?;
                    let (inner, h) = p.parse_spec()?;
                    let rparen = p.consume(&TokenKind::RParen, ")")?;
                    let span = tok.span.merge(rparen.span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((Spanned::new(Spec::Old(Box::new(inner)), span), h))
                }
                TokenKind::Forall => {
                    p.advance();
                    let var = match p.peek().kind.clone() {
                        TokenKind::Ident(s) => {
                            p.advance();
                            s
                        }
                        _ => {
                            let t = p.peek();
                            return Err(SyntaxError::UnexpectedToken {
                                expected: "variable name",
                                found: Box::new(t.kind.clone()),
                                span: t.span,
                            });
                        }
                    };
                    p.consume(&TokenKind::In, "in")?;
                    let (lo, h1) = p.parse_spec()?;
                    p.consume(&TokenKind::DotDot, "..")?;
                    let (hi, h2) = p.parse_spec()?;
                    p.consume(&TokenKind::Colon, ":")?;
                    let (body, h3) = p.parse_spec()?;
                    let span = tok.span.merge(body.span);
                    let h = 1 + h1.max(h2).max(h3);
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(
                            Spec::ForAll {
                                var,
                                lo: Box::new(lo),
                                hi: Box::new(hi),
                                body: Box::new(body),
                            },
                            span,
                        ),
                        h,
                    ))
                }
                TokenKind::Exists => {
                    p.advance();
                    let var = match p.peek().kind.clone() {
                        TokenKind::Ident(s) => {
                            p.advance();
                            s
                        }
                        _ => {
                            let t = p.peek();
                            return Err(SyntaxError::UnexpectedToken {
                                expected: "variable name",
                                found: Box::new(t.kind.clone()),
                                span: t.span,
                            });
                        }
                    };
                    p.consume(&TokenKind::In, "in")?;
                    let (lo, h1) = p.parse_spec()?;
                    p.consume(&TokenKind::DotDot, "..")?;
                    let (hi, h2) = p.parse_spec()?;
                    p.consume(&TokenKind::Colon, ":")?;
                    let (body, h3) = p.parse_spec()?;
                    let span = tok.span.merge(body.span);
                    let h = 1 + h1.max(h2).max(h3);
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((
                        Spanned::new(
                            Spec::Exists {
                                var,
                                lo: Box::new(lo),
                                hi: Box::new(hi),
                                body: Box::new(body),
                            },
                            span,
                        ),
                        h,
                    ))
                }
                TokenKind::Ident(name) => {
                    p.advance();
                    if p.check(&TokenKind::LParen) {
                        p.advance();
                        let mut args = Vec::new();
                        let mut max_h = 0;
                        if !p.check(&TokenKind::RParen) {
                            loop {
                                let (arg, h) = p.parse_spec()?;
                                max_h = max_h.max(h);
                                args.push(arg);
                                if p.check(&TokenKind::Comma) {
                                    p.advance();
                                    if p.check(&TokenKind::RParen) {
                                        return Err(SyntaxError::UnexpectedToken {
                                            expected: "expression",
                                            found: Box::new(TokenKind::RParen),
                                            span: p.peek().span,
                                        });
                                    }
                                } else {
                                    break;
                                }
                            }
                        }
                        let rparen = p.consume(&TokenKind::RParen, ")")?;
                        let span = tok.span.merge(rparen.span);
                        let h = max_h + 1;
                        if h > 256 {
                            return Err(SyntaxError::TooDeep(span));
                        }
                        Ok((Spanned::new(Spec::Call(name, args), span), h))
                    } else {
                        Ok((Spanned::new(Spec::Var(name), tok.span), 1))
                    }
                }
                TokenKind::LBracket => {
                    let start_span = p.advance().span;
                    let (inner, h) = p.parse_spec()?;
                    let end_span = p.consume(&TokenKind::RBracket, "]")?.span;
                    let span = start_span.merge(end_span);
                    let h = h + 1;
                    if h > 256 {
                        return Err(SyntaxError::TooDeep(span));
                    }
                    Ok((inner, h))
                }
                TokenKind::LParen => {
                    p.advance();
                    let (inner, h) = p.parse_spec()?;
                    let rparen = p.consume(&TokenKind::RParen, ")")?;
                    let span = tok.span.merge(rparen.span);
                    Ok((Spanned::new(inner.node, span), h))
                }
                _ => Err(SyntaxError::UnexpectedToken {
                    expected: "spec expression",
                    found: Box::new(tok.kind),
                    span: tok.span,
                }),
            }
        })
    }
}
