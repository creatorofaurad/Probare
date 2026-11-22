define i64 @heap_safe_write() {
entry:
  %a = call ptr @malloc(i64 32)
  %b = call ptr @malloc(i64 32)
  call void @free(ptr %b)
  %slot = getelementptr inbounds i8, ptr %a, i64 16
  store i64 42, ptr %slot
  %v = load i64, ptr %slot
  ret i64 %v
}
declare ptr @malloc(i64)
declare void @free(ptr)
