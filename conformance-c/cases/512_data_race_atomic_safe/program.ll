@atomic_val = global i32 0

define ptr @atomic_writer(ptr %arg) {
entry:
  %old = atomicrmw add ptr @atomic_val, i32 1 seq_cst
  ret ptr null
}

define ptr @atomic_reader(ptr %arg) {
entry:
  %cur = load atomic i32, ptr @atomic_val seq_cst, align 4
  ret ptr null
}

define i32 @main() {
entry:
  %t1 = alloca [1 x i64]
  %t2 = alloca [1 x i64]
  %r1 = call i32 @pthread_create(ptr %t1, ptr null, ptr @atomic_writer, ptr null)
  %r2 = call i32 @pthread_create(ptr %t2, ptr null, ptr @atomic_reader, ptr null)
  %j1 = call i32 @pthread_join(i64 0, ptr null)
  %j2 = call i32 @pthread_join(i64 0, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
