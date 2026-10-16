//! T7 loop tests: bounded unwinding, unwinding assertion, and verdict cap.
//!
//! Pure unit tests exercise `unroll_function` / `lower_function` without the
//! solvers; solver-backed tests use `verify_module_with_bound` and require z3
//! and cvc5 (as the existing C-path conformance test does).

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;

use probare_llvm::ir::{Function, Inst};
use probare_llvm::{lower_function, parse_module, unroll_function, verify_module_with_bound};
use probare_verdict::{Outcome, UnknownReason as VR};

/// A simple counted loop `for (i=0; i<4; i++) s += i;` with no overflow flags.
const LOOP_SUM4: &str = "define i32 @f() {\n\
entry:\n\
  br label %loop\n\
loop:\n\
  %i = phi i32 [ 0, %entry ], [ %inc, %body ]\n\
  %s = phi i32 [ 0, %entry ], [ %s2, %body ]\n\
  %c = icmp slt i32 %i, 4\n\
  br i1 %c, label %body, label %exit\n\
body:\n\
  %s2 = add i32 %s, %i\n\
  %inc = add i32 %i, 1\n\
  br label %loop\n\
exit:\n\
  ret i32 %s\n\
}\n";

/// The same loop over a free parameter `n` with an `nsw` accumulator.
const LOOP_PARAM_NSW: &str = "define i32 @f(i32 %n) {\n\
entry:\n\
  br label %loop\n\
loop:\n\
  %i = phi i32 [ 0, %entry ], [ %inc, %body ]\n\
  %s = phi i32 [ 0, %entry ], [ %s2, %body ]\n\
  %c = icmp slt i32 %i, %n\n\
  br i1 %c, label %body, label %exit\n\
body:\n\
  %s2 = add nsw i32 %s, %i\n\
  %inc = add i32 %i, 1\n\
  br label %loop\n\
exit:\n\
  ret i32 %s\n\
}\n";

/// A two-level nested loop over a free parameter `n` (outer) and a fixed
/// inner trip count of 3.
const NESTED2: &str = "define i32 @f(i32 %n) {\n\
entry:\n\
  br label %outer\n\
outer:\n\
  %i = phi i32 [ 0, %entry ], [ %inc_i, %outer.latch ]\n\
  %c = icmp slt i32 %i, %n\n\
  br i1 %c, label %inner.pre, label %exit\n\
inner.pre:\n\
  br label %inner\n\
inner:\n\
  %j = phi i32 [ 0, %inner.pre ], [ %inc_j, %inner.body ]\n\
  %cj = icmp slt i32 %j, 3\n\
  br i1 %cj, label %inner.body, label %outer.latch\n\
inner.body:\n\
  %inc_j = add i32 %j, 1\n\
  br label %inner\n\
outer.latch:\n\
  %inc_i = add i32 %i, 1\n\
  br label %outer\n\
exit:\n\
  ret i32 %i\n\
}\n";

fn parse_one(src: &str) -> Function {
    let m = parse_module(src).expect("parse");
    m.functions.into_iter().next().expect("one function")
}

fn lower_after_unroll(src: &str, k: u64) -> Vec<probare_llvm::Obligation> {
    let m = parse_module(src).expect("parse");
    let func = m.functions.first().expect("one function");
    let unrolled = unroll_function(func, k).expect("unroll");
    lower_function(&unrolled, &m).expect("lower").obligations
}

fn all_names_defined(func: &Function) -> Vec<String> {
    let mut names = Vec::new();
    for b in &func.blocks {
        names.push(b.name.clone());
        for inst in &b.insts {
            if let Some(r) = inst.result() {
                names.push(r.to_string());
            }
        }
    }
    names
}

// SPEC: T7.R001
#[test]
fn has_loop_detects_back_edge() {
    assert!(probare_llvm::has_loop(&parse_one(LOOP_SUM4)));
    let acyclic = parse_one("define i32 @g(i32 %a) {\n  %r = add i32 %a, 1\n  ret i32 %r\n}\n");
    assert!(!probare_llvm::has_loop(&acyclic));
}

// SPEC: T7.R002
// SPEC: T7.R011
#[test]
fn unroll_produces_k_copies_with_fresh_names() {
    let func = parse_one(LOOP_SUM4);
    let unrolled = unroll_function(&func, 5).expect("unroll");
    // 5 copies of the two loop blocks (loop + body) plus entry + exit.
    assert_eq!(unrolled.blocks.len(), 5 * 2 + 2);
    // No name collision: every defined block/SSA name is unique.
    let names = all_names_defined(&unrolled);
    let uniq: HashSet<&String> = names.iter().collect();
    assert_eq!(uniq.len(), names.len(), "duplicate names: {names:?}");
    // Acyclic after unrolling: no back-edge remains.
    assert!(!probare_llvm::has_loop(&unrolled));
}

// SPEC: T7.R003
#[test]
fn unroll_adds_unwind_assertion() {
    let obs = lower_after_unroll(LOOP_SUM4, 5);
    let unwind: Vec<_> = obs.iter().filter(|o| o.kind == "Unwind").collect();
    assert_eq!(unwind.len(), 1, "exactly one Unwind obligation");
    assert_eq!(unwind[0].goal, probare_ir::Formula::False);
    assert!(unwind[0].label.contains("Unwind"));
}

// SPEC: T7.R008
#[test]
fn nested_loop_unrolls_inner_per_outer() {
    let func = parse_one(NESTED2);
    let unrolled = unroll_function(&func, 3).expect("unroll");
    // Inner (3 copies) x outer (3 copies) => 9 copies of `inner`, plus the
    // outer blocks (3 copies) and the non-loop entry/exit/latch blocks.
    let inner_copies = unrolled
        .blocks
        .iter()
        .filter(|b| {
            b.name.starts_with("inner.")
                && b.name
                    .split('.')
                    .nth(1)
                    .map_or(false, |s| s.chars().all(|c| c.is_ascii_digit()))
        })
        .count();
    assert_eq!(inner_copies, 9, "3x3 inner copies");
    assert!(!probare_llvm::has_loop(&unrolled));
}

// SPEC: T7.R007
#[test]
fn nest_too_large_is_unsupported() {
    // 65^2 > 4096 copies, so a two-level nest at K=65 must be rejected.
    let func = parse_one(NESTED2);
    let err = unroll_function(&func, 65).unwrap_err();
    match err {
        probare_llvm::LlvmError::Unsupported { construct, .. } => {
            assert_eq!(construct, "loop_nest_too_large");
        }
        other => panic!("expected Unsupported(loop_nest_too_large), got {other:?}"),
    }
}

fn require_solvers() {
    for s in ["z3", "cvc5"] {
        assert!(
            probare_driver::is_available(s),
            "required solver '{s}' is not available in PATH"
        );
    }
}

// SPEC: T7.R012
#[test]
fn counted_loop_proved_with_sufficient_bound() {
    require_solvers();
    let rep = verify_module_with_bound(LOOP_SUM4, 5);
    assert_eq!(rep.outcome.code(), "proved", "report: {rep:#?}");
    // I2: unwind bound recorded for the loop function.
    let f = &rep.functions[0];
    assert_eq!(f.unwind_bound, Some(5));
    assert_eq!(rep.unwind_bound, 5);
}

// SPEC: T7.R010
#[test]
fn unwind_bound_recorded_in_report() {
    require_solvers();
    let rep = verify_module_with_bound(LOOP_SUM4, 6);
    assert_eq!(rep.unwind_bound, 6);
    assert_eq!(rep.functions[0].unwind_bound, Some(6));
    // Acyclic function records None per-function but keeps the run bound.
    let rep2 = verify_module_with_bound(
        "define i32 @g(i32 %a) {\n  %r = add i32 %a, 1\n  ret i32 %r\n}\n",
        6,
    );
    assert_eq!(rep2.functions[0].unwind_bound, None);
}

// SPEC: T7.R013
// SPEC: T7.R005
#[test]
fn counted_loop_insufficient_bound_is_unknown() {
    require_solvers();
    let rep = verify_module_with_bound(LOOP_SUM4, 2);
    assert_eq!(rep.outcome.code(), "unknown");
    match rep.outcome {
        Outcome::Unknown(VR::BoundInsufficient) => {}
        other => panic!("expected Unknown(BoundInsufficient), got {other:?}"),
    }
}

// SPEC: T7.R014
#[test]
fn param_loop_with_nsw_never_proved() {
    require_solvers();
    let rep = verify_module_with_bound(LOOP_PARAM_NSW, 8);
    assert!(
        !rep.outcome.is_proved(),
        "a loop over a free parameter must never be PROVED"
    );
}

// SPEC: T7.R015
#[test]
fn nested_two_level_never_proved_without_both_unwind() {
    require_solvers();
    let rep = verify_module_with_bound(NESTED2, 3);
    assert!(!rep.outcome.is_proved());
    eprintln!("DEBUG_OUTCOME: {:?}", rep.functions[0].outcome);
    let unwind_count = rep.functions[0]
        .obligations
        .iter()
        .filter(|o| o.kind == "Unwind")
        .count();
    assert!(
        unwind_count >= 1,
        "expected Unwind obligations, got {unwind_count}"
    );
}

// SPEC: T7.R004
#[test]
fn refuted_inside_bound_is_refuted_not_unknown() {
    require_solvers();
    // `%s2 = add nsw i32 %s, 1073741824` overflows i32 on the second iteration
    // (0 + 2^30 then 2^30 + 2^30 = 2^31, out of i32 range), inside K=3.
    let src = "define i32 @f() {\n\
entry:\n\
  br label %loop\n\
loop:\n\
  %i = phi i32 [ 0, %entry ], [ %inc, %body ]\n\
  %s = phi i32 [ 0, %entry ], [ %s2, %body ]\n\
  %c = icmp slt i32 %i, 3\n\
  br i1 %c, label %body, label %exit\n\
body:\n\
  %s2 = add nsw i32 %s, 1073741824\n\
  %inc = add i32 %i, 1\n\
  br label %loop\n\
exit:\n\
  ret i32 %s\n\
}\n";
    let rep = verify_module_with_bound(src, 3);
    // A confirmed overflow bug inside the bound takes precedence over the
    // bound-insufficient cap.
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
}

// SPEC: T7.R006
#[test]
fn proved_only_when_every_obligation_proved() {
    require_solvers();
    // When proved, every obligation (including Unwind) is proved.
    let rep = verify_module_with_bound(LOOP_SUM4, 5);
    assert_eq!(rep.outcome.code(), "proved");
    for ob in &rep.functions[0].obligations {
        assert!(ob.outcome.is_proved(), "obligation {} not proved", ob.kind);
    }
}

// SPEC: T7.R009
#[test]
fn i1_property_loop_never_proved_without_proved_unwind() {
    require_solvers();
    // Property I1 over a family of generated loop programs: for every loop
    // function, PROVED implies a proved Unwind obligation is present.
    let programs: [(&str, u64); 4] = [
        (LOOP_SUM4, 5),
        (LOOP_SUM4, 2),
        (LOOP_PARAM_NSW, 8),
        (NESTED2, 3),
    ];
    for (src, k) in programs {
        let rep = verify_module_with_bound(src, k);
        for f in &rep.functions {
            if f.outcome.is_proved() {
                let proved_unwind = f
                    .obligations
                    .iter()
                    .any(|o| o.kind == "Unwind" && o.outcome.is_proved());
                assert!(
                    proved_unwind,
                    "function {} is PROVED but has no proved Unwind obligation",
                    f.name
                );
            }
        }
    }
}

// SPEC: T7.R009
#[test]
fn unwind_assertion_sat_is_not_a_bug() {
    require_solvers();
    // An unproved Unwind obligation must never surface as `refuted`; it caps at
    // `unknown`. LOOP_PARAM_NSW has no bug within K=8, only an unproved unwind.
    let rep = verify_module_with_bound(LOOP_PARAM_NSW, 8);
    assert_ne!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    assert_eq!(rep.outcome.code(), "unknown");
}

// The `Unwind` variant carries no result (terminator).
#[test]
fn unwind_is_a_terminator_without_result() {
    assert_eq!(Inst::Unwind.result(), None);
}
