define i32 @refcount_safe() {
entry:
  %obj = call ptr @kzalloc(i64 16, i32 0)
  call void @kref_init(ptr %obj)
  call void @kref_get(ptr %obj)
  %r1 = call i32 @kref_put(ptr %obj, ptr @release_cb)
  %field = getelementptr inbounds i8, ptr %obj, i64 8
  store i32 42, ptr %field
  %v = load i32, ptr %field
  %r2 = call i32 @kref_put(ptr %obj, ptr @release_cb)
  ret i32 %v
}

declare ptr @kzalloc(i64, i32)
declare void @kref_init(ptr)
declare void @kref_get(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @release_cb(ptr)
