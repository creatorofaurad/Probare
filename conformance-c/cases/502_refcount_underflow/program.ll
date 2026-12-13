define void @refcount_underflow() {
entry:
  %obj = call ptr @kmalloc(i64 16, i32 0)
  call void @kref_init(ptr %obj)
  %r1 = call i32 @kref_put(ptr %obj, ptr @release_cb)
  %r2 = call i32 @kref_put(ptr %obj, ptr @release_cb)
  ret void
}

declare ptr @kmalloc(i64, i32)
declare void @kref_init(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @release_cb(ptr)
