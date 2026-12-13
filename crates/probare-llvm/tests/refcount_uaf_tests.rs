//! Stage 1 verification tests: Refcount Use-After-Free (`UseAfterFree`) and
//! Underflow (`RefcountUnderflow`) across dual-solver consensus and concrete replay.

use probare_llvm::verify_ll;

#[test]
fn test_kref_get_put_balanced_is_proved() {
    let ir = r#"
define i32 @safe_driver_use() {
entry:
  %dev = call ptr @kzalloc(i64 16, i32 0)
  call void @kref_init(ptr %dev)
  call void @kref_get(ptr %dev)
  %dropped = call i32 @kref_put(ptr %dev, ptr @dev_release)
  %val_ptr = getelementptr inbounds i8, ptr %dev, i64 4
  store i32 123, ptr %val_ptr
  %loaded = load i32, ptr %val_ptr
  %final_drop = call i32 @kref_put(ptr %dev, ptr @dev_release)
  ret i32 %loaded
}
declare ptr @kzalloc(i64, i32)
declare void @kref_init(ptr)
declare void @kref_get(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @dev_release(ptr)
"#;
    let report = verify_ll(ir);
    assert!(
        report.outcome.is_proved(),
        "balanced kref_get/kref_put lifecycle must prove safe: {report:#?}"
    );
}

#[test]
fn test_uaf_after_kref_put_is_refuted_and_confirmed() {
    let ir = r#"
define i32 @buggy_uaf_read() {
entry:
  %dev = call ptr @kzalloc(i64 16, i32 0)
  call void @kref_init(ptr %dev)
  %dropped = call i32 @kref_put(ptr %dev, ptr @dev_release)
  %val_ptr = getelementptr inbounds i8, ptr %dev, i64 8
  %bad = load i32, ptr %val_ptr
  ret i32 %bad
}
declare ptr @kzalloc(i64, i32)
declare void @kref_init(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @dev_release(ptr)
"#;
    let report = verify_ll(ir);
    assert_eq!(report.outcome.code(), "refuted", "report: {report:#?}");
    let uaf_ob = report
        .functions
        .iter()
        .flat_map(|f| f.obligations.iter())
        .find(|o| o.kind == "UseAfterFree" && o.outcome.code() == "refuted");
    assert!(
        uaf_ob.is_some(),
        "expected refuted UseAfterFree obligation: {report:#?}"
    );
    if let Some(ob) = uaf_ob {
        assert_eq!(ob.replay_result, "confirmed");
    }
}

#[test]
fn test_refcount_underflow_on_double_put_is_refuted_and_confirmed() {
    let ir = r#"
define void @buggy_double_put() {
entry:
  %dev = call ptr @kmalloc(i64 16, i32 0)
  call void @kref_init(ptr %dev)
  %d1 = call i32 @kref_put(ptr %dev, ptr @dev_release)
  %d2 = call i32 @kref_put(ptr %dev, ptr @dev_release)
  ret void
}
declare ptr @kmalloc(i64, i32)
declare void @kref_init(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @dev_release(ptr)
"#;
    let report = verify_ll(ir);
    assert_eq!(report.outcome.code(), "refuted", "report: {report:#?}");
    let uf_ob = report
        .functions
        .iter()
        .flat_map(|f| f.obligations.iter())
        .find(|o| o.kind == "RefcountUnderflow" && o.outcome.code() == "refuted");
    assert!(
        uf_ob.is_some(),
        "expected refuted RefcountUnderflow obligation: {report:#?}"
    );
    if let Some(ob) = uf_ob {
        assert_eq!(ob.replay_result, "confirmed");
    }
}

#[test]
fn test_refcount_dec_and_test_early_return_vs_fallthrough_uaf() {
    let safe_ir = r#"
; __probare_requires(ch.size >= 16)
define void @release_safe(ptr %ch) {
entry:
  %dead = call i1 @refcount_dec_and_test(ptr %ch)
  br i1 %dead, label %do_free, label %still_alive

do_free:
  call void @kfree(ptr %ch)
  ret void

still_alive:
  %f = getelementptr inbounds i8, ptr %ch, i64 4
  store i32 99, ptr %f
  ret void
}
declare i1 @refcount_dec_and_test(ptr)
declare void @kfree(ptr)
"#;
    let safe_rep = verify_ll(safe_ir);
    assert!(
        safe_rep.outcome.is_proved(),
        "early return after refcount_dec_and_test+kfree must prove safe: {safe_rep:#?}"
    );

    let buggy_ir = r#"
; __probare_requires(ch.size >= 16)
define void @release_buggy_fallthrough(ptr %ch) {
entry:
  %dead = call i1 @refcount_dec_and_test(ptr %ch)
  br i1 %dead, label %do_free, label %after

do_free:
  call void @kfree(ptr %ch)
  br label %after

after:
  %f = getelementptr inbounds i8, ptr %ch, i64 4
  store i32 99, ptr %f
  ret void
}
declare i1 @refcount_dec_and_test(ptr)
declare void @kfree(ptr)
"#;
    let buggy_rep = verify_ll(buggy_ir);
    assert_eq!(
        buggy_rep.outcome.code(),
        "refuted",
        "fallthrough deref after refcount_dec_and_test+kfree must refute: {buggy_rep:#?}"
    );
}

#[test]
fn test_struct_field_refcnt_and_atomicrmw_uaf() {
    let field_uaf_ir = r#"
%struct.chan = type { i32, i32 }
; __probare_requires(c.size >= 8)
define void @xnu_style_field_uaf(ptr %c) {
entry:
  %ch_refcnt = getelementptr inbounds %struct.chan, ptr %c, i64 0, i32 0
  %old = load i32, ptr %ch_refcnt
  %dec = add i32 %old, -1
  store i32 %dec, ptr %ch_refcnt
  %zero = icmp eq i32 %dec, 0
  br i1 %zero, label %free_it, label %done

free_it:
  call void @zfree(ptr %c, ptr %c)
  br label %done

done:
  %data = getelementptr inbounds %struct.chan, ptr %c, i64 0, i32 1
  store i32 7, ptr %data
  ret void
}
declare void @zfree(ptr, ptr)
"#;
    let rep = verify_ll(field_uaf_ir);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");

    let atomic_ir = r#"
define void @atomic_rc_underflow() {
entry:
  %p = call ptr @kzalloc(i64 8, i32 0)
  %o1 = atomicrmw sub ptr %p, i32 1 seq_cst
  %o2 = atomicrmw sub ptr %p, i32 1 seq_cst
  ret void
}
declare ptr @kzalloc(i64, i32)
"#;
    let atomic_rep = verify_ll(atomic_ir);
    assert_eq!(
        atomic_rep.outcome.code(),
        "refuted",
        "report: {atomic_rep:#?}"
    );
}
