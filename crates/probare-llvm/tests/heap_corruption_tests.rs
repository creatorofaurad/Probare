//! Stage 3 verification tests: Bounded Heap / Slab Allocator State Machine
//! (`AllocatorState`) and `HeapCorruption` metadata safety predicate.

use probare_llvm::verify_ll;

#[test]
fn test_heap_inbounds_write_next_to_freed_chunk_is_proved() {
    let ir = r#"
define i64 @safe_adjacent_write() {
entry:
  %a = call ptr @malloc(i64 32)
  %b = call ptr @malloc(i64 32)
  call void @free(ptr %b)
  %p = getelementptr inbounds i8, ptr %a, i64 24
  store i64 777, ptr %p
  %r = load i64, ptr %p
  ret i64 %r
}
declare ptr @malloc(i64)
declare void @free(ptr)
"#;
    let rep = verify_ll(ir);
    assert!(rep.outcome.is_proved(), "safe write must prove: {rep:#?}");
    assert!(rep.functions[0]
        .obligations
        .iter()
        .any(|o| o.kind == "HeapCorruption" && o.outcome.is_proved()));
}

#[test]
fn test_heap_fd_corruption_is_refuted_and_confirmed() {
    let ir = r#"
define void @feng_shui_fd_overwrite() {
entry:
  %a = call ptr @k_malloc(i64 32)
  %b = call ptr @k_malloc(i64 32)
  call void @k_free(ptr %b)
  %fd_ptr = getelementptr i8, ptr %a, i64 32
  store i64 48879, ptr %fd_ptr
  ret void
}
declare ptr @k_malloc(i64)
declare void @k_free(ptr)
"#;
    let rep = verify_ll(ir);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let hc = rep.functions[0]
        .obligations
        .iter()
        .find(|o| o.kind == "HeapCorruption" && o.outcome.code() == "refuted");
    assert!(
        hc.is_some(),
        "expected refuted HeapCorruption obligation: {rep:#?}"
    );
    if let Some(ob) = hc {
        assert_eq!(ob.replay_result, "confirmed");
    }
}

#[test]
fn test_heap_bk_corruption_at_offset_plus_8_is_refuted() {
    let ir = r#"
define void @feng_shui_bk_overwrite() {
entry:
  %a = call ptr @malloc(i64 32)
  %b = call ptr @malloc(i64 32)
  call void @free(ptr %b)
  %bk_ptr = getelementptr i8, ptr %a, i64 40
  store i64 57005, ptr %bk_ptr
  ret void
}
declare ptr @malloc(i64)
declare void @free(ptr)
"#;
    let rep = verify_ll(ir);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let hc = rep.functions[0]
        .obligations
        .iter()
        .find(|o| o.kind == "HeapCorruption" && o.outcome.code() == "refuted");
    assert!(
        hc.is_some(),
        "expected refuted HeapCorruption on bk (+8) overwrite: {rep:#?}"
    );
    if let Some(ob) = hc {
        assert_eq!(ob.replay_result, "confirmed");
    }
}

#[test]
fn test_kmem_cache_slab_freelist_reuse_and_corruption() {
    let ir = r#"
define void @slab_feng_shui(i64 %idx) {
entry:
  %ok = icmp ule i64 %idx, 64
  call void @llvm.assume(i1 %ok)
  %obj1 = call ptr @kmem_cache_alloc(ptr null, i32 0)
  %obj2 = call ptr @kmem_cache_alloc(ptr null, i32 0)
  call void @kmem_cache_free(ptr null, ptr %obj2)
  %target = getelementptr i8, ptr %obj1, i64 %idx
  store i64 1, ptr %target
  ret void
}
declare void @llvm.assume(i1)
declare ptr @kmem_cache_alloc(ptr, i32)
declare void @kmem_cache_free(ptr, ptr)
"#;
    let rep = verify_ll(ir);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    assert!(rep.functions[0]
        .obligations
        .iter()
        .any(|o| o.kind == "HeapCorruption" && o.outcome.code() == "refuted"));
}
