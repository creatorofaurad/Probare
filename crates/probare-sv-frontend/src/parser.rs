//! Recursive-descent SystemVerilog-2017 parser with Pratt expression climbing
//! and first-class SVA sequence/property AST.

use crate::lexer::{SvLexError, SvNumber, SvToken, SvTokenKind};

/// Parse diagnostic.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum SvParseError {
    Lex(SvLexError),
    Unexpected {
        expected: String,
        found: String,
        lo: u32,
    },
    Unsupported {
        feature: String,
        lo: u32,
    },
    Unclosed {
        lo: u32,
    },
}

/// A design = list of design units.
#[derive(Debug, Clone)]
pub struct SvDesign {
    /// Top-level modules, interfaces, packages, programs, classes.
    pub units: Vec<DesignUnit>,
}

/// Top-level unit kinds.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum DesignUnit {
    Module {
        name: String,
        ports: Vec<Port>,
        items: Vec<SvItem>,
    },
    Interface {
        name: String,
        items: Vec<SvItem>,
        modports: Vec<Modport>,
    },
    Package {
        name: String,
        items: Vec<SvItem>,
    },
    Program {
        name: String,
        items: Vec<SvItem>,
    },
    Class {
        name: String,
        extends: Option<String>,
        items: Vec<SvItem>,
    },
}

/// Port declaration.
#[derive(Debug, Clone)]
pub struct Port {
    /// Port direction.
    pub dir: Dir,
    /// Port type.
    pub ty: SvType,
    /// Port name.
    pub name: String,
}

/// Port direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Dir {
    Input,
    Output,
    Inout,
    Ref,
}

/// Interface modport.
#[derive(Debug, Clone)]
pub struct Modport {
    /// Modport name.
    pub name: String,
    /// Signal direction views.
    pub views: Vec<(String, Dir)>,
}

/// SV types (packed/unpacked dims).
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvType {
    Logic {
        signed: bool,
        packed: Vec<(i64, i64)>,
        unpacked: Vec<(i64, i64)>,
    },
    Bit {
        signed: bool,
    },
    Int {
        signed: bool,
    },
    Byte,
    ShortInt,
    LongInt,
    Real,
    String,
    Struct {
        packed: bool,
        fields: Vec<(String, SvType)>,
    },
    Union {
        packed: bool,
        fields: Vec<(String, SvType)>,
    },
    Enum {
        base: Box<SvType>,
        variants: Vec<(String, Option<i64>)>,
    },
    Named(String),
    Void,
}

/// Module/interface/package items.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvItem {
    NetDecl {
        ty: SvType,
        name: String,
    },
    VarDecl {
        ty: SvType,
        name: String,
        init: Option<SvExpr>,
    },
    Param {
        local: bool,
        ty: SvType,
        name: String,
        value: SvExpr,
    },
    Typedef {
        ty: SvType,
        name: String,
    },
    Always {
        kind: AlwaysKind,
        body: Box<SvStmt>,
    },
    Initial(Box<SvStmt>),
    ContinuousAssign {
        lhs: SvExpr,
        rhs: SvExpr,
    },
    Generate(Vec<Generate>),
    Instance {
        module: String,
        name: String,
        conns: Vec<(String, SvExpr)>,
    },
    AssertImmediate {
        expr: SvExpr,
        action: Option<Box<SvStmt>>,
    },
    AssertConcurrent {
        prop: SvProperty,
        kind: ConcKind,
    },
    Sequence {
        name: String,
        body: SvSequence,
    },
    Property {
        name: String,
        body: SvProperty,
    },
    Function {
        name: String,
        automatic: bool,
        ret: SvType,
        body: Vec<SvStmt>,
    },
    Task {
        name: String,
        automatic: bool,
        body: Vec<SvStmt>,
    },
    Bind {
        target: String,
        instance: String,
    },
}

/// Always block flavor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum AlwaysKind {
    Comb,
    Ff,
    Latch,
    Plain,
    Star,
    Posedge(String),
    Negedge(String),
}

/// Concurrent assertion kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ConcKind {
    Assert,
    Assume,
    Cover,
}

/// Generate constructs.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum Generate {
    For {
        var: String,
        init: SvExpr,
        cond: SvExpr,
        step: SvExpr,
        body: Vec<SvItem>,
    },
    If {
        cond: SvExpr,
        then_b: Vec<SvItem>,
        else_b: Vec<SvItem>,
    },
    Case {
        scrut: SvExpr,
        arms: Vec<(SvExpr, Vec<SvItem>)>,
    },
}

/// SVA sequences.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvSequence {
    Expr(SvExpr),
    Delay {
        lo: u32,
        hi: Option<u32>,
        next: Box<SvSequence>,
    },
    ConsecRep {
        seq: Box<SvSequence>,
        lo: u32,
        hi: Option<u32>,
    },
    GotoRep {
        seq: Box<SvSequence>,
        lo: u32,
        hi: Option<u32>,
    },
    NonConsecRep {
        seq: Box<SvSequence>,
        lo: u32,
        hi: Option<u32>,
    },
    Throughout {
        cond: SvExpr,
        seq: Box<SvSequence>,
    },
    Within {
        a: Box<SvSequence>,
        b: Box<SvSequence>,
    },
    And(Box<SvSequence>, Box<SvSequence>),
    Or(Box<SvSequence>, Box<SvSequence>),
    FirstMatch(Box<SvSequence>),
}

/// SVA properties.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvProperty {
    Seq(SvSequence),
    Not(Box<SvProperty>),
    And(Box<SvProperty>, Box<SvProperty>),
    Or(Box<SvProperty>, Box<SvProperty>),
    Implies(Box<SvProperty>, Box<SvProperty>),
    Iff(Box<SvProperty>, Box<SvProperty>),
    OverlapImp(Box<SvSequence>, Box<SvProperty>),
    NonOverlapImp(Box<SvSequence>, Box<SvProperty>),
    DisableIff {
        cond: SvExpr,
        body: Box<SvProperty>,
    },
    Until {
        weak: bool,
        strong: bool,
        a: Box<SvProperty>,
        b: Box<SvProperty>,
    },
    Eventually {
        strong: bool,
        body: Box<SvProperty>,
    },
    Nexttime {
        strong: bool,
        body: Box<SvProperty>,
    },
    IfElse {
        cond: SvExpr,
        t: Box<SvProperty>,
        e: Box<SvProperty>,
    },
}

/// Statements.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvStmt {
    Block(Vec<SvStmt>),
    Assign {
        lhs: SvExpr,
        rhs: SvExpr,
        nonblocking: bool,
    },
    If {
        cond: SvExpr,
        t: Box<SvStmt>,
        e: Option<Box<SvStmt>>,
    },
    Case {
        scrut: SvExpr,
        arms: Vec<(Vec<SvExpr>, SvStmt)>,
        default: Option<Box<SvStmt>>,
    },
    For {
        init: Box<SvStmt>,
        cond: SvExpr,
        step: Box<SvStmt>,
        body: Box<SvStmt>,
    },
    While {
        cond: SvExpr,
        body: Box<SvStmt>,
    },
    Repeat {
        count: SvExpr,
        body: Box<SvStmt>,
    },
    EventCtrl {
        edge: String,
        body: Box<SvStmt>,
    },
    Expr(SvExpr),
    Empty,
}

/// Expressions.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum SvExpr {
    Num(SvNumber),
    Ident(String),
    Str(String),
    Bin {
        op: String,
        a: Box<SvExpr>,
        b: Box<SvExpr>,
    },
    Un {
        op: String,
        a: Box<SvExpr>,
    },
    Cond {
        c: Box<SvExpr>,
        t: Box<SvExpr>,
        e: Box<SvExpr>,
    },
    Index {
        base: Box<SvExpr>,
        idx: Box<SvExpr>,
    },
    PartSel {
        base: Box<SvExpr>,
        hi: Box<SvExpr>,
        lo: Box<SvExpr>,
    },
    Concat(Vec<SvExpr>),
    Replicate {
        count: Box<SvExpr>,
        inner: Box<SvExpr>,
    },
    Call {
        name: String,
        args: Vec<SvExpr>,
    },
    Field {
        base: Box<SvExpr>,
        name: String,
    },
}

/// Parser state.
pub struct SvParser {
    toks: Vec<SvToken>,
    pos: usize,
    /// Collected parse diagnostics.
    pub errors: Vec<SvParseError>,
}

impl SvParser {
    /// Construct from token stream.
    pub fn new(mut toks: Vec<SvToken>) -> SvParser {
        if !matches!(toks.last().map(|t| &t.kind), Some(SvTokenKind::Eof)) {
            toks.push(SvToken {
                kind: SvTokenKind::Eof,
                lo: 0,
                hi: 0,
            });
        }
        SvParser {
            toks,
            pos: 0,
            errors: Vec::new(),
        }
    }

    fn peek(&self) -> &SvTokenKind {
        &self.toks[self.pos.min(self.toks.len() - 1)].kind
    }
    fn peek_at(&self, n: usize) -> &SvTokenKind {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].kind
    }
    fn lo(&self) -> u32 {
        self.toks[self.pos.min(self.toks.len() - 1)].lo
    }
    fn bump(&mut self) -> SvToken {
        let idx = self.pos.min(self.toks.len() - 1);
        let t = self.toks[idx].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn at_kw(&self, k: &str) -> bool {
        matches!(self.peek(), SvTokenKind::Kw(w) if *w == k)
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        if self.at_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn eat(&mut self, k: &SvTokenKind) -> bool {
        if self.peek() == k {
            self.bump();
            true
        } else {
            false
        }
    }

    fn skip_directives(&mut self) {
        while matches!(self.peek(), SvTokenKind::Directive(_)) {
            self.bump();
        }
    }

    /// Parse all design units until `Eof`.
    pub fn parse_design(&mut self) -> SvDesign {
        let mut units = Vec::new();
        loop {
            self.skip_directives();
            if matches!(self.peek(), SvTokenKind::Eof) {
                break;
            }
            let before = self.pos;
            if self.at_kw("module") || self.at_kw("macromodule") {
                units.push(self.parse_module());
            } else if self.at_kw("interface") {
                units.push(self.parse_interface());
            } else if self.at_kw("package") {
                units.push(self.parse_package());
            } else if self.at_kw("program") {
                units.push(self.parse_program());
            } else if self.at_kw("class") || self.at_kw("virtual") {
                units.push(self.parse_class());
            } else if self.at_kw("import") || self.at_kw("bind") || self.at_kw("typedef") {
                let _ = self.parse_items_single();
            } else {
                self.errors.push(SvParseError::Unexpected {
                    expected: "design unit".into(),
                    found: format!("{:?}", self.peek()),
                    lo: self.lo(),
                });
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        SvDesign { units }
    }

    fn parse_module(&mut self) -> DesignUnit {
        self.bump(); // module
        let name = self.ident();
        let mut items = Vec::new();
        // Optional `#(parameter ...)` header.
        if self.eat(&SvTokenKind::Hash) && self.eat(&SvTokenKind::LParen) {
            while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                let _ = self.eat_kw("parameter") || self.eat_kw("localparam");
                let ty = self.parse_optional_type();
                let pname = self.ident();
                let val = if self.eat(&SvTokenKind::BlockAssign) {
                    self.parse_expr()
                } else {
                    SvExpr::Ident("0".into())
                };
                items.push(SvItem::Param {
                    local: false,
                    ty,
                    name: pname,
                    value: val,
                });
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            let _ = self.eat(&SvTokenKind::RParen);
        }
        let ports = self.parse_ports();
        let _ = self.eat(&SvTokenKind::Semi);
        items.extend(self.parse_items_until("endmodule"));
        DesignUnit::Module { name, ports, items }
    }

    fn parse_interface(&mut self) -> DesignUnit {
        self.bump();
        let name = self.ident();
        let _ = self.parse_ports();
        let _ = self.eat(&SvTokenKind::Semi);
        let mut items = Vec::new();
        let mut modports = Vec::new();
        while !self.at_kw("endinterface") && !matches!(self.peek(), SvTokenKind::Eof) {
            self.skip_directives();
            if self.at_kw("endinterface") {
                break;
            }
            let before = self.pos;
            if self.at_kw("modport") {
                modports.push(self.parse_modport());
            } else {
                items.extend(self.parse_items_single());
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.expect_kw("endinterface");
        DesignUnit::Interface {
            name,
            items,
            modports,
        }
    }

    fn parse_modport(&mut self) -> Modport {
        self.bump(); // modport
        let name = self.ident();
        let mut views = Vec::new();
        if self.eat(&SvTokenKind::LParen) {
            let mut cur_dir = Dir::Input;
            while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                if self.eat_kw("input") {
                    cur_dir = Dir::Input;
                } else if self.eat_kw("output") {
                    cur_dir = Dir::Output;
                } else if self.eat_kw("inout") {
                    cur_dir = Dir::Inout;
                } else if self.eat_kw("ref") {
                    cur_dir = Dir::Ref;
                }
                let sig = self.ident();
                views.push((sig, cur_dir));
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            let _ = self.eat(&SvTokenKind::RParen);
        }
        self.expect_semi();
        Modport { name, views }
    }

    fn parse_package(&mut self) -> DesignUnit {
        self.bump();
        let name = self.ident();
        let _ = self.eat(&SvTokenKind::Semi);
        let items = self.parse_items_until("endpackage");
        DesignUnit::Package { name, items }
    }

    fn parse_program(&mut self) -> DesignUnit {
        self.bump();
        let name = self.ident();
        let _ = self.parse_ports();
        let _ = self.eat(&SvTokenKind::Semi);
        let items = self.parse_items_until("endprogram");
        DesignUnit::Program { name, items }
    }

    fn parse_class(&mut self) -> DesignUnit {
        let _ = self.eat_kw("virtual");
        self.bump(); // class
        let name = self.ident();
        let extends = if self.eat_kw("extends") {
            Some(self.ident())
        } else {
            None
        };
        if self.eat_kw("implements") {
            let _ = self.ident();
        }
        let _ = self.eat(&SvTokenKind::Semi);
        let items = self.parse_items_until("endclass");
        DesignUnit::Class {
            name,
            extends,
            items,
        }
    }

    fn parse_items_until(&mut self, end: &str) -> Vec<SvItem> {
        let mut items = Vec::new();
        while !self.at_kw(end) && !matches!(self.peek(), SvTokenKind::Eof) {
            self.skip_directives();
            if self.at_kw(end) || matches!(self.peek(), SvTokenKind::Eof) {
                break;
            }
            let before = self.pos;
            items.extend(self.parse_items_single());
            if self.pos == before {
                self.bump();
            }
        }
        self.expect_kw(end);
        // Optional `: label` after endmodule/endpackage/etc.
        if self.eat(&SvTokenKind::Colon) {
            let _ = self.ident();
        }
        items
    }

    fn parse_ports(&mut self) -> Vec<Port> {
        let mut ports = Vec::new();
        if self.eat(&SvTokenKind::LParen) {
            let mut cur_dir = Dir::Input;
            while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                if self.eat_kw("input") {
                    cur_dir = Dir::Input;
                } else if self.eat_kw("output") {
                    cur_dir = Dir::Output;
                } else if self.eat_kw("inout") {
                    cur_dir = Dir::Inout;
                } else if self.eat_kw("ref") {
                    cur_dir = Dir::Ref;
                }
                let ty = self.parse_optional_type();
                let name = self.ident();
                let _ = self.parse_unpacked_dims();
                ports.push(Port {
                    dir: cur_dir,
                    ty,
                    name,
                });
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            let _ = self.eat(&SvTokenKind::RParen);
        }
        ports
    }

    fn parse_packed_dims(&mut self) -> Vec<(i64, i64)> {
        let mut dims = Vec::new();
        while self.eat(&SvTokenKind::LBracket) {
            let hi = eval_const_i64(&self.parse_expr()).unwrap_or(31);
            let lo = if self.eat(&SvTokenKind::Colon) {
                eval_const_i64(&self.parse_expr()).unwrap_or(0)
            } else {
                0
            };
            let _ = self.eat(&SvTokenKind::RBracket);
            dims.push((hi, lo));
        }
        dims
    }

    fn parse_unpacked_dims(&mut self) -> Vec<(i64, i64)> {
        self.parse_packed_dims()
    }

    fn parse_optional_type(&mut self) -> SvType {
        let _ = self.eat_kw("var");
        let _ = self.eat_kw("wire") || self.eat_kw("tri");
        let _ = self.eat_kw("rand") || self.eat_kw("randc") || self.eat_kw("local") || self.eat_kw("protected") || self.eat_kw("static") || self.eat_kw("const");
        if self.eat_kw("logic") || self.eat_kw("reg") {
            let signed = self.eat_kw("signed");
            let _ = self.eat_kw("unsigned");
            let packed = self.parse_packed_dims();
            SvType::Logic {
                signed,
                packed,
                unpacked: vec![],
            }
        } else if self.eat_kw("bit") {
            let signed = self.eat_kw("signed");
            let _ = self.parse_packed_dims();
            SvType::Bit { signed }
        } else if self.eat_kw("int") || self.eat_kw("integer") {
            let signed = !self.eat_kw("unsigned");
            let _ = self.eat_kw("signed");
            SvType::Int { signed }
        } else if self.eat_kw("byte") {
            SvType::Byte
        } else if self.eat_kw("shortint") {
            SvType::ShortInt
        } else if self.eat_kw("longint") {
            SvType::LongInt
        } else if self.eat_kw("real") || self.eat_kw("shortreal") {
            SvType::Real
        } else if self.eat_kw("string") {
            SvType::String
        } else if self.eat_kw("void") {
            SvType::Void
        } else if self.eat_kw("enum") {
            let base = if self.at_kw("logic") || self.at_kw("int") || self.at_kw("bit") {
                Box::new(self.parse_optional_type())
            } else {
                Box::new(SvType::Int { signed: false })
            };
            let mut variants = Vec::new();
            if self.eat(&SvTokenKind::LBrace) {
                while !matches!(self.peek(), SvTokenKind::RBrace | SvTokenKind::Eof) {
                    let vname = self.ident();
                    let val = if self.eat(&SvTokenKind::BlockAssign) {
                        eval_const_i64(&self.parse_expr())
                    } else {
                        None
                    };
                    variants.push((vname, val));
                    if !self.eat(&SvTokenKind::Comma) {
                        break;
                    }
                }
                let _ = self.eat(&SvTokenKind::RBrace);
            }
            SvType::Enum { base, variants }
        } else if self.eat_kw("struct") || self.eat_kw("union") {
            let is_union = false;
            let packed = self.eat_kw("packed");
            let mut fields = Vec::new();
            if self.eat(&SvTokenKind::LBrace) {
                while !matches!(self.peek(), SvTokenKind::RBrace | SvTokenKind::Eof) {
                    let fty = self.parse_optional_type();
                    let fname = self.ident();
                    self.expect_semi();
                    fields.push((fname, fty));
                }
                let _ = self.eat(&SvTokenKind::RBrace);
            }
            if is_union {
                SvType::Union { packed, fields }
            } else {
                SvType::Struct { packed, fields }
            }
        } else {
            let signed = self.eat_kw("signed");
            let packed = self.parse_packed_dims();
            SvType::Logic {
                signed,
                packed,
                unpacked: vec![],
            }
        }
    }

    /// Parse one or more items (comma-separated declarations yield one `SvItem` each).
    fn parse_items_single(&mut self) -> Vec<SvItem> {
        // Optional `import pkg::*;`
        if self.eat_kw("import") {
            while !matches!(self.peek(), SvTokenKind::Semi | SvTokenKind::Eof) {
                self.bump();
            }
            self.expect_semi();
            return Vec::new();
        }
        // Optional `genvar i;`
        if self.eat_kw("genvar") {
            let name = self.ident();
            self.expect_semi();
            return vec![SvItem::VarDecl {
                ty: SvType::Int { signed: true },
                name,
                init: None,
            }];
        }
        // Port direction declarations in non-ANSI modules (`input clk;`, `output [7:0] q;`).
        if self.eat_kw("input") || self.eat_kw("output") || self.eat_kw("inout") {
            let ty = self.parse_optional_type();
            let mut out = Vec::new();
            loop {
                let name = self.ident();
                let _ = self.parse_unpacked_dims();
                out.push(SvItem::VarDecl {
                    ty: ty.clone(),
                    name,
                    init: None,
                });
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            self.expect_semi();
            return out;
        }
        // Always blocks.
        if self.at_kw("always_comb")
            || self.at_kw("always_ff")
            || self.at_kw("always_latch")
            || self.at_kw("always")
        {
            let mut kind = if self.at_kw("always_comb") {
                AlwaysKind::Comb
            } else if self.at_kw("always_ff") {
                AlwaysKind::Ff
            } else if self.at_kw("always_latch") {
                AlwaysKind::Latch
            } else {
                AlwaysKind::Plain
            };
            self.bump();
            if self.eat(&SvTokenKind::AtStar) {
                kind = AlwaysKind::Star;
            } else if self.eat(&SvTokenKind::At) {
                if self.eat(&SvTokenKind::Star) {
                    kind = AlwaysKind::Star;
                } else if self.eat(&SvTokenKind::LParen) {
                    if self.eat(&SvTokenKind::Star) {
                        kind = AlwaysKind::Star;
                    } else if self.eat_kw("posedge") {
                        let clk = self.ident();
                        kind = AlwaysKind::Posedge(clk);
                    } else if self.eat_kw("negedge") {
                        let clk = self.ident();
                        kind = AlwaysKind::Negedge(clk);
                    }
                    // Skip remaining sensitivity terms (e.g. `or negedge rst_n`).
                    let mut depth = 1u32;
                    while depth > 0 && !matches!(self.peek(), SvTokenKind::Eof) {
                        match self.bump().kind {
                            SvTokenKind::LParen => depth += 1,
                            SvTokenKind::RParen => depth -= 1,
                            _ => {}
                        }
                    }
                }
            }
            let body = self.parse_stmt();
            return vec![SvItem::Always {
                kind,
                body: Box::new(body),
            }];
        }
        if self.eat_kw("initial") {
            let body = self.parse_stmt();
            return vec![SvItem::Initial(Box::new(body))];
        }
        if self.eat_kw("assign") {
            let lhs = self.parse_expr();
            let _ = self.eat(&SvTokenKind::BlockAssign);
            let rhs = self.parse_expr();
            self.expect_semi();
            return vec![SvItem::ContinuousAssign { lhs, rhs }];
        }
        // Concurrent assertions: `assert/assume/cover property (...)` or immediate `assert (...)`.
        if self.at_kw("assert") || self.at_kw("assume") || self.at_kw("cover") {
            let ckind = if self.at_kw("assert") {
                ConcKind::Assert
            } else if self.at_kw("assume") {
                ConcKind::Assume
            } else {
                ConcKind::Cover
            };
            self.bump();
            if self.eat_kw("property") {
                let _ = self.eat(&SvTokenKind::LParen);
                let prop = self.parse_property();
                let _ = self.eat(&SvTokenKind::RParen);
                self.expect_semi();
                return vec![SvItem::AssertConcurrent { prop, kind: ckind }];
            }
            let expr = self.parse_expr();
            let action = if self.eat_kw("else") {
                Some(Box::new(self.parse_stmt()))
            } else {
                self.expect_semi();
                None
            };
            return vec![SvItem::AssertImmediate { expr, action }];
        }
        if self.eat_kw("sequence") {
            let name = self.ident();
            let _ = self.eat(&SvTokenKind::Semi);
            let body = self.parse_sequence();
            let _ = self.eat(&SvTokenKind::Semi);
            self.expect_kw("endsequence");
            return vec![SvItem::Sequence { name, body }];
        }
        if self.eat_kw("property") {
            let name = self.ident();
            let _ = self.eat(&SvTokenKind::Semi);
            let body = self.parse_property();
            let _ = self.eat(&SvTokenKind::Semi);
            self.expect_kw("endproperty");
            return vec![SvItem::Property { name, body }];
        }
        if self.eat_kw("generate") {
            let g = self.parse_generate();
            self.expect_kw("endgenerate");
            return vec![SvItem::Generate(g)];
        }
        if self.at_kw("parameter") || self.at_kw("localparam") {
            let local = self.at_kw("localparam");
            self.bump();
            let ty = self.parse_optional_type();
            let mut out = Vec::new();
            loop {
                let name = self.ident();
                let _ = self.eat(&SvTokenKind::BlockAssign);
                let value = self.parse_expr();
                out.push(SvItem::Param {
                    local,
                    ty: ty.clone(),
                    name,
                    value,
                });
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            self.expect_semi();
            return out;
        }
        if self.eat_kw("typedef") {
            let ty = self.parse_optional_type();
            let name = self.ident();
            self.expect_semi();
            return vec![SvItem::Typedef { ty, name }];
        }
        if self.eat_kw("bind") {
            let target = self.ident();
            let instance = self.ident();
            while !matches!(self.peek(), SvTokenKind::Semi | SvTokenKind::Eof) {
                self.bump();
            }
            self.expect_semi();
            return vec![SvItem::Bind { target, instance }];
        }
        if self.at_kw("function") || (self.at_kw("virtual") && matches!(self.peek_at(1), SvTokenKind::Kw("function"))) {
            let _ = self.eat_kw("virtual");
            self.bump(); // function
            let automatic = self.eat_kw("automatic");
            let ret = if matches!(self.peek(), SvTokenKind::Ident(_))
                && matches!(self.peek_at(1), SvTokenKind::LParen | SvTokenKind::Semi)
            {
                SvType::Void
            } else {
                self.parse_optional_type()
            };
            let name = self.ident();
            if self.eat(&SvTokenKind::LParen) {
                while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                    self.bump();
                }
                let _ = self.eat(&SvTokenKind::RParen);
            }
            self.expect_semi();
            let mut body = Vec::new();
            while !self.at_kw("endfunction") && !matches!(self.peek(), SvTokenKind::Eof) {
                let b = self.pos;
                body.push(self.parse_stmt());
                if self.pos == b {
                    self.bump();
                }
            }
            self.expect_kw("endfunction");
            return vec![SvItem::Function {
                name,
                automatic,
                ret,
                body,
            }];
        }
        if self.at_kw("task") || (self.at_kw("virtual") && matches!(self.peek_at(1), SvTokenKind::Kw("task"))) {
            let _ = self.eat_kw("virtual");
            self.bump();
            let automatic = self.eat_kw("automatic");
            let name = self.ident();
            if self.eat(&SvTokenKind::LParen) {
                while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                    self.bump();
                }
                let _ = self.eat(&SvTokenKind::RParen);
            }
            self.expect_semi();
            let mut body = Vec::new();
            while !self.at_kw("endtask") && !matches!(self.peek(), SvTokenKind::Eof) {
                let b = self.pos;
                body.push(self.parse_stmt());
                if self.pos == b {
                    self.bump();
                }
            }
            self.expect_kw("endtask");
            return vec![SvItem::Task {
                name,
                automatic,
                body,
            }];
        }
        // Net declarations (`wire ...`).
        if self.at_kw("wire") || self.at_kw("tri") {
            let ty = self.parse_optional_type();
            let mut out = Vec::new();
            loop {
                let name = self.ident();
                let _ = self.parse_unpacked_dims();
                if self.eat(&SvTokenKind::BlockAssign) {
                    let rhs = self.parse_expr();
                    out.push(SvItem::NetDecl {
                        ty: ty.clone(),
                        name: name.clone(),
                    });
                    out.push(SvItem::ContinuousAssign {
                        lhs: SvExpr::Ident(name),
                        rhs,
                    });
                } else {
                    out.push(SvItem::NetDecl {
                        ty: ty.clone(),
                        name,
                    });
                }
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            self.expect_semi();
            return out;
        }
        // Variable declarations (`logic`, `reg`, `bit`, `int`, `byte`, `enum`, `struct`, etc.).
        if matches!(
            self.peek(),
            SvTokenKind::Kw(
                "logic"
                    | "reg"
                    | "bit"
                    | "int"
                    | "integer"
                    | "byte"
                    | "shortint"
                    | "longint"
                    | "real"
                    | "string"
                    | "enum"
                    | "struct"
                    | "union"
                    | "var"
                    | "rand"
                    | "randc"
                    | "local"
                    | "protected"
                    | "static"
                    | "const"
            )
        ) {
            let ty = self.parse_optional_type();
            let mut out = Vec::new();
            loop {
                let name = self.ident();
                let _ = self.parse_unpacked_dims();
                let init = if self.eat(&SvTokenKind::BlockAssign) {
                    Some(self.parse_expr())
                } else {
                    None
                };
                out.push(SvItem::VarDecl {
                    ty: ty.clone(),
                    name,
                    init,
                });
                if !self.eat(&SvTokenKind::Comma) {
                    break;
                }
            }
            self.expect_semi();
            return out;
        }
        // Module instantiation or named-type var decl: `ModName [#(...)] inst_name (.p(e), ...);`
        if matches!(self.peek(), SvTokenKind::Ident(_)) {
            let first = self.ident();
            if self.eat(&SvTokenKind::Hash) && self.eat(&SvTokenKind::LParen) {
                let mut depth = 1u32;
                while depth > 0 && !matches!(self.peek(), SvTokenKind::Eof) {
                    match self.bump().kind {
                        SvTokenKind::LParen => depth += 1,
                        SvTokenKind::RParen => depth -= 1,
                        _ => {}
                    }
                }
            }
            let inst_name = self.ident();
            if self.eat(&SvTokenKind::LParen) {
                let mut conns = Vec::new();
                while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                    if self.eat(&SvTokenKind::Dot) {
                        let pname = self.ident();
                        let expr = if self.eat(&SvTokenKind::LParen) {
                            let e = if !matches!(self.peek(), SvTokenKind::RParen) {
                                self.parse_expr()
                            } else {
                                SvExpr::Ident(String::new())
                            };
                            let _ = self.eat(&SvTokenKind::RParen);
                            e
                        } else {
                            SvExpr::Ident(pname.clone())
                        };
                        conns.push((pname, expr));
                    } else {
                        let e = self.parse_expr();
                        conns.push((format!("pos_{}", conns.len()), e));
                    }
                    if !self.eat(&SvTokenKind::Comma) {
                        break;
                    }
                }
                let _ = self.eat(&SvTokenKind::RParen);
                self.expect_semi();
                return vec![SvItem::Instance {
                    module: first,
                    name: inst_name,
                    conns,
                }];
            }
            let init = if self.eat(&SvTokenKind::BlockAssign) {
                Some(self.parse_expr())
            } else {
                None
            };
            self.expect_semi();
            return vec![SvItem::VarDecl {
                ty: SvType::Named(first),
                name: inst_name,
                init,
            }];
        }
        Vec::new()
    }

    fn parse_generate(&mut self) -> Vec<Generate> {
        let mut out = Vec::new();
        while !self.at_kw("endgenerate") && !matches!(self.peek(), SvTokenKind::Eof) {
            let before = self.pos;
            if self.eat_kw("for") {
                let _ = self.eat(&SvTokenKind::LParen);
                let _ = self.eat_kw("genvar");
                let var = self.ident();
                let _ = self.eat(&SvTokenKind::BlockAssign);
                let init = self.parse_expr();
                self.expect_semi();
                let cond = self.parse_expr();
                self.expect_semi();
                let step = self.parse_expr();
                let _ = self.eat(&SvTokenKind::RParen);
                let body = self.parse_generate_block();
                out.push(Generate::For {
                    var,
                    init,
                    cond,
                    step,
                    body,
                });
            } else if self.eat_kw("if") {
                let _ = self.eat(&SvTokenKind::LParen);
                let cond = self.parse_expr();
                let _ = self.eat(&SvTokenKind::RParen);
                let then_b = self.parse_generate_block();
                let else_b = if self.eat_kw("else") {
                    self.parse_generate_block()
                } else {
                    Vec::new()
                };
                out.push(Generate::If {
                    cond,
                    then_b,
                    else_b,
                });
            } else {
                self.bump();
            }
            if self.pos == before {
                self.bump();
            }
        }
        out
    }

    fn parse_generate_block(&mut self) -> Vec<SvItem> {
        if self.eat_kw("begin") {
            if self.eat(&SvTokenKind::Colon) {
                let _ = self.ident();
            }
            self.parse_items_until("end")
        } else {
            self.parse_items_single()
        }
    }

    /// Parse an SVA property (clocking event, `disable iff`, `|->`, `|=>`, boolean/temporal ops).
    fn parse_property(&mut self) -> SvProperty {
        // Optional clocking event `@(posedge clk)`.
        if self.eat(&SvTokenKind::At) && self.eat(&SvTokenKind::LParen) {
            let mut depth = 1u32;
            while depth > 0 && !matches!(self.peek(), SvTokenKind::Eof) {
                match self.bump().kind {
                    SvTokenKind::LParen => depth += 1,
                    SvTokenKind::RParen => depth -= 1,
                    _ => {}
                }
            }
        }
        if self.eat_kw("disable") {
            let _ = self.eat_kw("iff");
            let _ = self.eat(&SvTokenKind::LParen);
            let cond = self.parse_expr();
            let _ = self.eat(&SvTokenKind::RParen);
            let body = self.parse_property();
            return SvProperty::DisableIff {
                cond,
                body: Box::new(body),
            };
        }
        if self.eat_kw("not") {
            return SvProperty::Not(Box::new(self.parse_property()));
        }
        if self.eat_kw("eventually") || self.eat_kw("s_eventually") {
            return SvProperty::Eventually {
                strong: false,
                body: Box::new(self.parse_property()),
            };
        }
        if self.eat_kw("nexttime") || self.eat_kw("s_nexttime") {
            return SvProperty::Nexttime {
                strong: false,
                body: Box::new(self.parse_property()),
            };
        }
        let lhs_seq = self.parse_sequence();
        if self.eat(&SvTokenKind::OverlapImp) {
            let rhs = self.parse_property();
            SvProperty::OverlapImp(Box::new(lhs_seq), Box::new(rhs))
        } else if self.eat(&SvTokenKind::NonOverlapImp) {
            let rhs = self.parse_property();
            SvProperty::NonOverlapImp(Box::new(lhs_seq), Box::new(rhs))
        } else if self.eat_kw("implies") {
            let rhs = self.parse_property();
            SvProperty::Implies(Box::new(SvProperty::Seq(lhs_seq)), Box::new(rhs))
        } else if self.eat_kw("iff") {
            let rhs = self.parse_property();
            SvProperty::Iff(Box::new(SvProperty::Seq(lhs_seq)), Box::new(rhs))
        } else if self.eat_kw("until") || self.eat_kw("s_until") {
            let rhs = self.parse_property();
            SvProperty::Until {
                weak: true,
                strong: false,
                a: Box::new(SvProperty::Seq(lhs_seq)),
                b: Box::new(rhs),
            }
        } else {
            SvProperty::Seq(lhs_seq)
        }
    }

    /// Parse an SVA sequence (`##N`, `##[lo:hi]`, `[*lo:hi]`, `[->lo:hi]`, `[=lo:hi]`, `throughout`, `and`, `or`).
    fn parse_sequence(&mut self) -> SvSequence {
        if self.eat_kw("first_match") {
            let _ = self.eat(&SvTokenKind::LParen);
            let s = self.parse_sequence();
            let _ = self.eat(&SvTokenKind::RParen);
            return SvSequence::FirstMatch(Box::new(s));
        }
        if self.eat(&SvTokenKind::SeqDelay) {
            let (lo, hi) = self.parse_delay_range();
            let next = self.parse_sequence();
            return SvSequence::Delay {
                lo,
                hi,
                next: Box::new(next),
            };
        }
        let expr = self.parse_expr();
        if self.eat_kw("throughout") {
            let seq = self.parse_sequence();
            return SvSequence::Throughout {
                cond: expr,
                seq: Box::new(seq),
            };
        }
        let mut seq = SvSequence::Expr(expr);
        // Repetition suffix: `[*lo:hi]`, `[->lo:hi]`, `[=lo:hi]`.
        if self.eat(&SvTokenKind::ConsecRep) {
            let (lo, hi) = self.parse_bracket_range();
            seq = SvSequence::ConsecRep {
                seq: Box::new(seq),
                lo,
                hi,
            };
        } else if self.eat(&SvTokenKind::GotoRep) {
            let (lo, hi) = self.parse_bracket_range();
            seq = SvSequence::GotoRep {
                seq: Box::new(seq),
                lo,
                hi,
            };
        } else if self.eat(&SvTokenKind::NonConsecRep) {
            let (lo, hi) = self.parse_bracket_range();
            seq = SvSequence::NonConsecRep {
                seq: Box::new(seq),
                lo,
                hi,
            };
        }
        if self.eat(&SvTokenKind::SeqDelay) {
            let (lo, hi) = self.parse_delay_range();
            let next = self.parse_sequence();
            seq = SvSequence::And(
                Box::new(seq),
                Box::new(SvSequence::Delay {
                    lo,
                    hi,
                    next: Box::new(next),
                }),
            );
        } else if self.eat_kw("and") {
            let rhs = self.parse_sequence();
            seq = SvSequence::And(Box::new(seq), Box::new(rhs));
        } else if self.eat_kw("or") {
            let rhs = self.parse_sequence();
            seq = SvSequence::Or(Box::new(seq), Box::new(rhs));
        } else if self.eat_kw("within") {
            let rhs = self.parse_sequence();
            seq = SvSequence::Within {
                a: Box::new(seq),
                b: Box::new(rhs),
            };
        }
        seq
    }

    fn parse_delay_range(&mut self) -> (u32, Option<u32>) {
        if self.eat(&SvTokenKind::LBracket) {
            self.parse_bracket_range()
        } else {
            let n = eval_const_i64(&self.parse_expr()).unwrap_or(1).max(0) as u32;
            (n, Some(n))
        }
    }

    fn parse_bracket_range(&mut self) -> (u32, Option<u32>) {
        let lo = eval_const_i64(&self.parse_expr()).unwrap_or(0).max(0) as u32;
        let hi = if self.eat(&SvTokenKind::Colon) {
            if matches!(self.peek(), SvTokenKind::SysIdent(s) if s == "$") {
                self.bump();
                None
            } else {
                Some(eval_const_i64(&self.parse_expr()).unwrap_or(lo as i64).max(0) as u32)
            }
        } else {
            Some(lo)
        };
        let _ = self.eat(&SvTokenKind::RBracket);
        (lo, hi)
    }

    fn parse_stmt(&mut self) -> SvStmt {
        if self.eat(&SvTokenKind::Semi) {
            return SvStmt::Empty;
        }
        if self.eat_kw("begin") {
            if self.eat(&SvTokenKind::Colon) {
                let _ = self.ident();
            }
            let mut v = Vec::new();
            while !self.at_kw("end") && !matches!(self.peek(), SvTokenKind::Eof) {
                let b = self.pos;
                v.push(self.parse_stmt());
                if self.pos == b {
                    self.bump();
                }
            }
            self.expect_kw("end");
            return SvStmt::Block(v);
        }
        if self.eat_kw("if") {
            let _ = self.eat(&SvTokenKind::LParen);
            let c = self.parse_expr();
            let _ = self.eat(&SvTokenKind::RParen);
            let t = self.parse_stmt();
            let e = if self.eat_kw("else") {
                Some(Box::new(self.parse_stmt()))
            } else {
                None
            };
            return SvStmt::If {
                cond: c,
                t: Box::new(t),
                e,
            };
        }
        if self.eat_kw("unique") || self.eat_kw("unique0") || self.eat_kw("priority") {
            return self.parse_stmt();
        }
        if self.eat_kw("case") || self.eat_kw("casex") || self.eat_kw("casez") {
            let _ = self.eat(&SvTokenKind::LParen);
            let scrut = self.parse_expr();
            let _ = self.eat(&SvTokenKind::RParen);
            let mut arms = Vec::new();
            let mut default = None;
            while !self.at_kw("endcase") && !matches!(self.peek(), SvTokenKind::Eof) {
                let b = self.pos;
                if self.eat_kw("default") {
                    let _ = self.eat(&SvTokenKind::Colon);
                    default = Some(Box::new(self.parse_stmt()));
                } else {
                    let mut keys = Vec::new();
                    loop {
                        keys.push(self.parse_expr());
                        if !self.eat(&SvTokenKind::Comma) {
                            break;
                        }
                    }
                    let _ = self.eat(&SvTokenKind::Colon);
                    let body = self.parse_stmt();
                    arms.push((keys, body));
                }
                if self.pos == b {
                    self.bump();
                }
            }
            self.expect_kw("endcase");
            return SvStmt::Case {
                scrut,
                arms,
                default,
            };
        }
        if self.eat_kw("for") {
            let _ = self.eat(&SvTokenKind::LParen);
            let _ = self.eat_kw("int") || self.eat_kw("integer");
            let init = self.parse_stmt();
            let cond = self.parse_expr();
            self.expect_semi();
            let step_lhs = self.parse_expr();
            let step = if self.eat(&SvTokenKind::BlockAssign) {
                let rhs = self.parse_expr();
                SvStmt::Assign {
                    lhs: step_lhs,
                    rhs,
                    nonblocking: false,
                }
            } else {
                SvStmt::Expr(step_lhs)
            };
            let _ = self.eat(&SvTokenKind::RParen);
            let body = self.parse_stmt();
            return SvStmt::For {
                init: Box::new(init),
                cond,
                step: Box::new(step),
                body: Box::new(body),
            };
        }
        if self.eat_kw("while") {
            let _ = self.eat(&SvTokenKind::LParen);
            let cond = self.parse_expr();
            let _ = self.eat(&SvTokenKind::RParen);
            let body = self.parse_stmt();
            return SvStmt::While {
                cond,
                body: Box::new(body),
            };
        }
        if self.eat_kw("repeat") {
            let _ = self.eat(&SvTokenKind::LParen);
            let count = self.parse_expr();
            let _ = self.eat(&SvTokenKind::RParen);
            let body = self.parse_stmt();
            return SvStmt::Repeat {
                count,
                body: Box::new(body),
            };
        }
        if self.eat_kw("return") {
            let e = if !matches!(self.peek(), SvTokenKind::Semi) {
                self.parse_expr()
            } else {
                SvExpr::Ident("void".into())
            };
            self.expect_semi();
            return SvStmt::Expr(e);
        }
        // Statement-position LHS (disallow `<=` as comparison so `q <= d;` parses as nonblocking assign).
        let lhs = self.parse_expr_bp(9);
        if matches!(
            self.peek(),
            SvTokenKind::BlockAssign | SvTokenKind::NonblockAssign
        ) {
            let nb = matches!(self.peek(), SvTokenKind::NonblockAssign);
            self.bump();
            let rhs = self.parse_expr();
            self.expect_semi();
            return SvStmt::Assign {
                lhs,
                rhs,
                nonblocking: nb,
            };
        }
        self.expect_semi();
        SvStmt::Expr(lhs)
    }

    /// Pratt expression entry.
    pub fn parse_expr(&mut self) -> SvExpr {
        self.parse_expr_bp(0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> SvExpr {
        let mut lhs = self.parse_primary();
        loop {
            // Postfix: index / part-select / field / call
            match self.peek() {
                SvTokenKind::LBracket => {
                    self.bump();
                    let first = self.parse_expr();
                    if self.eat(&SvTokenKind::Colon) {
                        let lo = self.parse_expr();
                        let _ = self.eat(&SvTokenKind::RBracket);
                        lhs = SvExpr::PartSel {
                            base: Box::new(lhs),
                            hi: Box::new(first),
                            lo: Box::new(lo),
                        };
                    } else {
                        let _ = self.eat(&SvTokenKind::RBracket);
                        lhs = SvExpr::Index {
                            base: Box::new(lhs),
                            idx: Box::new(first),
                        };
                    }
                    continue;
                }
                SvTokenKind::Dot => {
                    self.bump();
                    let field = self.ident();
                    lhs = SvExpr::Field {
                        base: Box::new(lhs),
                        name: field,
                    };
                    continue;
                }
                SvTokenKind::Inc | SvTokenKind::Dec => {
                    let op = if matches!(self.bump().kind, SvTokenKind::Inc) {
                        "++"
                    } else {
                        "--"
                    };
                    lhs = SvExpr::Un {
                        op: op.into(),
                        a: Box::new(lhs),
                    };
                    continue;
                }
                _ => {}
            }
            // Ternary `c ? t : e` (bp 1)
            if matches!(self.peek(), SvTokenKind::Cond) && 1 >= min_bp {
                self.bump();
                let t = self.parse_expr_bp(0);
                let _ = self.eat(&SvTokenKind::Colon);
                let e = self.parse_expr_bp(1);
                lhs = SvExpr::Cond {
                    c: Box::new(lhs),
                    t: Box::new(t),
                    e: Box::new(e),
                };
                continue;
            }
            let Some((l_bp, r_bp, op_name)) = sv_infix_bp(self.peek()) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }
            self.bump();
            let rhs = self.parse_expr_bp(r_bp);
            lhs = SvExpr::Bin {
                op: op_name.into(),
                a: Box::new(lhs),
                b: Box::new(rhs),
            };
        }
        lhs
    }

    fn parse_primary(&mut self) -> SvExpr {
        match self.peek().clone() {
            SvTokenKind::Num(n) => {
                self.bump();
                SvExpr::Num(n)
            }
            SvTokenKind::Str(s) => {
                self.bump();
                SvExpr::Str(s)
            }
            SvTokenKind::Ident(s) | SvTokenKind::SysIdent(s) => {
                self.bump();
                if self.eat(&SvTokenKind::LParen) {
                    let mut args = Vec::new();
                    while !matches!(self.peek(), SvTokenKind::RParen | SvTokenKind::Eof) {
                        args.push(self.parse_expr());
                        if !self.eat(&SvTokenKind::Comma) {
                            break;
                        }
                    }
                    let _ = self.eat(&SvTokenKind::RParen);
                    SvExpr::Call { name: s, args }
                } else {
                    SvExpr::Ident(s)
                }
            }
            SvTokenKind::LParen => {
                self.bump();
                let e = self.parse_expr();
                let _ = self.eat(&SvTokenKind::RParen);
                e
            }
            SvTokenKind::LBrace => {
                self.bump();
                let first = self.parse_expr();
                if self.eat(&SvTokenKind::LBrace) {
                    // Replication `{count{inner}}`
                    let inner = self.parse_expr();
                    let _ = self.eat(&SvTokenKind::RBrace);
                    let _ = self.eat(&SvTokenKind::RBrace);
                    SvExpr::Replicate {
                        count: Box::new(first),
                        inner: Box::new(inner),
                    }
                } else {
                    let mut elems = vec![first];
                    while self.eat(&SvTokenKind::Comma)
                        && !matches!(self.peek(), SvTokenKind::RBrace | SvTokenKind::Eof)
                    {
                        elems.push(self.parse_expr());
                    }
                    let _ = self.eat(&SvTokenKind::RBrace);
                    SvExpr::Concat(elems)
                }
            }
            SvTokenKind::LogNot
            | SvTokenKind::BitNot
            | SvTokenKind::Minus
            | SvTokenKind::Plus
            | SvTokenKind::BitAnd
            | SvTokenKind::BitOr
            | SvTokenKind::BitXor => {
                let op = match self.bump().kind {
                    SvTokenKind::LogNot => "!",
                    SvTokenKind::BitNot => "~",
                    SvTokenKind::Minus => "-",
                    SvTokenKind::Plus => "+",
                    SvTokenKind::BitAnd => "&",
                    SvTokenKind::BitOr => "|",
                    _ => "^",
                };
                SvExpr::Un {
                    op: op.into(),
                    a: Box::new(self.parse_expr_bp(17)),
                }
            }
            _ => {
                self.bump();
                SvExpr::Ident("?".into())
            }
        }
    }

    fn ident(&mut self) -> String {
        match self.bump().kind {
            SvTokenKind::Ident(s) | SvTokenKind::SysIdent(s) => s,
            SvTokenKind::Kw(w) => w.to_string(),
            _ => "?".into(),
        }
    }

    fn expect_kw(&mut self, k: &str) {
        if self.at_kw(k) {
            self.bump();
        } else {
            self.errors.push(SvParseError::Unclosed { lo: self.lo() });
        }
    }

    fn expect_semi(&mut self) {
        if matches!(self.peek(), SvTokenKind::Semi) {
            self.bump();
        }
    }
}

fn sv_infix_bp(tok: &SvTokenKind) -> Option<(u8, u8, &'static str)> {
    Some(match tok {
        SvTokenKind::LogOr => (2, 3, "||"),
        SvTokenKind::LogAnd => (4, 5, "&&"),
        SvTokenKind::BitOr => (6, 7, "|"),
        SvTokenKind::BitXor | SvTokenKind::BitXnor => (6, 7, "^"),
        SvTokenKind::BitAnd => (7, 8, "&"),
        SvTokenKind::Eq => (8, 9, "=="),
        SvTokenKind::Ne => (8, 9, "!="),
        SvTokenKind::CaseEq => (8, 9, "==="),
        SvTokenKind::CaseNe => (8, 9, "!=="),
        SvTokenKind::WildEq => (8, 9, "==?"),
        SvTokenKind::WildNe => (8, 9, "!=?"),
        SvTokenKind::Lt => (8, 9, "<"),
        SvTokenKind::Le | SvTokenKind::NonblockAssign => (8, 9, "<="),
        SvTokenKind::Gt => (8, 9, ">"),
        SvTokenKind::Ge => (8, 9, ">="),
        SvTokenKind::Shl => (10, 11, "<<"),
        SvTokenKind::Shr => (10, 11, ">>"),
        SvTokenKind::Ashl => (10, 11, "<<<"),
        SvTokenKind::Ashr => (10, 11, ">>>"),
        SvTokenKind::Plus => (12, 13, "+"),
        SvTokenKind::Minus => (12, 13, "-"),
        SvTokenKind::Star => (14, 15, "*"),
        SvTokenKind::Slash => (14, 15, "/"),
        SvTokenKind::Percent => (14, 15, "%"),
        SvTokenKind::Power => (16, 15, "**"),
        _ => return None,
    })
}

fn eval_const_i64(e: &SvExpr) -> Option<i64> {
    match e {
        SvExpr::Num(n) => n.value.map(|v| v as i64),
        SvExpr::Un { op, a } if op == "-" => eval_const_i64(a).map(|v| -v),
        SvExpr::Bin { op, a, b } => {
            let l = eval_const_i64(a)?;
            let r = eval_const_i64(b)?;
            match op.as_str() {
                "+" => l.checked_add(r),
                "-" => l.checked_sub(r),
                "*" => l.checked_mul(r),
                "/" if r != 0 => Some(l / r),
                _ => None,
            }
        }
        _ => None,
    }
}
