define i32 @refcount_uaf() {
entry:
  %obj = call ptr @kzalloc(i64 16, i32 0)
  call void @kref_init(ptr %obj)
  %r1 = call i32 @kref_put(ptr %obj, ptr @release_cb)
  %field = getelementptr inbounds i8, ptr %obj, i64 4
  %v = load i32, ptr %field
  ret i32 %v
}

declare ptr @kzalloc(i64, i32)
declare void @kref_init(ptr)
declare i32 @kref_put(ptr, ptr)
declare void @release_cb(ptr)
