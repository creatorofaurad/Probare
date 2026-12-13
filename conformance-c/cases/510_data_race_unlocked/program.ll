@shared_counter = global i32 0

define ptr @worker_inc(ptr %arg) {
entry:
  %v = load i32, ptr @shared_counter
  %next = add i32 %v, 1
  store i32 %next, ptr @shared_counter
  ret ptr null
}

define ptr @worker_reset(ptr %arg) {
entry:
  store i32 0, ptr @shared_counter
  ret ptr null
}

define i32 @main() {
entry:
  %t1 = alloca [1 x i64]
  %t2 = alloca [1 x i64]
  %r1 = call i32 @pthread_create(ptr %t1, ptr null, ptr @worker_inc, ptr null)
  %r2 = call i32 @pthread_create(ptr %t2, ptr null, ptr @worker_reset, ptr null)
  %j1 = call i32 @pthread_join(i64 0, ptr null)
  %j2 = call i32 @pthread_join(i64 0, ptr null)
  ret i32 0
}

declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
