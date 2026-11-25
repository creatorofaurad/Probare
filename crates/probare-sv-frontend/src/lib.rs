//! SystemVerilog-2017 frontend for Probare Vector B.
//! 4-state values (0, 1, X, Z) and SVA assertions are first-class.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod lexer;
pub mod lower;
pub mod parser;

#[cfg(test)]
mod tests;

pub use lexer::{Base, Nybble, SvLexError, SvNumber, SvToken, SvTokenKind, KEYWORDS};
pub use lower::{FsmSpec, Register, SvLowerError, SvLowered, SvLowerer};
pub use parser::{
    AlwaysKind, ConcKind, DesignUnit, Dir, Generate, Modport, Port, SvDesign, SvExpr, SvItem,
    SvParseError, SvParser, SvProperty, SvSequence, SvStmt, SvType,
};

/// Parse SV source into a design (recover-on-error; `Err` on hard diagnostics).
pub fn parse_sv_source(src: &str) -> Result<SvDesign, SvParseError> {
    let (toks, errs) = lexer::tokenize(src);
    let mut p = parser::SvParser::new(toks);
    let design = p.parse_design();
    let first = errs
        .into_iter()
        .map(SvParseError::Lex)
        .chain(p.errors)
        .next();
    match first {
        Some(e) => Err(e),
        None => Ok(design),
    }
}

/// Parse + lower to SMT Logic IR (trust boundary).
pub fn lower_sv_source(src: &str) -> Result<SvLowered, SvLowerError> {
    let d = parse_sv_source(src).map_err(SvLowerError::Parse)?;
    let mut lw = lower::SvLowerer::new(&d);
    lw.lower_design()?;
    Ok(lw.finish())
}
