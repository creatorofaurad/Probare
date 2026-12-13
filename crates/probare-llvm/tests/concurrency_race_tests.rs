//! Stage 2 verification tests: Context-bounded concurrent data-race verification
//! (`DataRace` / `concurrency.rs`) across `pthread_create`, ISR/workqueue annotations,
//! mutex/spinlock synchronization, atomics, and path-sensitive interleaving state.

use probare_llvm::verify_ll;

#[test]
fn test_unlocked_two_thread_race_on_shared_arg_is_refuted() {
    let ir = r#"
%struct.ring_state = type { i32, i32 }

define ptr @isr_thread(ptr %ring) {
entry:
  %head = getelementptr inbounds %struct.ring_state, ptr %ring, i64 0, i32 0
  store i32 1, ptr %head
  ret ptr null
}

define ptr @worker_thread(ptr %ring) {
entry:
  %head = getelementptr inbounds %struct.ring_state, ptr %ring, i64 0, i32 0
  %v = load i32, ptr %head
  ret ptr null
}

define i32 @main() {
entry:
  %ring = alloca %struct.ring_state
  %h = getelementptr inbounds %struct.ring_state, ptr %ring, i64 0, i32 0
  %t = getelementptr inbounds %struct.ring_state, ptr %ring, i64 0, i32 1
  store i32 0, ptr %h
  store i32 0, ptr %t
  %tid1 = alloca [1 x i64]
  %tid2 = alloca [1 x i64]
  %c1 = call i32 @pthread_create(ptr %tid1, ptr null, ptr @isr_thread, ptr %ring)
  %c2 = call i32 @pthread_create(ptr %tid2, ptr null, ptr @worker_thread, ptr %ring)
  %j1 = call i32 @pthread_join(i64 0, ptr null)
  %j2 = call i32 @pthread_join(i64 0, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
"#;
    let rep = verify_ll(ir);
    assert_eq!(rep.outcome.code(), "refuted", "report: {rep:#?}");
    let race_ob = rep
        .functions
        .iter()
        .flat_map(|f| f.obligations.iter())
        .find(|o| o.kind == "DataRace" && o.outcome.code() == "refuted");
    assert!(
        race_ob.is_some(),
        "expected confirmed DataRace obligation: {rep:#?}"
    );
    if let Some(ob) = race_ob {
        assert_eq!(ob.replay_result, "confirmed");
    }
}

#[test]
fn test_disjoint_struct_fields_without_lock_is_proved() {
    let ir = r#"
%struct.split = type { i32, i32 }

define ptr @writer_f0(ptr %s) {
entry:
  %p0 = getelementptr inbounds %struct.split, ptr %s, i64 0, i32 0
  store i32 11, ptr %p0
  ret ptr null
}

define ptr @writer_f1(ptr %s) {
entry:
  %p1 = getelementptr inbounds %struct.split, ptr %s, i64 0, i32 1
  store i32 22, ptr %p1
  ret ptr null
}

define i32 @main() {
entry:
  %s = alloca %struct.split
  %tid1 = alloca [1 x i64]
  %tid2 = alloca [1 x i64]
  %c1 = call i32 @pthread_create(ptr %tid1, ptr null, ptr @writer_f0, ptr %s)
  %c2 = call i32 @pthread_create(ptr %tid2, ptr null, ptr @writer_f1, ptr %s)
  %j1 = call i32 @pthread_join(i64 0, ptr null)
  %j2 = call i32 @pthread_join(i64 0, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
"#;
    let rep = verify_ll(ir);
    assert!(
        rep.outcome.is_proved(),
        "disjoint struct fields must not false-positive as a DataRace: {rep:#?}"
    );
}

#[test]
fn test_path_sensitive_interleaving_race_and_dead_branch_proof() {
    // Only races in the [producer -> consumer] interleaving where `@ready` becomes 1!
    let racy_ir = r#"
@ready = global i32 0
@payload = global i32 0

define ptr @producer(ptr %arg) {
entry:
  store i32 77, ptr @payload
  store atomic i32 1, ptr @ready seq_cst, align 4
  ret ptr null
}

define ptr @consumer(ptr %arg) {
entry:
  %r = load atomic i32, ptr @ready seq_cst, align 4
  %go = icmp eq i32 %r, 1
  br i1 %go, label %touch, label %done

touch:
  store i32 88, ptr @payload
  br label %done

done:
  ret ptr null
}

define i32 @main() {
entry:
  %t1 = alloca [1 x i64]
  %t2 = alloca [1 x i64]
  %c1 = call i32 @pthread_create(ptr %t1, ptr null, ptr @producer, ptr null)
  %c2 = call i32 @pthread_create(ptr %t2, ptr null, ptr @consumer, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
"#;
    let racy_rep = verify_ll(racy_ir);
    assert_eq!(racy_rep.outcome.code(), "refuted", "report: {racy_rep:#?}");

    // Dead guard (`%r == 999` is unreachable across ALL interleavings since `@ready` is 0 or 1!) -> PROVED!
    let unreachable_race_ir = r#"
@ready = global i32 0
@payload = global i32 0

define ptr @producer(ptr %arg) {
entry:
  store i32 77, ptr @payload
  store atomic i32 1, ptr @ready seq_cst, align 4
  ret ptr null
}

define ptr @consumer_dead(ptr %arg) {
entry:
  %r = load atomic i32, ptr @ready seq_cst, align 4
  %impossible = icmp eq i32 %r, 999
  br i1 %impossible, label %touch, label %done

touch:
  store i32 88, ptr @payload
  br label %done

done:
  ret ptr null
}

define i32 @main() {
entry:
  %t1 = alloca [1 x i64]
  %t2 = alloca [1 x i64]
  %c1 = call i32 @pthread_create(ptr %t1, ptr null, ptr @producer, ptr null)
  %c2 = call i32 @pthread_create(ptr %t2, ptr null, ptr @consumer_dead, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
"#;
    let safe_rep = verify_ll(unreachable_race_ir);
    assert!(
        safe_rep.outcome.is_proved(),
        "unreachable branch across all K_ctx interleavings must prove safe: {safe_rep:#?}"
    );
}

#[test]
fn test_isr_vs_workqueue_concurrent_annotation_spinlock() {
    let racy_isr = r#"
@free_desc_top = global i32 0

define void @virtio_isr_slice() {
entry:
  %t = load i32, ptr @free_desc_top
  %n = add i32 %t, 1
  store i32 %n, ptr @free_desc_top
  ret void
}

; __probare_concurrent(virtio_isr_slice)
define void @virtq_add_slice() {
entry:
  %t = load i32, ptr @free_desc_top
  %n = sub i32 %t, 1
  store i32 %n, ptr @free_desc_top
  ret void
}
"#;
    let racy_rep = verify_ll(racy_isr);
    assert_eq!(racy_rep.outcome.code(), "refuted", "report: {racy_rep:#?}");

    let spinlock_safe_isr = r#"
@free_desc_top = global i32 0
@vq_lock = global i32 0

define void @virtio_isr_locked() {
entry:
  call void @k_spin_lock(ptr @vq_lock)
  %t = load i32, ptr @free_desc_top
  %n = add i32 %t, 1
  store i32 %n, ptr @free_desc_top
  call void @k_spin_unlock(ptr @vq_lock)
  ret void
}

; __probare_concurrent(virtio_isr_locked)
define void @virtq_add_locked() {
entry:
  call void @k_spin_lock(ptr @vq_lock)
  %t = load i32, ptr @free_desc_top
  %n = sub i32 %t, 1
  store i32 %n, ptr @free_desc_top
  call void @k_spin_unlock(ptr @vq_lock)
  ret void
}

declare void @k_spin_lock(ptr)
declare void @k_spin_unlock(ptr)
"#;
    let safe_rep = verify_ll(spinlock_safe_isr);
    assert!(
        safe_rep.outcome.is_proved(),
        "k_spin_lock protected ISR+workqueue pair must prove safe: {safe_rep:#?}"
    );
}
