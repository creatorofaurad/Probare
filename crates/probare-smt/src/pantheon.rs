//! 5-Solver Pantheon SMT-LIB 2 dialect emitter (including OpenSMT `QF_UF` bit-blasting).
//!
//! Emits strictly compliant SMT-LIB 2.6 scripts tailored for each of the 5 Pantheon
//! solvers (`Z3`, `cvc5`, `Bitwuzla`, `OpenSmt` / `MathSat5`, `Yices2`):
//! - Always emits `(set-option ...)` BEFORE `(set-logic ...)` (required by Yices 2.7.0
//!   and SMT-LIB 2.6 Section 4.1.7).
//! - Declares free variables in strictly deterministic [`BTreeMap`] lexicographic order.
//! - For [`SolverDialect::OpenSmt`], bit-blasts supported `QF_BV` bit-vector obligations
//!   into pure boolean (`QF_UF`) circuits with `(define-fun ...)` sharing so OpenSMT
//!   can natively participate in `QF_BV` 5-solver consensus.

use std::collections::BTreeMap;
use std::fmt;

use probare_core::{PantheonSlot, PANTHEON_SOLVER_COUNT};
use probare_ir::{Formula, Sort, Term};

use crate::emitter::{collect_formula_vars, detect_logic, emit_formula, emit_sort, format_symbol};

/// Solver dialect supported by the Vector B 5-solver Pantheon emitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SolverDialect {
    /// Z3 5.1.0 (`QF_BV`, `QF_ABV`, `QF_UFFPBV`, `HORN`).
    Z3,
    /// cvc5 1.4.2 (`QF_BV`, `QF_ABV`, quantifiers, CHC).
    Cvc5,
    /// Bitwuzla 0.9.1 (`QF_BV`, `QF_ABV`, `QF_FPBV`).
    Bitwuzla,
    /// OpenSMT (`QF_UF` / `QF_LIA` / `QF_LRA` + Craig interpolation + bit-blasted `QF_BV`).
    OpenSmt,
    /// MathSAT5 5.6.8 (`QF_BV`, `QF_ABV`, `QF_UF`, Craig interpolation).
    MathSat5,
    /// Yices 2.7.0 (`QF_BV`, `QF_ABV`, `QF_LIA`, strict SMT-LIB 2.6 option ordering).
    Yices2,
}

impl SolverDialect {
    /// Local host default Pantheon solver lineup (using installed OpenSMT in slot #4).
    pub const PANTHEON_LOCAL: [SolverDialect; PANTHEON_SOLVER_COUNT] = [
        SolverDialect::Z3,
        SolverDialect::Cvc5,
        SolverDialect::Bitwuzla,
        SolverDialect::OpenSmt,
        SolverDialect::Yices2,
    ];

    /// Alternate Pantheon lineup with MathSAT5 in slot #4.
    pub const PANTHEON_MATHSAT: [SolverDialect; PANTHEON_SOLVER_COUNT] = [
        SolverDialect::Z3,
        SolverDialect::Cvc5,
        SolverDialect::Bitwuzla,
        SolverDialect::MathSat5,
        SolverDialect::Yices2,
    ];

    /// Maps a [`PantheonSlot`] into its corresponding [`SolverDialect`].
    pub const fn from_slot(slot: PantheonSlot, use_mathsat: bool) -> Self {
        match slot {
            PantheonSlot::Z3 => Self::Z3,
            PantheonSlot::Cvc5 => Self::Cvc5,
            PantheonSlot::Bitwuzla => Self::Bitwuzla,
            PantheonSlot::Interpolator => {
                if use_mathsat {
                    Self::MathSat5
                } else {
                    Self::OpenSmt
                }
            }
            PantheonSlot::Yices2 => Self::Yices2,
        }
    }

    /// Canonical lowercase solver identifier.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Z3 => "z3",
            Self::Cvc5 => "cvc5",
            Self::Bitwuzla => "bitwuzla",
            Self::OpenSmt => "opensmt",
            Self::MathSat5 => "mathsat",
            Self::Yices2 => "yices-smt2",
        }
    }
}

/// Configuration options for Pantheon SMT-LIB 2 query emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantheonEmitOptions {
    /// Whether to request `:produce-models true` before `(set-logic ...)`.
    pub produce_models: bool,
    /// Whether to request `:produce-proofs true` before `(set-logic ...)` (where supported).
    pub produce_proofs: bool,
    /// Whether to emit `(get-value (...))` when variables exist (note: only valid after SAT).
    pub emit_get_value: bool,
    /// Maximum single bit-vector width permitted for OpenSMT boolean bit-blasting (`<= 128`).
    pub opensmt_max_bitblast_width: u32,
}

impl Default for PantheonEmitOptions {
    fn default() -> Self {
        Self {
            produce_models: true,
            produce_proofs: false,
            emit_get_value: false,
            opensmt_max_bitblast_width: 64,
        }
    }
}

/// Errors raised when a query lies outside a dialect's supported theory boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PantheonEmitError {
    /// Term or formula uses a theory construct not supported by the target solver dialect.
    UnsupportedByDialect {
        /// Target dialect.
        dialect: SolverDialect,
        /// Exact construct exceeding the dialect coverage boundary.
        detail: String,
    },
    /// Bit-vector width mismatch encountered during bit-blasting.
    BitWidthMismatch {
        /// Left operand width.
        lhs: usize,
        /// Right operand width.
        rhs: usize,
    },
}

impl fmt::Display for PantheonEmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedByDialect { dialect, detail } => {
                write!(
                    f,
                    "construct unsupported by {} dialect: {detail}",
                    dialect.canonical_name()
                )
            }
            Self::BitWidthMismatch { lhs, rhs } => {
                write!(
                    f,
                    "bit-vector width mismatch during bit-blasting: {lhs} vs {rhs}"
                )
            }
        }
    }
}

impl std::error::Error for PantheonEmitError {}

/// Emits a strictly SMT-LIB 2.6 compliant query for `dialect`.
///
/// For `Z3`, `Cvc5`, `Bitwuzla`, `MathSat5`, and `Yices2`, emits standard SMT-LIB 2
/// with options placed strictly before `(set-logic ...)`.
/// For `OpenSmt`, translates `QF_BV` / propositional obligations via exact boolean
/// circuit bit-blasting into `QF_UF`.
pub fn try_emit_query_for_dialect(
    dialect: SolverDialect,
    hypotheses: &[Formula],
    goal: &Formula,
    opts: &PantheonEmitOptions,
) -> Result<String, PantheonEmitError> {
    if dialect == SolverDialect::OpenSmt {
        return emit_opensmt_bitblasted(hypotheses, goal, opts);
    }

    let logic = detect_logic(hypotheses, goal);
    if dialect == SolverDialect::Yices2 && (logic == "QF_UFFPBV" || logic == "QF_AUFFPBV") {
        // COVERAGE BOUNDARY: Yices 2.7.0 does not implement IEEE-754 FloatingPoint theory;
        // floating-point obligations require bit-level IEEE-754 lowering (Phase 1+ LLVM extension)
        // before dispatching to Yices 2.
        return Err(PantheonEmitError::UnsupportedByDialect {
            dialect,
            detail: format!("logic {logic} (IEEE-754 FP) requires bit-level lowering for Yices 2"),
        });
    }

    let mut out = String::new();
    if opts.produce_models {
        out.push_str("(set-option :produce-models true)\n");
    }
    if opts.produce_proofs && matches!(dialect, SolverDialect::Z3 | SolverDialect::Cvc5) {
        out.push_str("(set-option :produce-proofs true)\n");
    }
    out.push_str(&format!("(set-logic {logic})\n"));

    if logic == "QF_UFFPBV" || logic == "QF_AUFFPBV" {
        out.push_str("(declare-fun __fp32_bits ((_ FloatingPoint 8 24)) (_ BitVec 32))\n");
    }

    let mut vars = BTreeMap::new();
    for h in hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(goal, &mut vars);

    for (name, sort) in &vars {
        out.push_str(&format!(
            "(declare-const {} {})\n",
            format_symbol(name),
            emit_sort(sort)
        ));
    }

    for h in hypotheses {
        out.push_str(&format!("(assert {})\n", emit_formula(h)));
    }
    out.push_str(&format!("(assert (not {}))\n", emit_formula(goal)));
    out.push_str("(check-sat)\n");

    if opts.emit_get_value && !vars.is_empty() {
        let names: Vec<String> = vars.keys().map(|k| format_symbol(k)).collect();
        out.push_str(&format!("(get-value ({}))\n", names.join(" ")));
    }

    Ok(out)
}

/// Emits a 5-solver Pantheon script array in deterministic canonical slot order.
pub fn try_emit_pantheon_bundle(
    dialects: &[SolverDialect; PANTHEON_SOLVER_COUNT],
    hypotheses: &[Formula],
    goal: &Formula,
    opts: &PantheonEmitOptions,
) -> [Result<String, PantheonEmitError>; PANTHEON_SOLVER_COUNT] {
    [
        try_emit_query_for_dialect(dialects[0], hypotheses, goal, opts),
        try_emit_query_for_dialect(dialects[1], hypotheses, goal, opts),
        try_emit_query_for_dialect(dialects[2], hypotheses, goal, opts),
        try_emit_query_for_dialect(dialects[3], hypotheses, goal, opts),
        try_emit_query_for_dialect(dialects[4], hypotheses, goal, opts),
    ]
}

// ---------------------------------------------------------------------------
// Exact Boolean Circuit Bit-Blaster for OpenSMT (`QF_BV` -> `QF_UF`)
// ---------------------------------------------------------------------------

struct OpenSmtBitBlaster {
    max_width: u32,
    next_wire: usize,
    decls: Vec<String>,
    defs: Vec<String>,
    /// Deterministic map: `(var_name, width)` -> LSB-first bit wire symbol names.
    bv_vars: BTreeMap<String, Vec<String>>,
    bool_vars: BTreeMap<String, String>,
}

impl OpenSmtBitBlaster {
    fn new(max_width: u32) -> Self {
        Self {
            max_width,
            next_wire: 0,
            decls: Vec::new(),
            defs: Vec::new(),
            bv_vars: BTreeMap::new(),
            bool_vars: BTreeMap::new(),
        }
    }

    fn fresh_def(&mut self, expr: String) -> String {
        if expr == "true" || expr == "false" {
            return expr;
        }
        let id = self.next_wire;
        self.next_wire += 1;
        let sym = format!("__bb_{id}");
        self.defs
            .push(format!("(define-fun {sym} () Bool {expr})\n"));
        sym
    }

    fn declare_bv_var(&mut self, name: &str, width: u32) -> Result<Vec<String>, PantheonEmitError> {
        if width == 0 || width > self.max_width {
            return Err(PantheonEmitError::UnsupportedByDialect {
                dialect: SolverDialect::OpenSmt,
                detail: format!(
                    "bit-vector variable `{name}` width {width} exceeds bit-blast limit {}",
                    self.max_width
                ),
            });
        }
        if let Some(existing) = self.bv_vars.get(name) {
            return Ok(existing.clone());
        }
        let mut bits = Vec::with_capacity(width as usize);
        for i in 0..width {
            let sym = format_symbol(&format!("{name}__bit{i}"));
            self.decls.push(format!("(declare-const {sym} Bool)\n"));
            bits.push(sym);
        }
        self.bv_vars.insert(name.to_string(), bits.clone());
        Ok(bits)
    }

    fn declare_bool_var(&mut self, name: &str) -> String {
        if let Some(existing) = self.bool_vars.get(name) {
            return existing.clone();
        }
        let sym = format_symbol(name);
        self.decls.push(format!("(declare-const {sym} Bool)\n"));
        self.bool_vars.insert(name.to_string(), sym.clone());
        sym
    }

    fn bit_not(&mut self, a: &str) -> String {
        if a == "true" {
            "false".to_string()
        } else if a == "false" {
            "true".to_string()
        } else {
            self.fresh_def(format!("(not {a})"))
        }
    }

    fn bit_and(&mut self, a: &str, b: &str) -> String {
        if a == "false" || b == "false" {
            "false".to_string()
        } else if a == "true" {
            b.to_string()
        } else if b == "true" {
            a.to_string()
        } else {
            self.fresh_def(format!("(and {a} {b})"))
        }
    }

    fn bit_or(&mut self, a: &str, b: &str) -> String {
        if a == "true" || b == "true" {
            "true".to_string()
        } else if a == "false" {
            b.to_string()
        } else if b == "false" {
            a.to_string()
        } else {
            self.fresh_def(format!("(or {a} {b})"))
        }
    }

    fn bit_xor(&mut self, a: &str, b: &str) -> String {
        if a == "false" {
            b.to_string()
        } else if b == "false" {
            a.to_string()
        } else if a == "true" {
            self.bit_not(b)
        } else if b == "true" {
            self.bit_not(a)
        } else {
            self.fresh_def(format!("(xor {a} {b})"))
        }
    }

    fn bit_ite(&mut self, c: &str, t: &str, e: &str) -> String {
        if c == "true" {
            t.to_string()
        } else if c == "false" {
            e.to_string()
        } else if t == e {
            t.to_string()
        } else {
            self.fresh_def(format!("(ite {c} {t} {e})"))
        }
    }

    fn ripple_add(
        &mut self,
        lhs: &[String],
        rhs: &[String],
        carry_in: &str,
    ) -> Result<(Vec<String>, String), PantheonEmitError> {
        if lhs.len() != rhs.len() {
            return Err(PantheonEmitError::BitWidthMismatch {
                lhs: lhs.len(),
                rhs: rhs.len(),
            });
        }
        let mut out = Vec::with_capacity(lhs.len());
        let mut carry = carry_in.to_string();
        for (a, b) in lhs.iter().zip(rhs.iter()) {
            let axb = self.bit_xor(a, b);
            let sum = self.bit_xor(&axb, &carry);
            let ab = self.bit_and(a, b);
            let c_axb = self.bit_and(&carry, &axb);
            carry = self.bit_or(&ab, &c_axb);
            out.push(sum);
        }
        Ok((out, carry))
    }

    fn bv_eq(&mut self, lhs: &[String], rhs: &[String]) -> Result<String, PantheonEmitError> {
        if lhs.len() != rhs.len() {
            return Err(PantheonEmitError::BitWidthMismatch {
                lhs: lhs.len(),
                rhs: rhs.len(),
            });
        }
        if lhs.is_empty() {
            return Ok("true".to_string());
        }
        let mut parts = Vec::with_capacity(lhs.len());
        for (a, b) in lhs.iter().zip(rhs.iter()) {
            parts.push(format!("(= {a} {b})"));
        }
        Ok(self.fresh_def(format!("(and {})", parts.join(" "))))
    }

    fn bv_ult(&mut self, lhs: &[String], rhs: &[String]) -> Result<String, PantheonEmitError> {
        if lhs.len() != rhs.len() {
            return Err(PantheonEmitError::BitWidthMismatch {
                lhs: lhs.len(),
                rhs: rhs.len(),
            });
        }
        // a <u b iff carry-out of (a + ~b + 1) is 0.
        let inv_rhs: Vec<String> = rhs.iter().map(|b| self.bit_not(b)).collect();
        let (_, carry_out) = self.ripple_add(lhs, &inv_rhs, "true")?;
        Ok(self.bit_not(&carry_out))
    }

    fn bv_slt(&mut self, lhs: &[String], rhs: &[String]) -> Result<String, PantheonEmitError> {
        if lhs.len() != rhs.len() || lhs.is_empty() {
            return Err(PantheonEmitError::BitWidthMismatch {
                lhs: lhs.len(),
                rhs: rhs.len(),
            });
        }
        // Flip MSB of both operands and compare unsigned.
        let mut a = lhs.to_vec();
        let mut b = rhs.to_vec();
        let msb = a.len() - 1;
        a[msb] = self.bit_not(&a[msb]);
        b[msb] = self.bit_not(&b[msb]);
        self.bv_ult(&a, &b)
    }

    fn blast_bv_term(&mut self, term: &Term) -> Result<Vec<String>, PantheonEmitError> {
        match term {
            Term::Var(name, Sort::BitVec(w)) => self.declare_bv_var(name, *w),
            Term::BitVecLit(val, w) => {
                if *w == 0 || *w > self.max_width {
                    return Err(PantheonEmitError::UnsupportedByDialect {
                        dialect: SolverDialect::OpenSmt,
                        detail: format!("bit-vector literal width {w} exceeds limit"),
                    });
                }
                let mut bits = Vec::with_capacity(*w as usize);
                for i in 0..*w {
                    let is_one = ((*val >> i) & 1) != 0;
                    bits.push(if is_one { "true" } else { "false" }.to_string());
                }
                Ok(bits)
            }
            Term::BVAdd(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let (sum, _) = self.ripple_add(&la, &lb, "false")?;
                Ok(sum)
            }
            Term::BVSub(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let inv_b: Vec<String> = lb.iter().map(|bit| self.bit_not(bit)).collect();
                let (diff, _) = self.ripple_add(&la, &inv_b, "true")?;
                Ok(diff)
            }
            Term::BVNeg(a) => {
                let la = self.blast_bv_term(a)?;
                let zeros = vec!["false".to_string(); la.len()];
                let inv_a: Vec<String> = la.iter().map(|bit| self.bit_not(bit)).collect();
                let (neg, _) = self.ripple_add(&zeros, &inv_a, "true")?;
                Ok(neg)
            }
            Term::BVAnd(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                if la.len() != lb.len() {
                    return Err(PantheonEmitError::BitWidthMismatch {
                        lhs: la.len(),
                        rhs: lb.len(),
                    });
                }
                Ok(la
                    .iter()
                    .zip(lb.iter())
                    .map(|(x, y)| self.bit_and(x, y))
                    .collect())
            }
            Term::BVOr(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                if la.len() != lb.len() {
                    return Err(PantheonEmitError::BitWidthMismatch {
                        lhs: la.len(),
                        rhs: lb.len(),
                    });
                }
                Ok(la
                    .iter()
                    .zip(lb.iter())
                    .map(|(x, y)| self.bit_or(x, y))
                    .collect())
            }
            Term::BVXor(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                if la.len() != lb.len() {
                    return Err(PantheonEmitError::BitWidthMismatch {
                        lhs: la.len(),
                        rhs: lb.len(),
                    });
                }
                Ok(la
                    .iter()
                    .zip(lb.iter())
                    .map(|(x, y)| self.bit_xor(x, y))
                    .collect())
            }
            Term::BVNot(a) => {
                let la = self.blast_bv_term(a)?;
                Ok(la.iter().map(|x| self.bit_not(x)).collect())
            }
            Term::BVShl(a, b) => {
                let la = self.blast_bv_term(a)?;
                if let Term::BitVecLit(shift, _) = b.as_ref() {
                    let sh = (*shift).min(la.len() as u128) as usize;
                    let mut out = vec!["false".to_string(); la.len()];
                    let count = la.len().saturating_sub(sh);
                    out[sh..sh + count].clone_from_slice(&la[..count]);
                    Ok(out)
                } else {
                    // COVERAGE BOUNDARY: Symbolic variable-amount barrel shifts are excluded
                    // from OpenSMT boolean bit-blasting to avoid quadratic clause blowup.
                    Err(PantheonEmitError::UnsupportedByDialect {
                        dialect: SolverDialect::OpenSmt,
                        detail: "symbolic shift amount in BVShl".to_string(),
                    })
                }
            }
            Term::BVLshr(a, b) => {
                let la = self.blast_bv_term(a)?;
                if let Term::BitVecLit(shift, _) = b.as_ref() {
                    let sh = (*shift).min(la.len() as u128) as usize;
                    let mut out = vec!["false".to_string(); la.len()];
                    let count = la.len().saturating_sub(sh);
                    out[..count].clone_from_slice(&la[sh..sh + count]);
                    Ok(out)
                } else {
                    Err(PantheonEmitError::UnsupportedByDialect {
                        dialect: SolverDialect::OpenSmt,
                        detail: "symbolic shift amount in BVLshr".to_string(),
                    })
                }
            }
            Term::BVAshr(a, b) => {
                let la = self.blast_bv_term(a)?;
                if la.is_empty() {
                    return Ok(la);
                }
                if let Term::BitVecLit(shift, _) = b.as_ref() {
                    let sh = (*shift).min(la.len() as u128) as usize;
                    let sign = la[la.len() - 1].clone();
                    let mut out = vec![sign; la.len()];
                    let count = la.len().saturating_sub(sh);
                    out[..count].clone_from_slice(&la[sh..sh + count]);
                    Ok(out)
                } else {
                    Err(PantheonEmitError::UnsupportedByDialect {
                        dialect: SolverDialect::OpenSmt,
                        detail: "symbolic shift amount in BVAshr".to_string(),
                    })
                }
            }
            Term::ZeroExtend(k, a) => {
                let mut la = self.blast_bv_term(a)?;
                la.extend(std::iter::repeat_with(|| "false".to_string()).take(*k as usize));
                Ok(la)
            }
            Term::SignExtend(k, a) => {
                let mut la = self.blast_bv_term(a)?;
                let sign = la.last().cloned().unwrap_or_else(|| "false".to_string());
                la.extend(std::iter::repeat_with(|| sign.clone()).take(*k as usize));
                Ok(la)
            }
            Term::Extract(hi, lo, a) => {
                let la = self.blast_bv_term(a)?;
                let lo_idx = *lo as usize;
                let hi_idx = *hi as usize;
                if hi_idx >= la.len() || lo_idx > hi_idx {
                    return Err(PantheonEmitError::BitWidthMismatch {
                        lhs: hi_idx + 1,
                        rhs: la.len(),
                    });
                }
                Ok(la[lo_idx..=hi_idx].to_vec())
            }
            Term::BVConcat(hi_term, lo_term) => {
                // SMT-LIB2 concat(hi, lo): lo bits occupy indices 0..lo.len(), hi bits above.
                let mut lo_bits = self.blast_bv_term(lo_term)?;
                let hi_bits = self.blast_bv_term(hi_term)?;
                lo_bits.extend(hi_bits);
                Ok(lo_bits)
            }
            Term::Ite(cond, then_t, else_t) => {
                let c = self.blast_formula(cond)?;
                let lt = self.blast_bv_term(then_t)?;
                let le = self.blast_bv_term(else_t)?;
                if lt.len() != le.len() {
                    return Err(PantheonEmitError::BitWidthMismatch {
                        lhs: lt.len(),
                        rhs: le.len(),
                    });
                }
                Ok(lt
                    .iter()
                    .zip(le.iter())
                    .map(|(t, e)| self.bit_ite(&c, t, e))
                    .collect())
            }
            // COVERAGE BOUNDARY: Non-linear bit-vector multiplication/division/remainder,
            // SMT arrays (`Select`/`Store`), wide `BigBitVecLit` (> max_width), and `Fma`
            // are not bit-blasted for OpenSMT; use MathSAT5 or full QF_ABV solvers for those.
            other => Err(PantheonEmitError::UnsupportedByDialect {
                dialect: SolverDialect::OpenSmt,
                detail: format!("non-bitblastable term variant: {other:?}"),
            }),
        }
    }

    fn blast_bool_term(&mut self, term: &Term) -> Result<String, PantheonEmitError> {
        match term {
            Term::BoolLit(true) => Ok("true".to_string()),
            Term::BoolLit(false) => Ok("false".to_string()),
            Term::Var(name, Sort::Bool) => Ok(self.declare_bool_var(name)),
            Term::Ite(c, t, e) => {
                let cb = self.blast_formula(c)?;
                let tb = self.blast_bool_term(t)?;
                let eb = self.blast_bool_term(e)?;
                Ok(self.bit_ite(&cb, &tb, &eb))
            }
            other => Err(PantheonEmitError::UnsupportedByDialect {
                dialect: SolverDialect::OpenSmt,
                detail: format!("expected Bool term, got {other:?}"),
            }),
        }
    }

    fn blast_formula(&mut self, formula: &Formula) -> Result<String, PantheonEmitError> {
        match formula {
            Formula::True => Ok("true".to_string()),
            Formula::False => Ok("false".to_string()),
            Formula::Var(name) => Ok(self.declare_bool_var(name)),
            Formula::Not(p) => {
                let pb = self.blast_formula(p)?;
                Ok(self.bit_not(&pb))
            }
            Formula::And(list) => {
                if list.is_empty() {
                    return Ok("true".to_string());
                }
                let mut parts = Vec::with_capacity(list.len());
                for p in list {
                    parts.push(self.blast_formula(p)?);
                }
                if parts.len() == 1 {
                    Ok(parts.remove(0))
                } else {
                    Ok(self.fresh_def(format!("(and {})", parts.join(" "))))
                }
            }
            Formula::Or(list) => {
                if list.is_empty() {
                    return Ok("false".to_string());
                }
                let mut parts = Vec::with_capacity(list.len());
                for p in list {
                    parts.push(self.blast_formula(p)?);
                }
                if parts.len() == 1 {
                    Ok(parts.remove(0))
                } else {
                    Ok(self.fresh_def(format!("(or {})", parts.join(" "))))
                }
            }
            Formula::Implies(a, b) => {
                let ab = self.blast_formula(a)?;
                let bb = self.blast_formula(b)?;
                Ok(self.fresh_def(format!("(=> {ab} {bb})")))
            }
            Formula::Iff(a, b) => {
                let ab = self.blast_formula(a)?;
                let bb = self.blast_formula(b)?;
                Ok(self.fresh_def(format!("(= {ab} {bb})")))
            }
            Formula::Eq(a, b) => {
                if a.sort() == Some(Sort::Bool) || b.sort() == Some(Sort::Bool) {
                    let ab = self.blast_bool_term(a)?;
                    let bb = self.blast_bool_term(b)?;
                    Ok(self.fresh_def(format!("(= {ab} {bb})")))
                } else {
                    let la = self.blast_bv_term(a)?;
                    let lb = self.blast_bv_term(b)?;
                    self.bv_eq(&la, &lb)
                }
            }
            Formula::BvULt(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                self.bv_ult(&la, &lb)
            }
            Formula::BvULe(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let gt = self.bv_ult(&lb, &la)?;
                Ok(self.bit_not(&gt))
            }
            Formula::BvUGt(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                self.bv_ult(&lb, &la)
            }
            Formula::BvUGe(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let lt = self.bv_ult(&la, &lb)?;
                Ok(self.bit_not(&lt))
            }
            Formula::BvSLt(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                self.bv_slt(&la, &lb)
            }
            Formula::BvSLe(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let gt = self.bv_slt(&lb, &la)?;
                Ok(self.bit_not(&gt))
            }
            Formula::BvSGt(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                self.bv_slt(&lb, &la)
            }
            Formula::BvSGe(a, b) => {
                let la = self.blast_bv_term(a)?;
                let lb = self.blast_bv_term(b)?;
                let lt = self.bv_slt(&la, &lb)?;
                Ok(self.bit_not(&lt))
            }
            Formula::Forall { .. } | Formula::Exists { .. } => {
                Err(PantheonEmitError::UnsupportedByDialect {
                    dialect: SolverDialect::OpenSmt,
                    detail: "quantified formulas are not supported by OpenSMT QF_UF".to_string(),
                })
            }
        }
    }
}

fn emit_opensmt_bitblasted(
    hypotheses: &[Formula],
    goal: &Formula,
    opts: &PantheonEmitOptions,
) -> Result<String, PantheonEmitError> {
    let mut bb = OpenSmtBitBlaster::new(opts.opensmt_max_bitblast_width);

    // Pre-declare variables in deterministic BTreeMap order before traversing assertions.
    let mut vars = BTreeMap::new();
    for h in hypotheses {
        collect_formula_vars(h, &mut vars);
    }
    collect_formula_vars(goal, &mut vars);
    for (name, sort) in &vars {
        match sort {
            Sort::Bool => {
                let _ = bb.declare_bool_var(name);
            }
            Sort::BitVec(w) => {
                let _ = bb.declare_bv_var(name, *w)?;
            }
            Sort::Array(_, _) => {
                return Err(PantheonEmitError::UnsupportedByDialect {
                    dialect: SolverDialect::OpenSmt,
                    detail: format!("array variable `{name}` unsupported by OpenSMT bit-blaster"),
                });
            }
        }
    }

    let mut hyp_wires = Vec::with_capacity(hypotheses.len());
    for h in hypotheses {
        hyp_wires.push(bb.blast_formula(h)?);
    }
    let goal_wire = bb.blast_formula(goal)?;

    let mut out = String::new();
    if opts.produce_models {
        out.push_str("(set-option :produce-models true)\n");
    }
    out.push_str("(set-logic QF_UF)\n");
    for d in &bb.decls {
        out.push_str(d);
    }
    for def in &bb.defs {
        out.push_str(def);
    }
    for hw in hyp_wires {
        out.push_str(&format!("(assert {hw})\n"));
    }
    out.push_str(&format!("(assert (not {goal_wire}))\n"));
    out.push_str("(check-sat)\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_smtlib;

    #[test]
    fn test_pantheon_5_solver_emission_and_option_ordering() {
        let x = Term::var("x", Sort::bitvec(8));
        let goal = Formula::eq(
            Term::BVAdd(Box::new(x.clone()), Box::new(Term::bv_lit(0, 8))),
            x,
        );
        let opts = PantheonEmitOptions::default();

        let bundle = try_emit_pantheon_bundle(&SolverDialect::PANTHEON_LOCAL, &[], &goal, &opts);
        for (idx, item) in bundle.iter().enumerate() {
            let script = match item {
                Ok(s) => s,
                Err(e) => panic!("slot {idx} emission failed: {e}"),
            };
            assert!(
                validate_smtlib(script).is_ok(),
                "slot {idx} invalid SMT-LIB2:\n{script}"
            );
            let opt_pos = script.find("(set-option :produce-models true)");
            let logic_pos = script.find("(set-logic ");
            assert!(
                opt_pos < logic_pos,
                "slot {idx} must place set-option before set-logic"
            );
        }
    }
}
