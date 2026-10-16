//! Lowering unit tests: obligation kinds, labels, and path conditions, without
//! invoking the solvers. Covers the playbook T5 lowering rules.

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_llvm::{lower_function, parse_module};

fn lower_one(src: &str) -> Vec<probare_llvm::Obligation> {
    let module = match parse_module(src) {
        Ok(m) => m,
        Err(e) => panic!("parse error: {e:?}"),
    };
    let func = module.functions.first().expect("one function");
    match lower_function(func, &module) {
        Ok(l) => l.obligations,
        Err(e) => panic!("lower error: {e:?}"),
    }
}

fn kinds(src: &str) -> Vec<String> {
    let mut v: Vec<String> = lower_one(src).into_iter().map(|o| o.kind).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
// SPEC: T5.R003
fn add_nsw_yields_addnsw() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = add nsw i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["AddNsw".to_string()]);
}

#[test]
// SPEC: T5.R004
fn add_nuw_yields_addnuw() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = add nuw i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["AddNuw".to_string()]);
}

#[test]
// SPEC: T5.R005
fn sub_nsw_zero_yields_negmin() {
    let src = "define i32 @f(i32 %a) {\n  %r = sub nsw i32 0, %a\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["NegMin".to_string()]);
}

#[test]
// SPEC: T5.R005
fn sub_nsw_yields_subnsw() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = sub nsw i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["SubNsw".to_string()]);
}

#[test]
// SPEC: T5.R006
fn sdiv_yields_divzero() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = sdiv i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["DivZero".to_string()]);
}

#[test]
// SPEC: T5.R006
fn udiv_yields_divzero() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = udiv i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["DivZero".to_string()]);
}

#[test]
// SPEC: T5.R007
fn shl_yields_shiftrange() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = shl i32 %a, %b\n  ret i32 %r\n}\n";
    assert_eq!(kinds(src), vec!["ShiftRange".to_string()]);
}

#[test]
// SPEC: T5.R015
fn no_flags_yields_no_obligations() {
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %r = add i32 %a, %b\n  ret i32 %r\n}\n";
    assert!(kinds(src).is_empty());
}

#[test]
// SPEC: T5.R011
fn unreachable_yields_false_goal() {
    let src = "define i32 @f(i32 %a) {\n  br i1 true, label %dead, label %ok\ndead:\n  unreachable\nok:\n  ret i32 %a\n}\n";
    let obs = lower_one(src);
    let un = obs.iter().find(|o| o.kind == "Unreachable");
    assert!(un.is_some(), "expected an Unreachable obligation");
    assert_eq!(un.unwrap().goal, probare_ir::Formula::False);
}

#[test]
// SPEC: T5.R009
fn phi_preserves_label() {
    let src = "define i32 @f(i32 %a) {\n  %c = icmp ne i32 %a, 0\n  br i1 %c, label %then, label %else\nthen:\n  br label %end\nelse:\n  br label %end\nend:\n  %r = phi i32 [ 1, %then ], [ 2, %else ]\n  ret i32 %r\n}\n";
    let obs = lower_one(src);
    // No obligations from the phi itself, but the phi must lower without error.
    assert!(obs.is_empty());
}

#[test]
// SPEC: T5.R013
fn loop_yields_unsupported() {
    let src = "define i32 @f(i32 %n) {\nentry:\n  br label %loop\nloop:\n  %i = phi i32 [ 0, %entry ], [ %inc, %loop ]\n  %inc = add nsw i32 %i, 1\n  %c = icmp slt i32 %i, %n\n  br i1 %c, label %loop, label %exit\nexit:\n  ret i32 %i\n}\n";
    let module = parse_module(src).expect("parse");
    let func = module.functions.first().expect("func");
    let err = lower_function(func, &module).unwrap_err();
    match err {
        probare_llvm::LlvmError::Unsupported { construct, .. } => {
            assert_eq!(construct, "loop_requires_T7");
        }
        other => panic!("expected Unsupported(loop_requires_T7), got {other:?}"),
    }
}

#[test]
// SPEC: T5.R014
fn float_yields_unsupported() {
    let src =
        "define float @f(float %x) {\n  %r = fmul float %x, 2.000000e+00\n  ret float %r\n}\n";
    let module = parse_module(src).expect("parse");
    let func = module.functions.first().expect("func");
    let err = lower_function(func, &module).unwrap_err();
    assert!(matches!(err, probare_llvm::LlvmError::Unsupported { .. }));
}

#[test]
// SPEC: T5.R016
fn call_inlining_substitutes_arguments() {
    // g's AddNsw obligation must be inlined into f with the argument bound.
    let src = "define i32 @g(i32 %x, i32 %y) {\n  %r = add nsw i32 %x, %y\n  ret i32 %r\n}\ndefine i32 @f(i32 %a) {\n  %r = call i32 @g(i32 %a, i32 5)\n  ret i32 %r\n}\n";
    let obs = lower_one(src);
    assert_eq!(obs.len(), 1);
    assert_eq!(obs[0].kind, "AddNsw");
    assert!(obs[0].label.starts_with("g:"));
}

#[test]
// SPEC: T5.R017
fn recursion_yields_unsupported() {
    let src = "define i32 @f(i32 %a) {\n  %r = call i32 @f(i32 %a)\n  ret i32 %r\n}\n";
    let module = parse_module(src).expect("parse");
    let func = module.functions.first().expect("func");
    let err = lower_function(func, &module).unwrap_err();
    match err {
        probare_llvm::LlvmError::Unsupported { construct, .. } => {
            assert_eq!(construct, "recursion");
        }
        other => panic!("expected Unsupported(recursion), got {other:?}"),
    }
}

#[test]
// SPEC: T5.R002
fn unknown_opcode_yields_unsupported() {
    let src = "define i32 @f(i32 %a) {\n  %r = load i32, ptr null\n  ret i32 %r\n}\n";
    let module = parse_module(src).expect("parse");
    let func = module.functions.first().expect("func");
    let err = lower_function(func, &module).unwrap_err();
    assert!(matches!(err, probare_llvm::LlvmError::Unsupported { .. }));
}

#[test]
// SPEC: T5.R012
fn assume_conjoins_condition_into_path() {
    // The `llvm.assume` conjoins `b != 0` into the path condition, so the
    // AddNsw obligation carries an extra hypothesis beyond the entry PC.
    let src = "define i32 @f(i32 %a, i32 %b) {\n  %c = icmp ne i32 %b, 0\n  call void @llvm.assume(i1 %c)\n  %r = add nsw i32 %a, %b\n  ret i32 %r\n}\n";
    let obs = lower_one(src);
    assert_eq!(obs.len(), 1);
    assert_eq!(obs[0].kind, "AddNsw");
    assert_eq!(obs[0].hypotheses.len(), 2, "entry PC + assumed condition");
}

#[test]
// SPEC: T5.R008
fn casts_and_select_lower_without_error() {
    let src = "define i64 @f(i32 %a) {\n  %e = sext i32 %a to i64\n  %t = trunc i64 %e to i32\n  %z = zext i32 %t to i64\n  %c = icmp sgt i32 %a, 0\n  %s = select i1 %c, i64 %z, i64 0\n  ret i64 %s\n}\n";
    let obs = lower_one(src);
    assert!(obs.is_empty());
}
