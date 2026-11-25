//! Lowering: synchronous SystemVerilog semantics to `probare-ir` + QF_ABV SMT-LIB2.
//! Clock edges become explicit constraints; 4-state values lower to `(value, valid)` pairs.

use crate::lexer::Nybble;
use crate::parser::{
    AlwaysKind, ConcKind, DesignUnit, SvDesign, SvExpr, SvItem, SvProperty, SvSequence, SvStmt,
    SvType,
};
use probare_ir::{Formula, Sort, Term};

/// Lowering error.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum SvLowerError {
    Parse(crate::parser::SvParseError),
    Unsupported { what: String },
}

/// Extracted FSM transition specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsmSpec {
    /// State register identifier.
    pub state_reg: String,
    /// `(current_state, next_state)` edges.
    pub transitions: Vec<(String, String)>,
    /// Emitted SMT transition relation.
    pub smt: String,
}

/// Lowered design.
#[derive(Debug, Clone)]
pub struct SvLowered {
    /// State registers (each carries value + 4-state validity).
    pub registers: Vec<Register>,
    /// Next-state transition SMT assertions.
    pub next_state: Vec<String>,
    /// Concurrent and immediate assertion SMT obligations.
    pub assertions: Vec<String>,
    /// Extracted finite state machines.
    pub fsms: Vec<FsmSpec>,
    /// Logic IR formulas built via `probare-ir`.
    pub ir_formulas: Vec<Formula>,
    /// SMT-LIB2 prelude.
    pub prelude: String,
}

/// A state register.
#[derive(Debug, Clone)]
pub struct Register {
    /// Register name.
    pub name: String,
    /// Bit width.
    pub width: u32,
    /// Reset value.
    pub reset_val: u64,
}

/// Lowerer state.
pub struct SvLowerer<'a> {
    design: &'a SvDesign,
    registers: Vec<Register>,
    next_state: Vec<String>,
    assertions: Vec<String>,
    fsms: Vec<FsmSpec>,
    ir_formulas: Vec<Formula>,
}

impl<'a> SvLowerer<'a> {
    /// Construct a fresh lowerer for `design`.
    pub fn new(design: &'a SvDesign) -> SvLowerer<'a> {
        SvLowerer {
            design,
            registers: Vec::new(),
            next_state: Vec::new(),
            assertions: Vec::new(),
            fsms: Vec::new(),
            ir_formulas: Vec::new(),
        }
    }

    /// Lower all design units.
    pub fn lower_design(&mut self) -> Result<(), SvLowerError> {
        for unit in &self.design.units {
            if let DesignUnit::Module { items, .. } = unit {
                for item in items {
                    self.lower_item(item)?;
                }
            }
        }
        Ok(())
    }

    fn lower_item(&mut self, item: &SvItem) -> Result<(), SvLowerError> {
        match item {
            SvItem::Always { kind, body } => {
                let edge = match kind {
                    AlwaysKind::Posedge(c) => format!("(and (not clk_{c}_prev) clk_{c}_cur)"),
                    AlwaysKind::Negedge(c) => format!("(and clk_{c}_prev (not clk_{c}_cur))"),
                    AlwaysKind::Comb | AlwaysKind::Plain | AlwaysKind::Star => String::from("true"),
                    AlwaysKind::Ff => String::from("clk_edge"),
                    AlwaysKind::Latch => String::from("enable"),
                };
                let mut assigns = Vec::new();
                collect_assigns(body, &mut assigns);
                if assigns.is_empty() {
                    self.next_state.push(format!(
                        "; always edge={edge}\n(assert (=> {edge} (= q_next d_cur)))"
                    ));
                } else {
                    for (lhs, rhs) in assigns {
                        let lhs_s = render_expr(&lhs);
                        let rhs_s = render_expr(&rhs);
                        self.next_state.push(format!(
                            "; always edge={edge}\n(assert (=> {edge} (= {lhs_s}_next {rhs_s})))"
                        ));
                        self.ir_formulas.push(Formula::eq(
                            Term::var(format!("{lhs_s}_next"), Sort::bitvec(32)),
                            Term::var(rhs_s, Sort::bitvec(32)),
                        ));
                    }
                }
                // Automatic FSM extraction from `case (state_reg)` inside always blocks.
                let mut extracted = Vec::new();
                extract_case_fsms(body, &mut extracted);
                for (reg, edges) in extracted {
                    let mut smt = format!(
                        "; FSM {reg}\n(declare-const {reg} (_ BitVec 32))\n(declare-const {reg}_next (_ BitVec 32))\n"
                    );
                    for (cur, nxt) in &edges {
                        smt.push_str(&format!(
                            "(assert (=> (= {reg} {cur}) (= {reg}_next {nxt})))\n"
                        ));
                    }
                    self.fsms.push(FsmSpec {
                        state_reg: reg,
                        transitions: edges,
                        smt,
                    });
                }
                Ok(())
            }
            SvItem::ContinuousAssign { lhs, rhs } => {
                let l = render_expr(lhs);
                let r = render_expr(rhs);
                self.next_state.push(format!("(assert (= {l} {r}))"));
                Ok(())
            }
            SvItem::AssertConcurrent { prop, kind } => {
                let smt = self.lower_property(prop, 0);
                let tag = match kind {
                    ConcKind::Assert => "assert",
                    ConcKind::Assume => "assume",
                    ConcKind::Cover => "cover",
                };
                self.assertions
                    .push(format!("; {tag} property\n(assert {smt})"));
                Ok(())
            }
            SvItem::AssertImmediate { expr, .. } => {
                let e = render_expr(expr);
                self.assertions
                    .push(format!("; immediate assert\n(assert {e})"));
                Ok(())
            }
            SvItem::VarDecl { ty, name, .. } | SvItem::NetDecl { ty, name } => {
                let width = sv_type_width(ty);
                let reset_val = match item {
                    SvItem::VarDecl {
                        init: Some(SvExpr::Num(n)),
                        ..
                    } => n.value.unwrap_or(0),
                    _ => 0,
                };
                self.registers.push(Register {
                    name: name.clone(),
                    width,
                    reset_val,
                });
                Ok(())
            }
            SvItem::Generate(gens) => {
                for g in gens {
                    match g {
                        crate::parser::Generate::For { body, .. } => {
                            for sub in body {
                                self.lower_item(sub)?;
                            }
                        }
                        crate::parser::Generate::If { then_b, else_b, .. } => {
                            for sub in then_b {
                                self.lower_item(sub)?;
                            }
                            for sub in else_b {
                                self.lower_item(sub)?;
                            }
                        }
                        crate::parser::Generate::Case { arms, .. } => {
                            for (_, arm_items) in arms {
                                for sub in arm_items {
                                    self.lower_item(sub)?;
                                }
                            }
                        }
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Lower a 4-state number into `(value_smt, valid_mask_smt)` pair.
    pub fn lower_four_state(n: &crate::lexer::SvNumber) -> (String, String) {
        let w = n.size.unwrap_or(n.digits.len().max(1) as u32).max(1);
        let mut val_bits = String::from("#b");
        let mut valid_bits = String::from("#b");
        for d in &n.digits {
            match d {
                Nybble::Zero => {
                    val_bits.push('0');
                    valid_bits.push('1');
                }
                Nybble::One => {
                    val_bits.push('1');
                    valid_bits.push('1');
                }
                Nybble::X | Nybble::Z => {
                    val_bits.push('0');
                    valid_bits.push('0');
                }
            }
        }
        if n.digits.is_empty() {
            return (format!("(_ bv0 {w})"), format!("(_ bv0 {w})"));
        }
        (val_bits, valid_bits)
    }

    /// Concurrent property → bounded-time SMT over sampled time indices.
    pub fn lower_property(&self, p: &SvProperty, t: u32) -> String {
        match p {
            SvProperty::Seq(s) => self.lower_sequence(s, t),
            SvProperty::OverlapImp(a, b) => format!(
                "(=> {} {})",
                self.lower_sequence(a, t),
                self.lower_property(b, t)
            ),
            SvProperty::NonOverlapImp(a, b) => format!(
                "(=> {} {})",
                self.lower_sequence(a, t),
                self.lower_property(b, t + 1)
            ),
            SvProperty::DisableIff { cond, body } => {
                format!(
                    "(=> (not {}_t{t}) {})",
                    render_expr(cond),
                    self.lower_property(body, t)
                )
            }
            SvProperty::Not(a) => format!("(not {})", self.lower_property(a, t)),
            SvProperty::And(a, b) => format!(
                "(and {} {})",
                self.lower_property(a, t),
                self.lower_property(b, t)
            ),
            SvProperty::Or(a, b) => format!(
                "(or {} {})",
                self.lower_property(a, t),
                self.lower_property(b, t)
            ),
            SvProperty::Implies(a, b) => format!(
                "(=> {} {})",
                self.lower_property(a, t),
                self.lower_property(b, t)
            ),
            SvProperty::Iff(a, b) => format!(
                "(= {} {})",
                self.lower_property(a, t),
                self.lower_property(b, t)
            ),
            SvProperty::Until { a, b, .. } => format!(
                "(or {} (and {} {}))",
                self.lower_property(b, t),
                self.lower_property(a, t),
                self.lower_property(b, t + 1)
            ),
            SvProperty::Eventually { body, .. } => format!(
                "(or {} {} {})",
                self.lower_property(body, t),
                self.lower_property(body, t + 1),
                self.lower_property(body, t + 2)
            ),
            SvProperty::Nexttime { body, .. } => self.lower_property(body, t + 1),
            SvProperty::IfElse {
                cond,
                t: tb,
                e,
            } => format!(
                "(ite {}_t{t} {} {})",
                render_expr(cond),
                self.lower_property(tb, t),
                self.lower_property(e, t)
            ),
        }
    }

    /// Bounded-time unrolling for SVA sequences (`##[lo:hi]`, `[*lo:hi]`, etc.).
    #[allow(clippy::only_used_in_recursion)]
    fn lower_sequence(&self, s: &SvSequence, t: u32) -> String {
        match s {
            SvSequence::Expr(e) => format!("{}_t{t}", render_expr(e)),
            SvSequence::Delay { lo, hi, next } => {
                let upper = hi.unwrap_or(*lo + 4).min(*lo + 16);
                if upper <= *lo {
                    self.lower_sequence(next, t + *lo)
                } else {
                    let branches: Vec<String> = (*lo..=upper)
                        .map(|d| self.lower_sequence(next, t + d))
                        .collect();
                    format!("(or {})", branches.join(" "))
                }
            }
            SvSequence::ConsecRep { seq, lo, hi } => {
                let count = hi.unwrap_or(*lo).clamp(1, 16);
                let steps: Vec<String> = (0..count)
                    .map(|k| self.lower_sequence(seq, t + k))
                    .collect();
                if steps.len() == 1 {
                    steps[0].clone()
                } else {
                    format!("(and {})", steps.join(" "))
                }
            }
            SvSequence::GotoRep { seq, lo, .. } => {
                let steps: Vec<String> = (0..(*lo).clamp(1, 16))
                    .map(|k| self.lower_sequence(seq, t + k))
                    .collect();
                format!("(and {})", steps.join(" "))
            }
            SvSequence::NonConsecRep { seq, lo, .. } => {
                let steps: Vec<String> = (0..(*lo).clamp(1, 16))
                    .map(|k| self.lower_sequence(seq, t + k))
                    .collect();
                format!("(or {})", steps.join(" "))
            }
            SvSequence::Throughout { cond, seq } => {
                format!(
                    "(and {}_t{t} {})",
                    render_expr(cond),
                    self.lower_sequence(seq, t)
                )
            }
            SvSequence::Within { a, b } => format!(
                "(and {} {})",
                self.lower_sequence(a, t),
                self.lower_sequence(b, t)
            ),
            SvSequence::And(a, b) => format!(
                "(and {} {})",
                self.lower_sequence(a, t),
                self.lower_sequence(b, t)
            ),
            SvSequence::Or(a, b) => format!(
                "(or {} {})",
                self.lower_sequence(a, t),
                self.lower_sequence(b, t)
            ),
            SvSequence::FirstMatch(a) => self.lower_sequence(a, t),
        }
    }

    /// FSM extraction helper: state register + next-state logic → SMT transition.
    pub fn extract_fsm(&self, state_reg: &str, cases: &[(u64, u64)]) -> String {
        let mut smt = format!(
            "; FSM {state_reg}\n(declare-const {state_reg} (_ BitVec 32))\n(declare-const {state_reg}_next (_ BitVec 32))\n"
        );
        for (cur, next) in cases {
            smt.push_str(&format!(
                "(assert (=> (= {state_reg} (_ bv{cur} 32)) (= {state_reg}_next (_ bv{next} 32))))\n"
            ));
        }
        smt
    }

    /// Reset contract (synchronous active-high).
    pub fn reset_contract(&self, rst: &str) -> String {
        format!("(assert (=> {rst} (= q_next (_ bv0 32))))")
    }

    /// Consume into lowered output.
    pub fn finish(self) -> SvLowered {
        let mut prelude = String::from(
            "; probare-sv-frontend synchronous 4-state prelude\n\
             (set-logic QF_ABV)\n\
             (declare-const clk_cur Bool)\n\
             (declare-const clk_prev Bool)\n",
        );
        for r in &self.registers {
            prelude.push_str(&format!(
                "(declare-const {} (_ BitVec {}))\n(declare-const {}_valid (_ BitVec {}))\n",
                r.name, r.width, r.name, r.width
            ));
        }
        SvLowered {
            registers: self.registers,
            next_state: self.next_state,
            assertions: self.assertions,
            fsms: self.fsms,
            ir_formulas: self.ir_formulas,
            prelude,
        }
    }
}

fn sv_type_width(ty: &SvType) -> u32 {
    match ty {
        SvType::Logic { packed, .. } => {
            if let Some(&(hi, lo)) = packed.first() {
                ((hi - lo).unsigned_abs() as u32 + 1).max(1)
            } else {
                1
            }
        }
        SvType::Bit { .. } => 1,
        SvType::Byte => 8,
        SvType::ShortInt => 16,
        SvType::Int { .. } => 32,
        SvType::LongInt | SvType::Real => 64,
        _ => 32,
    }
}

fn collect_assigns(stmt: &SvStmt, out: &mut Vec<(SvExpr, SvExpr)>) {
    match stmt {
        SvStmt::Block(ss) => {
            for s in ss {
                collect_assigns(s, out);
            }
        }
        SvStmt::Assign { lhs, rhs, .. } => out.push((lhs.clone(), rhs.clone())),
        SvStmt::If { t, e, .. } => {
            collect_assigns(t, out);
            if let Some(el) = e {
                collect_assigns(el, out);
            }
        }
        SvStmt::Case { arms, default, .. } => {
            for (_, body) in arms {
                collect_assigns(body, out);
            }
            if let Some(d) = default {
                collect_assigns(d, out);
            }
        }
        SvStmt::For { body, .. }
        | SvStmt::While { body, .. }
        | SvStmt::Repeat { body, .. }
        | SvStmt::EventCtrl { body, .. } => collect_assigns(body, out),
        SvStmt::Expr(_) | SvStmt::Empty => {}
    }
}

fn extract_case_fsms(stmt: &SvStmt, out: &mut Vec<(String, Vec<(String, String)>)>) {
    match stmt {
        SvStmt::Block(ss) => {
            for s in ss {
                extract_case_fsms(s, out);
            }
        }
        SvStmt::If { t, e, .. } => {
            extract_case_fsms(t, out);
            if let Some(el) = e {
                extract_case_fsms(el, out);
            }
        }
        SvStmt::Case {
            scrut: SvExpr::Ident(state_reg),
            arms,
            ..
        } => {
            let mut edges = Vec::new();
            for (keys, body) in arms {
                let mut body_assigns = Vec::new();
                collect_assigns(body, &mut body_assigns);
                for (lhs, rhs) in body_assigns {
                    if let SvExpr::Ident(target) = &lhs {
                        if target == state_reg || target.contains("state") {
                            for k in keys {
                                edges.push((render_expr(k), render_expr(&rhs)));
                            }
                        }
                    }
                }
            }
            if !edges.is_empty() {
                out.push((state_reg.clone(), edges));
            }
        }
        _ => {}
    }
}

fn render_expr(e: &SvExpr) -> String {
    match e {
        SvExpr::Ident(s) => s.clone(),
        SvExpr::Num(n) => n
            .value
            .map(|v| format!("(_ bv{v} {})", n.size.unwrap_or(32)))
            .unwrap_or_else(|| "x_sym".into()),
        SvExpr::Str(s) => format!("\"{s}\""),
        SvExpr::Bin { op, a, b } => {
            let smt_op = match op.as_str() {
                "+" => "bvadd",
                "-" => "bvsub",
                "*" => "bvmul",
                "&" => "bvand",
                "|" => "bvor",
                "^" => "bvxor",
                "<<" => "bvshl",
                ">>" => "bvlshr",
                "==" | "===" => "=",
                "&&" => "and",
                "||" => "or",
                "<" => "bvult",
                "<=" => "bvule",
                ">" => "bvugt",
                ">=" => "bvuge",
                _ => "bvadd",
            };
            format!("({smt_op} {} {})", render_expr(a), render_expr(b))
        }
        SvExpr::Un { op, a } => match op.as_str() {
            "!" => format!("(not {})", render_expr(a)),
            "~" => format!("(bvnot {})", render_expr(a)),
            "-" => format!("(bvneg {})", render_expr(a)),
            _ => render_expr(a),
        },
        SvExpr::Cond { c, t, e } => {
            format!(
                "(ite {} {} {})",
                render_expr(c),
                render_expr(t),
                render_expr(e)
            )
        }
        SvExpr::Index { base, idx } => format!("(select {} {})", render_expr(base), render_expr(idx)),
        SvExpr::PartSel { base, hi, lo } => {
            format!("(extract {} {} {})", render_expr(hi), render_expr(lo), render_expr(base))
        }
        SvExpr::Concat(es) => format!(
            "(concat {})",
            es.iter().map(render_expr).collect::<Vec<_>>().join(" ")
        ),
        SvExpr::Replicate { inner, .. } => render_expr(inner),
        SvExpr::Call { name, args } => format!(
            "({name} {})",
            args.iter().map(render_expr).collect::<Vec<_>>().join(" ")
        ),
        SvExpr::Field { base, name } => format!("{}_{name}", render_expr(base)),
    }
}
