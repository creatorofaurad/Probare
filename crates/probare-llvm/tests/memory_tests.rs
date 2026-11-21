//! T8 memory-model tests: hand-written `.ll` programs exercising alloca,
//! load/store, getelementptr, struct layout, aliasing and unsupported
//! constructs against the full pipeline and the lowering directly.

#![allow(missing_docs)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_llvm::ir::{Function, Module};
use probare_llvm::{lower_function, parse_module, verify_module_with_bound};

fn parse_func(src: &str) -> (Module, Function) {
    let m = parse_module(src).expect("parse");
    let f = m.functions.first().expect("one function").clone();
    (m, f)
}

fn verify(src: &str) -> probare_llvm::LlvmVerificationReport {
    verify_module_with_bound(src, 8)
}

fn lower(src: &str) -> Vec<probare_llvm::Obligation> {
    let (m, f) = parse_func(src);
    lower_function(&f, &m).expect("lower").obligations
}

// A single i32 array object with a store then a load of the same element.
const STORE_LOAD: &str = "define i32 @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr inbounds [4 x i32], ptr %a, i64 0, i32 %i\n\
  store i32 7, ptr %p\n\
  %v = load i32, ptr %p\n\
  ret i32 %v\n\
}\n";

// SPEC: T8.R001
// SPEC: T8.R012
#[test]
fn alloca_store_load_proved() {
    // Guard the index so the OobGep/Oob obligations hold; the store-then-load
    // round-trip must prove (R001: alloca creates a real object; R012).
    let src = "define i32 @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr [4 x i32], ptr %a, i64 0, i64 0\n\
  store i32 7, ptr %p\n\
  %v = load i32, ptr %p\n\
  ret i32 %v\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "proved", "report: {rep:#?}");
}

// SPEC: T8.R002
#[test]
fn load_emits_oob_and_uninit() {
    // STORE_LOAD has one store (Oob) and one load (Oob + Uninit): two Oob total.
    let obs = lower(STORE_LOAD);
    let oob = obs.iter().filter(|o| o.kind == "Oob").count();
    let uninit = obs.iter().filter(|o| o.kind == "Uninit").count();
    assert_eq!(oob, 2, "one Oob from the store, one from the load");
    assert_eq!(uninit, 1, "exactly one Uninit from the load");
}

// SPEC: T8.R003
#[test]
fn store_emits_oob() {
    let src = "define void @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr inbounds [4 x i32], ptr %a, i64 0, i32 %i\n\
  store i32 7, ptr %p\n\
  ret void\n\
}\n";
    let obs = lower(src);
    // OobGep (from the gep) + Oob (from the store); no Uninit (no load).
    let oob = obs.iter().filter(|o| o.kind == "Oob").count();
    let uninit = obs.iter().filter(|o| o.kind == "Uninit").count();
    assert_eq!(oob, 1, "exactly one Oob from the store");
    assert_eq!(uninit, 0, "no load, no Uninit");
}

// SPEC: T8.R004
#[test]
fn inbounds_gep_emits_oobgep() {
    let src = "define void @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr inbounds [4 x i32], ptr %a, i64 0, i32 %i\n\
  ret void\n\
}\n";
    let obs = lower(src);
    assert_eq!(
        obs.iter().filter(|o| o.kind == "OobGep").count(),
        1,
        "exactly one OobGep from the inbounds gep"
    );
}

// SPEC: T8.R006
#[test]
fn distinct_objects_do_not_alias() {
    // Two arrays: write a[0], read b[0] (never written) -> Uninit refuted,
    // proving the two objects' memory is independent.
    let src = "define i32 @f() {\n\
  %a = alloca [4 x i32]\n\
  %b = alloca [4 x i32]\n\
  %pa = getelementptr inbounds [4 x i32], ptr %a, i64 0, i64 0\n\
  store i32 5, ptr %pa\n\
  %pb = getelementptr inbounds [4 x i32], ptr %b, i64 0, i64 0\n\
  %v = load i32, ptr %pb\n\
  ret i32 %v\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let kinds: Vec<&str> = rep.functions[0]
        .obligations
        .iter()
        .filter(|o| !o.outcome.is_proved())
        .map(|o| o.kind.as_str())
        .collect();
    assert_eq!(
        kinds,
        vec!["Uninit"],
        "only the Uninit obligation is refuted"
    );
}

// SPEC: T8.R007
#[test]
fn struct_padding_layout() {
    // struct { i8, i32 } has the i32 field at offset 4 (3 bytes padding).
    let src = "%struct.S = type { i8, i32 }\n\
define i32 @f() {\n\
  %s = alloca %struct.S\n\
  %b = getelementptr inbounds %struct.S, ptr %s, i32 0, i32 1\n\
  store i32 7, ptr %b\n\
  %v = load i32, ptr %b\n\
  ret i32 %v\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "proved", "report: {rep:#?}");
    // The field offset must be 4 (not 1), verified via the module layout.
    let (m, _) = parse_func(src);
    assert_eq!(m.structs[0].1.fields[1].1, 4, "i32 field at offset 4");
}

// SPEC: T8.R008 (updated in Phase 1: opaque ptr -> BV64 symbol; dereferenced ptr -> monolithic memory)
#[test]
fn pointer_param_opaque_and_dereferenced_modeled() {
    // 1. Opaque pointer parameter (passed to callee, never dereferenced) -> BV64 symbol, PROVED
    let opaque_src = "\
define i32 @callee(ptr %h, i32 %x) {\n\
  %ok = icmp slt i32 %x, 100\n\
  call void @__probare_requires(i1 %ok)\n\
  %r = add nsw i32 %x, 1\n\
  ret i32 %r\n\
}\n\
define i32 @caller(ptr %ctx) {\n\
  %r = call i32 @callee(ptr %ctx, i32 41)\n\
  ret i32 %r\n\
}\n";
    let opaque_rep = verify(opaque_src);
    assert_eq!(
        opaque_rep.outcome.code(),
        "proved",
        "opaque pointer parameter must be modeled as BV64 and prove: {opaque_rep:#?}"
    );

    // 2. Dereferenced pointer parameter with no size contract -> REFUTED (Oob)
    let deref_unguarded = "define i32 @f(ptr %p) {\n  %v = load i32, ptr %p\n  ret i32 %v\n}\n";
    let deref_rep = verify(deref_unguarded);
    assert_eq!(
        deref_rep.outcome.code(),
        "refuted",
        "unguarded dereferenced pointer parameter must refute Oob: {deref_rep:#?}"
    );

    // 3. Dereferenced pointer parameter guarded by __probare_requires(p.size >= 4) -> PROVED
    let deref_guarded = "; __probare_requires(p.size >= 4)\ndefine i32 @f_safe(ptr %p) {\n  %v = load i32, ptr %p\n  ret i32 %v\n}\n";
    let guarded_rep = verify(deref_guarded);
    assert_eq!(
        guarded_rep.outcome.code(),
        "proved",
        "guarded dereferenced pointer parameter must prove: {guarded_rep:#?}"
    );

    // 4. Single-solver invocation must NEVER mint ProvedToken (returns proved_single_solver)
    let single_rep = probare_llvm::verify_module_with_solver(deref_guarded, 8, Some("z3"));
    assert_eq!(single_rep.outcome.code(), "proved_single_solver");
    assert!(
        !single_rep.outcome.is_proved(),
        "single-solver mode must never satisfy Outcome::is_proved()"
    );
}

// SPEC: T8.R009
#[test]
fn memcpy_is_unsupported() {
    let src = "define void @f(ptr %a, ptr %b) {\n\
  call void @llvm.memcpy.p0.p0.i64(ptr %a, ptr %b, i64 4, i1 false)\n\
  ret void\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "unsupported", "report: {rep:#?}");
}

// SPEC: T8.R010
#[test]
fn guarded_in_bounds_proved_unguarded_refuted() {
    let guarded = "define i32 @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %c = icmp ult i32 %i, 4\n\
  br i1 %c, label %ok, label %out\n\
ok:\n\
  %p = getelementptr inbounds [4 x i32], ptr %a, i64 0, i32 %i\n\
  store i32 0, ptr %p\n\
  %v = load i32, ptr %p\n\
  ret i32 %v\n\
out:\n\
  ret i32 0\n\
}\n";
    assert_eq!(verify(guarded).outcome.code(), "proved");

    let unguarded = STORE_LOAD;
    assert_eq!(verify(unguarded).outcome.code(), "refuted");
}

// SPEC: T8.R011
#[test]
fn reading_unwritten_byte_is_refuted() {
    let src = "define i32 @f() {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr inbounds [4 x i32], ptr %a, i64 0, i64 2\n\
  %v = load i32, ptr %p\n\
  ret i32 %v\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
}

// SPEC: T8.R003
// A non-inbounds gep emits no OobGep, so the store's Oob is the sole bounds
// check; this is the M118 killer (dropping Oob would prove an out-of-bounds
// store).
#[test]
fn non_inbounds_gep_store_refuted_by_oob() {
    let src = "define void @f(i32 %i) {\n\
  %a = alloca [4 x i32]\n\
  %p = getelementptr [4 x i32], ptr %a, i64 0, i32 %i\n\
  store i32 0, ptr %p\n\
  ret void\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let kinds: Vec<&str> = rep.functions[0]
        .obligations
        .iter()
        .filter(|o| !o.outcome.is_proved())
        .map(|o| o.kind.as_str())
        .collect();
    assert_eq!(kinds, vec!["Oob"], "only Oob refutes a non-inbounds gep");
}

#[test]
fn ptr_union_conditional_select_inbounds_proved() {
    let src = "define i32 @f(i1 %c) {\n\
  %a = alloca [4 x i32]\n\
  %b = alloca [4 x i32]\n\
  %pa = getelementptr [4 x i32], ptr %a, i64 0, i64 0\n\
  %pb = getelementptr [4 x i32], ptr %b, i64 0, i64 0\n\
  store i32 10, ptr %pa\n\
  store i32 20, ptr %pb\n\
  %ptr = select i1 %c, ptr %pa, ptr %pb\n\
  %val = load i32, ptr %ptr\n\
  ret i32 %val\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "proved", "report: {rep:#?}");
}

#[test]
fn ptr_union_conditional_select_oob_refuted() {
    let src = "define i32 @f(i1 %c) {\n\
  %a = alloca [2 x i32]\n\
  %b = alloca [8 x i32]\n\
  %pa = getelementptr [2 x i32], ptr %a, i64 0, i64 4\n\
  %pb = getelementptr [8 x i32], ptr %b, i64 0, i64 1\n\
  %ptr = select i1 %c, ptr %pa, ptr %pb\n\
  %val = load i32, ptr %ptr\n\
  ret i32 %val\n\
}\n";
    let rep = verify(src);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let kinds: Vec<&str> = rep.functions[0]
        .obligations
        .iter()
        .filter(|o| !o.outcome.is_proved())
        .map(|o| o.kind.as_str())
        .collect();
    assert!(
        kinds.contains(&"Oob"),
        "Oob must be refuted on the out-of-bounds branch"
    );
}
