define void @kfree_uaf() {
entry:
  %buf = call ptr @kzalloc(i64 8, i32 0)
  store i32 7, ptr %buf
  call void @kfree(ptr %buf)
  store i32 9, ptr %buf
  ret void
}

declare ptr @kzalloc(i64, i32)
declare void @kfree(ptr)
