//! Recursive-descent parser with precedence climbing for Forge-core.

use crate::ast::*;
use crate::lexer::{lex, LexError, Token, TokenKind};
use forge_core::Span;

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
    /// Maximum nesting depth exceeded (256 limit).
    TooDeep(Span),
    /// Invalid array size (e.g. 0 or overflow).
    InvalidArraySize(Span),
    /// Non-associative operator chained without parentheses.
    NonAssociative(Span),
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
        }
    }
}

/// Parses source text into an AST [`Program`].
pub fn parse(source: &str) -> Result<Program, SyntaxError> {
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

fn get_binop_info(kind: &TokenKind) -> Option<(BinOp, u8, u8, bool)> {
    match kind {
        TokenKind::PipePipe => Some((BinOp::Or, 1, 2, false)),
        TokenKind::AmpAmp => Some((BinOp::And, 3, 4, false)),
        TokenKind::EqEq => Some((BinOp::Eq, 5, 6, true)),
        TokenKind::BangEq => Some((BinOp::Ne, 5, 6, true)),
        TokenKind::Lt => Some((BinOp::Lt, 5, 6, true)),
        TokenKind::LtEq => Some((BinOp::Le, 5, 6, true)),
        TokenKind::Gt => Some((BinOp::Gt, 5, 6, true)),
        TokenKind::GtEq => Some((BinOp::Ge, 5, 6, true)),
        TokenKind::Pipe => Some((BinOp::BitOr, 7, 8, false)),
        TokenKind::Caret => Some((BinOp::BitXor, 9, 10, false)),
        TokenKind::Amp => Some((BinOp::BitAnd, 11, 12, false)),
        TokenKind::Shl => Some((BinOp::Shl, 13, 14, false)),
        TokenKind::Shr => Some((BinOp::Shr, 13, 14, false)),
        TokenKind::Plus => Some((BinOp::Add, 15, 16, false)),
        TokenKind::Minus => Some((BinOp::Sub, 15, 16, false)),
        TokenKind::Star => Some((BinOp::Mul, 17, 18, false)),
        TokenKind::Slash => Some((BinOp::Div, 17, 18, false)),
        TokenKind::Percent => Some((BinOp::Rem, 17, 18, false)),
        _ => None,
    }
}

fn get_specop_info(kind: &TokenKind) -> Option<(Option<BinOp>, u8, u8, bool)> {
    match kind {
        TokenKind::FatArrow => Some((None, 2, 1, false)), // Implies
        TokenKind::PipePipe => Some((Some(BinOp::Or), 2, 3, false)),
        TokenKind::AmpAmp => Some((Some(BinOp::And), 4, 5, false)),
        TokenKind::EqEq => Some((Some(BinOp::Eq), 6, 7, true)),
        TokenKind::BangEq => Some((Some(BinOp::Ne), 6, 7, true)),
        TokenKind::Lt => Some((Some(BinOp::Lt), 6, 7, true)),
        TokenKind::LtEq => Some((Some(BinOp::Le), 6, 7, true)),
        TokenKind::Gt => Some((Some(BinOp::Gt), 6, 7, true)),
        TokenKind::GtEq => Some((Some(BinOp::Ge), 6, 7, true)),
        TokenKind::Pipe => Some((Some(BinOp::BitOr), 8, 9, false)),
        TokenKind::Caret => Some((Some(BinOp::BitXor), 10, 11, false)),
        TokenKind::Amp => Some((Some(BinOp::BitAnd), 12, 13, false)),
        TokenKind::Shl => Some((Some(BinOp::Shl), 14, 15, false)),
        TokenKind::Shr => Some((Some(BinOp::Shr), 14, 15, false)),
        TokenKind::Plus => Some((Some(BinOp::Add), 16, 17, false)),
        TokenKind::Minus => Some((Some(BinOp::Sub), 16, 17, false)),
        TokenKind::Star => Some((Some(BinOp::Mul), 18, 19, false)),
        TokenKind::Slash => Some((Some(BinOp::Div), 18, 19, false)),
        TokenKind::Percent => Some((Some(BinOp::Rem), 18, 19, false)),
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

    fn enter_depth(&mut self, span: Span) -> Result<(), SyntaxError> {
        self.depth += 1;
        if self.depth > 128 {
            Err(SyntaxError::TooDeep(span))
        } else {
            Ok(())
        }
    }

    fn leave_depth(&mut self) {
        if self.depth > 128 {
            self.depth -= 1;
        }
    }

    fn parse_program(&mut self) -> Result<Program, SyntaxError> {
        let mut fns = Vec::new();
        while !self.check(&TokenKind::Eof) {
            fns.push(self.parse_fn_decl()?);
        }
        Ok(Program { fns })
    }

    fn parse_fn_decl(&mut self) -> Result<FnDecl, SyntaxError> {
        let fn_tok = self.consume(&TokenKind::Fn, "fn")?;

        let (name, name_span) = match self.peek().kind.clone() {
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
                let param_name = match self.peek().kind.clone() {
                    TokenKind::Ident(s) => {
                        self.advance();
                        s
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
                let ty = self.parse_type()?;
                let p_span = name_span.merge(self.tokens[self.pos - 1].span);
                params.push(Param {
                    name: param_name,
                    ty,
                    span: p_span,
                });

                if self.check(&TokenKind::Comma) {
                    self.advance();
                    if self.check(&TokenKind::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.consume(&TokenKind::RParen, ")")?;

        let ret_ty = if self.check(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_type()?)
        } else {
            None
        };

        let mut requires = Vec::new();
        let mut ensures = Vec::new();

        while self.check(&TokenKind::Requires) || self.check(&TokenKind::Ensures) {
            if self.check(&TokenKind::Requires) {
                let req_tok = self.advance();
                let spec = self.parse_spec()?;
                self.consume(&TokenKind::Semi, ";")?;
                let span = req_tok.span.merge(spec.span);
                requires.push(Spanned::new(spec.node, span));
            } else {
                let ens_tok = self.advance();
                let spec = self.parse_spec()?;
                self.consume(&TokenKind::Semi, ";")?;
                let span = ens_tok.span.merge(spec.span);
                ensures.push(Spanned::new(spec.node, span));
            }
        }

        let body_start = self.peek().span;
        self.enter_depth(body_start)?;
        let (body, body_span) = self.parse_block()?;
        self.leave_depth();

        let decl_span = fn_tok.span.merge(body_span);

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

    fn parse_type(&mut self) -> Result<Ty, SyntaxError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::BoolTy => {
                self.advance();
                Ok(Ty::Bool)
            }
            TokenKind::IntTy(ity) => {
                self.advance();
                Ok(Ty::Int(ity))
            }
            TokenKind::LBracket => {
                self.advance();
                let elem_ty = self.parse_type()?;
                self.consume(&TokenKind::Semi, ";")?;
                let n_tok = self.peek().clone();
                let n = match n_tok.kind {
                    TokenKind::IntLit(val, _) if val > 0 => {
                        self.advance();
                        val as u64
                    }
                    _ => {
                        return Err(SyntaxError::InvalidArraySize(n_tok.span));
                    }
                };
                self.consume(&TokenKind::RBracket, "]")?;
                Ok(Ty::Array(Box::new(elem_ty), n))
            }
            _ => Err(SyntaxError::UnexpectedToken {
                expected: "type",
                found: Box::new(tok.kind),
                span: tok.span,
            }),
        }
    }

    fn parse_block(&mut self) -> Result<(Vec<Spanned<Stmt>>, Span), SyntaxError> {
        let lbrace = self.consume(&TokenKind::LBrace, "{")?;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            stmts.push(self.parse_stmt()?);
        }
        let rbrace = self.consume(&TokenKind::RBrace, "}")?;
        Ok((stmts, lbrace.span.merge(rbrace.span)))
    }

    fn parse_stmt(&mut self) -> Result<Spanned<Stmt>, SyntaxError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Let => {
                let let_tok = self.advance();
                let is_mut = if self.check(&TokenKind::Mut) {
                    self.advance();
                    true
                } else {
                    false
                };

                let name = match self.peek().kind.clone() {
                    TokenKind::Ident(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        let t = self.peek();
                        return Err(SyntaxError::UnexpectedToken {
                            expected: "variable name",
                            found: Box::new(t.kind.clone()),
                            span: t.span,
                        });
                    }
                };

                self.consume(&TokenKind::Colon, ":")?;
                let ty = self.parse_type()?;
                self.consume(&TokenKind::Eq, "=")?;
                let init = self.parse_expr()?;
                let semi = self.consume(&TokenKind::Semi, ";")?;

                let span = let_tok.span.merge(semi.span);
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
                let if_tok = self.advance();
                let cond = self.parse_expr()?;
                self.enter_depth(if_tok.span)?;
                let (then_block, then_span) = self.parse_block()?;
                self.leave_depth();

                let mut end_span = then_span;
                let else_block = if self.check(&TokenKind::Else) {
                    self.advance();
                    self.enter_depth(self.peek().span)?;
                    let (else_stmts, else_span) = self.parse_block()?;
                    self.leave_depth();
                    end_span = else_span;
                    Some(else_stmts)
                } else {
                    None
                };

                let span = if_tok.span.merge(end_span);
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
                let while_tok = self.advance();
                let cond = self.parse_expr()?;
                let mut invariants = Vec::new();
                while self.check(&TokenKind::Invariant) {
                    self.advance();
                    let inv = self.parse_spec()?;
                    self.consume(&TokenKind::Semi, ";")?;
                    invariants.push(inv);
                }
                self.consume(&TokenKind::Decreases, "decreases")?;
                let decreases = self.parse_expr()?;
                self.consume(&TokenKind::Semi, ";")?;

                self.enter_depth(while_tok.span)?;
                let (body, body_span) = self.parse_block()?;
                self.leave_depth();

                let span = while_tok.span.merge(body_span);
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
                let assert_tok = self.advance();
                let spec = self.parse_spec()?;
                let semi = self.consume(&TokenKind::Semi, ";")?;
                let span = assert_tok.span.merge(semi.span);
                Ok(Spanned::new(Stmt::Assert(spec), span))
            }
            TokenKind::Return => {
                let ret_tok = self.advance();
                let (val, end_span) = if self.check(&TokenKind::Semi) {
                    let semi = self.advance();
                    (None, semi.span)
                } else {
                    let expr = self.parse_expr()?;
                    let semi = self.consume(&TokenKind::Semi, ";")?;
                    (Some(expr), semi.span)
                };
                let span = ret_tok.span.merge(end_span);
                Ok(Spanned::new(Stmt::Return(val), span))
            }
            TokenKind::Ident(_) => {
                // Must be an assignment: lvalue = expr;
                let (lval, lval_span) = self.parse_lvalue()?;
                self.consume(&TokenKind::Eq, "=")?;
                let rhs = self.parse_expr()?;
                let semi = self.consume(&TokenKind::Semi, ";")?;
                let span = lval_span.merge(semi.span);
                Ok(Spanned::new(
                    Stmt::Assign {
                        lhs: Spanned::new(lval, lval_span),
                        rhs,
                    },
                    span,
                ))
            }
            _ => Err(SyntaxError::UnexpectedToken {
                expected: "statement",
                found: Box::new(tok.kind),
                span: tok.span,
            }),
        }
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
            let idx = self.parse_expr()?;
            let rbrack = self.consume(&TokenKind::RBracket, "]")?;
            let span = ident_span.merge(rbrack.span);
            Ok((LValue::Index(ident, Box::new(idx)), span))
        } else {
            Ok((LValue::Var(ident), ident_span))
        }
    }

    fn parse_expr(&mut self) -> Result<Spanned<Expr>, SyntaxError> {
        self.enter_depth(self.peek().span)?;
        let res = self.parse_expr_prec(0);
        self.leave_depth();
        res
    }

    fn parse_expr_prec(&mut self, min_bp: u8) -> Result<Spanned<Expr>, SyntaxError> {
        let mut lhs = self.parse_expr_prefix()?;

        loop {
            // Postfix 'as' cast
            if self.check(&TokenKind::As) {
                if min_bp > 20 {
                    break;
                }
                self.advance();
                let ty = self.parse_type()?;
                let span = lhs.span.merge(self.tokens[self.pos - 1].span);
                lhs = Spanned::new(Expr::Cast(Box::new(lhs), ty), span);
                continue;
            }

            // Postfix array indexing expr[idx]
            if self.check(&TokenKind::LBracket) {
                if min_bp > 20 {
                    break;
                }
                self.advance();
                let idx = self.parse_expr()?;
                let rbrack = self.consume(&TokenKind::RBracket, "]")?;
                let span = lhs.span.merge(rbrack.span);
                lhs = Spanned::new(Expr::Index(Box::new(lhs), Box::new(idx)), span);
                continue;
            }

            let op_info = get_binop_info(&self.peek().kind);

            if let Some((op, l_bp, r_bp, non_assoc)) = op_info {
                if l_bp < min_bp {
                    break;
                }
                let _op_tok = self.advance();
                let rhs = self.parse_expr_prec(r_bp)?;

                // Non-associative check
                if non_assoc {
                    let next_tok = self.peek();
                    let is_next_comp = matches!(
                        next_tok.kind,
                        TokenKind::EqEq
                            | TokenKind::BangEq
                            | TokenKind::Lt
                            | TokenKind::LtEq
                            | TokenKind::Gt
                            | TokenKind::GtEq
                    );
                    if is_next_comp {
                        return Err(SyntaxError::NonAssociative(next_tok.span));
                    }
                }

                let span = lhs.span.merge(rhs.span);
                lhs = Spanned::new(Expr::BinOp(op, Box::new(lhs), Box::new(rhs)), span);
                continue;
            }

            break;
        }

        Ok(lhs)
    }

    fn parse_expr_prefix(&mut self) -> Result<Spanned<Expr>, SyntaxError> {
        self.enter_depth(self.peek().span)?;
        let res = self.parse_expr_prefix_inner();
        self.leave_depth();
        res
    }

    fn parse_expr_prefix_inner(&mut self) -> Result<Spanned<Expr>, SyntaxError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Minus => {
                let op_tok = self.advance();
                let inner = self.parse_expr_prec(19)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(Expr::UnOp(UnOp::Neg, Box::new(inner)), span))
            }
            TokenKind::Bang => {
                let op_tok = self.advance();
                let inner = self.parse_expr_prec(19)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(Expr::UnOp(UnOp::Not, Box::new(inner)), span))
            }
            TokenKind::Tilde => {
                let op_tok = self.advance();
                let inner = self.parse_expr_prec(19)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(
                    Expr::UnOp(UnOp::BitNot, Box::new(inner)),
                    span,
                ))
            }
            TokenKind::BoolLit(b) => {
                self.advance();
                Ok(Spanned::new(Expr::Literal(Literal::Bool(b)), tok.span))
            }
            TokenKind::IntLit(val, ty) => {
                self.advance();
                Ok(Spanned::new(Expr::Literal(Literal::Int(val, ty)), tok.span))
            }
            TokenKind::Ident(name) => {
                self.advance();
                if self.check(&TokenKind::LParen) {
                    // Function call: name(args)
                    self.advance();
                    let mut args = Vec::new();
                    if !self.check(&TokenKind::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.check(&TokenKind::Comma) {
                                self.advance();
                                if self.check(&TokenKind::RParen) {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let rparen = self.consume(&TokenKind::RParen, ")")?;
                    let span = tok.span.merge(rparen.span);
                    Ok(Spanned::new(Expr::Call(name, args), span))
                } else {
                    Ok(Spanned::new(Expr::Var(name), tok.span))
                }
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                let rparen = self.consume(&TokenKind::RParen, ")")?;
                let span = tok.span.merge(rparen.span);
                // Keep the inner expression with parenthesized span
                Ok(Spanned::new(inner.node, span))
            }
            _ => Err(SyntaxError::UnexpectedToken {
                expected: "expression",
                found: Box::new(tok.kind),
                span: tok.span,
            }),
        }
    }

    fn parse_spec(&mut self) -> Result<Spanned<Spec>, SyntaxError> {
        self.enter_depth(self.peek().span)?;
        let res = self.parse_spec_prec(0);
        self.leave_depth();
        res
    }

    fn parse_spec_prec(&mut self, min_bp: u8) -> Result<Spanned<Spec>, SyntaxError> {
        let mut lhs = self.parse_spec_prefix()?;

        loop {
            // Postfix 'as' cast
            if self.check(&TokenKind::As) {
                if min_bp > 20 {
                    break;
                }
                self.advance();
                let ty = self.parse_type()?;
                let span = lhs.span.merge(self.tokens[self.pos - 1].span);
                lhs = Spanned::new(Spec::Cast(Box::new(lhs), ty), span);
                continue;
            }

            // Postfix array indexing spec[idx]
            if self.check(&TokenKind::LBracket) {
                if min_bp > 20 {
                    break;
                }
                self.advance();
                let idx = self.parse_spec()?;
                let rbrack = self.consume(&TokenKind::RBracket, "]")?;
                let span = lhs.span.merge(rbrack.span);
                lhs = Spanned::new(Spec::Index(Box::new(lhs), Box::new(idx)), span);
                continue;
            }

            let op_info = get_specop_info(&self.peek().kind);

            if let Some((op, l_bp, r_bp, non_assoc)) = op_info {
                if l_bp < min_bp {
                    break;
                }
                let _op_tok = self.advance();
                let rhs = self.parse_spec_prec(r_bp)?;

                // Non-associative check
                if non_assoc {
                    let next_tok = self.peek();
                    let is_next_comp = matches!(
                        next_tok.kind,
                        TokenKind::EqEq
                            | TokenKind::BangEq
                            | TokenKind::Lt
                            | TokenKind::LtEq
                            | TokenKind::Gt
                            | TokenKind::GtEq
                    );
                    if is_next_comp {
                        return Err(SyntaxError::NonAssociative(next_tok.span));
                    }
                }

                let span = lhs.span.merge(rhs.span);
                if let Some(binop) = op {
                    lhs = Spanned::new(Spec::BinOp(binop, Box::new(lhs), Box::new(rhs)), span);
                } else {
                    lhs = Spanned::new(Spec::Implies(Box::new(lhs), Box::new(rhs)), span);
                }
                continue;
            }

            break;
        }

        Ok(lhs)
    }

    fn parse_spec_prefix(&mut self) -> Result<Spanned<Spec>, SyntaxError> {
        self.enter_depth(self.peek().span)?;
        let res = self.parse_spec_prefix_inner();
        self.leave_depth();
        res
    }

    fn parse_spec_prefix_inner(&mut self) -> Result<Spanned<Spec>, SyntaxError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Minus => {
                let op_tok = self.advance();
                let inner = self.parse_spec_prec(20)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(Spec::UnOp(UnOp::Neg, Box::new(inner)), span))
            }
            TokenKind::Bang => {
                let op_tok = self.advance();
                let inner = self.parse_spec_prec(20)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(Spec::UnOp(UnOp::Not, Box::new(inner)), span))
            }
            TokenKind::Tilde => {
                let op_tok = self.advance();
                let inner = self.parse_spec_prec(20)?;
                let span = op_tok.span.merge(inner.span);
                Ok(Spanned::new(
                    Spec::UnOp(UnOp::BitNot, Box::new(inner)),
                    span,
                ))
            }
            TokenKind::BoolLit(b) => {
                self.advance();
                Ok(Spanned::new(Spec::Literal(Literal::Bool(b)), tok.span))
            }
            TokenKind::IntLit(val, ty) => {
                self.advance();
                Ok(Spanned::new(Spec::Literal(Literal::Int(val, ty)), tok.span))
            }
            TokenKind::Result => {
                self.advance();
                Ok(Spanned::new(Spec::Result, tok.span))
            }
            TokenKind::Old => {
                self.advance();
                self.consume(&TokenKind::LParen, "(")?;
                let inner = self.parse_spec()?;
                let rparen = self.consume(&TokenKind::RParen, ")")?;
                let span = tok.span.merge(rparen.span);
                Ok(Spanned::new(Spec::Old(Box::new(inner)), span))
            }
            TokenKind::Forall => {
                self.advance();
                let var = match self.peek().kind.clone() {
                    TokenKind::Ident(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        let t = self.peek();
                        return Err(SyntaxError::UnexpectedToken {
                            expected: "variable name",
                            found: Box::new(t.kind.clone()),
                            span: t.span,
                        });
                    }
                };
                self.consume(&TokenKind::In, "in")?;
                let lo = self.parse_spec()?;
                self.consume(&TokenKind::DotDot, "..")?;
                let hi = self.parse_spec()?;
                self.consume(&TokenKind::Colon, ":")?;
                let body = self.parse_spec()?;
                let span = tok.span.merge(body.span);
                Ok(Spanned::new(
                    Spec::ForAll {
                        var,
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        body: Box::new(body),
                    },
                    span,
                ))
            }
            TokenKind::Exists => {
                self.advance();
                let var = match self.peek().kind.clone() {
                    TokenKind::Ident(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        let t = self.peek();
                        return Err(SyntaxError::UnexpectedToken {
                            expected: "variable name",
                            found: Box::new(t.kind.clone()),
                            span: t.span,
                        });
                    }
                };
                self.consume(&TokenKind::In, "in")?;
                let lo = self.parse_spec()?;
                self.consume(&TokenKind::DotDot, "..")?;
                let hi = self.parse_spec()?;
                self.consume(&TokenKind::Colon, ":")?;
                let body = self.parse_spec()?;
                let span = tok.span.merge(body.span);
                Ok(Spanned::new(
                    Spec::Exists {
                        var,
                        lo: Box::new(lo),
                        hi: Box::new(hi),
                        body: Box::new(body),
                    },
                    span,
                ))
            }
            TokenKind::Ident(name) => {
                self.advance();
                if self.check(&TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    if !self.check(&TokenKind::RParen) {
                        loop {
                            args.push(self.parse_spec()?);
                            if self.check(&TokenKind::Comma) {
                                self.advance();
                                if self.check(&TokenKind::RParen) {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let rparen = self.consume(&TokenKind::RParen, ")")?;
                    let span = tok.span.merge(rparen.span);
                    Ok(Spanned::new(Spec::Call(name, args), span))
                } else {
                    Ok(Spanned::new(Spec::Var(name), tok.span))
                }
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_spec()?;
                let rparen = self.consume(&TokenKind::RParen, ")")?;
                let span = tok.span.merge(rparen.span);
                Ok(Spanned::new(inner.node, span))
            }
            _ => Err(SyntaxError::UnexpectedToken {
                expected: "spec expression",
                found: Box::new(tok.kind),
                span: tok.span,
            }),
        }
    }
}
