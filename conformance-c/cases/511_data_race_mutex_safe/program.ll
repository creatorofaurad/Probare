@shared_counter = global i32 0
@counter_mtx = global i32 0

define ptr @worker_locked_a(ptr %arg) {
entry:
  %l = call i32 @pthread_mutex_lock(ptr @counter_mtx)
  %v = load i32, ptr @shared_counter
  %next = add i32 %v, 1
  store i32 %next, ptr @shared_counter
  %u = call i32 @pthread_mutex_unlock(ptr @counter_mtx)
  ret ptr null
}

define ptr @worker_locked_b(ptr %arg) {
entry:
  %l = call i32 @pthread_mutex_lock(ptr @counter_mtx)
  store i32 42, ptr @shared_counter
  %u = call i32 @pthread_mutex_unlock(ptr @counter_mtx)
  ret ptr null
}

define i32 @main() {
entry:
  %t1 = alloca [1 x i64]
  %t2 = alloca [1 x i64]
  %r1 = call i32 @pthread_create(ptr %t1, ptr null, ptr @worker_locked_a, ptr null)
  %r2 = call i32 @pthread_create(ptr %t2, ptr null, ptr @worker_locked_b, ptr null)
  %j1 = call i32 @pthread_join(i64 0, ptr null)
  %j2 = call i32 @pthread_join(i64 0, ptr null)
  ret i32 0
}

declare i32 @pthread_mutex_lock(ptr)
declare i32 @pthread_mutex_unlock(ptr)
declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
