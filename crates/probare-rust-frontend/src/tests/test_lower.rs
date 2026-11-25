//! Lowering suite: 11 cases (zero leaks). SMT substring assertions are the emission contract.

use crate::lexer::{tokenize, Span};
use crate::lower::Lowerer;
use crate::lower_rust_source;
use crate::parser::{NodeId, Parser};
use crate::typecheck::{PrimTy, Ty, TypeChecker, TypedRustModule};
use probare_ir::ObligationKind;

struct Fix {
    tc: TypedRustModule,
}

impl Fix {
    fn empty() -> Self {
        let m = Parser::new(tokenize("").0).parse_module();
        let tc = TypeChecker::new(&m).finish();
        Self { tc }
    }
    fn lowerer(&self) -> Lowerer<'_> {
        Lowerer::new(&self.tc)
    }
}

#[test]
fn case_01_result_layout() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let lay = lw
        .emit_result_layout(&Ty::Prim(PrimTy::U64), &Ty::Prim(PrimTy::U8))
        .unwrap();
    assert_eq!(lay.payload_widths, vec![64, 8]);
}

#[test]
fn case_02_option_layout() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let lay = lw.emit_option_layout(&Ty::Prim(PrimTy::U32)).unwrap();
    assert_eq!(lay.payload_widths, vec![32]);
}

#[test]
fn case_03_fat_ptr() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let fp = lw.emit_fat_ptr(4);
    assert_eq!(fp.elem_size, 4);
    assert!(fp.ptr_sym.starts_with("fat_ptr_"));
}

#[test]
fn case_04_raw_deref_smt() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let o = lw.emit_raw_deref_obligation(NodeId(0), Span::default(), "p0", "b0", "e0", 8, 8, "0");
    assert!(matches!(o.kind, ObligationKind::RawPointerDeref));
    assert!(o.smt.contains("(bvuge p0 b0)"));
    assert!(o.smt.contains("(= (bvand p0 (_ bv7 64)) (_ bv0 64))"));
    assert!(o.smt.contains("(not freed_0)"));
}

#[test]
fn case_05_transmute_smt() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let o = lw.emit_transmute_obligation(NodeId(1), Span::default(), 64, 64, "dst_valid_1");
    assert!(matches!(o.kind, ObligationKind::TypePunning));
    assert!(o.smt.contains("(assert (= (_ bv64 32) (_ bv64 32)))"));
    assert!(o.smt.contains("(assert (dst_valid_1))"));
}

#[test]
fn case_06_leak_smt() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let o = lw.emit_leak_obligation(NodeId(2), Span::default(), "mtx0");
    assert!(matches!(o.kind, ObligationKind::Leak));
    assert!(o
        .smt
        .contains("(=> (forgotten_mtx0) (not requires_release_mtx0))"));
}

#[test]
fn case_07_uam_smt() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let o = lw.emit_uam_obligation(NodeId(3), Span::default(), "x0");
    assert!(matches!(o.kind, ObligationKind::UseAfterMove));
    assert!(o.smt.contains("(not (and moved_x0 used_x0))"));
}

#[test]
fn case_08_iterator_fuel() {
    let fix = Fix::empty();
    let mut lw = fix.lowerer();
    let s = lw.lower_iterator_loop("it0", 10_000);
    assert!(s.contains("fuel = 10000"));
    assert!(s.contains("iter_len_it0"));
}

#[test]
fn case_09_prelude_logic() {
    let fix = Fix::empty();
    let lw = fix.lowerer();
    let p = lw.smt_prelude();
    assert!(p.contains("(set-logic QF_ABV)"));
    assert!(p.contains("(declare-fun mem ( (_ BitVec 64) ) (_ BitVec 8))"));
}

#[test]
fn case_10_width_table() {
    let fix = Fix::empty();
    let lw = fix.lowerer();
    assert_eq!(lw.width_of(&Ty::Prim(PrimTy::Bool)).unwrap(), 1);
    assert_eq!(lw.width_of(&Ty::Prim(PrimTy::Char)).unwrap(), 32);
    assert_eq!(lw.width_of(&Ty::Prim(PrimTy::I128)).unwrap(), 128);
    assert_eq!(
        lw.width_of(&Ty::Tuple(vec![
            Ty::Prim(PrimTy::U8),
            Ty::Prim(PrimTy::U64)
        ]))
        .unwrap(),
        72
    );
}

#[test]
fn case_11_unsafe_site_obligation_soundness() {
    let src = "fn deref_raw() { unsafe { let p: *const u64 = &0u64; let _v = *p; } }";
    let typed = crate::check_rust_source(src).unwrap();
    assert_eq!(typed.unsafe_sites.len(), 1);
    let lowered = lower_rust_source(src).unwrap();
    let obs: Vec<_> = lowered
        .functions
        .iter()
        .flat_map(|f| f.obligations.iter())
        .collect();
    assert_eq!(obs.len(), typed.unsafe_sites.len());
    assert_eq!(obs[0].kind, ObligationKind::RawPointerDeref);
    assert!(obs[0].smt.contains("(bvand"));
    assert!(obs[0].smt.contains("(not freed_"));
}
