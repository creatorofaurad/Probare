define void @heap_fd_corrupt() {
entry:
  %a = call ptr @malloc(i64 32)
  %b = call ptr @malloc(i64 32)
  call void @free(ptr %b)
  %oob_fd = getelementptr i8, ptr %a, i64 32
  store i64 3735928559, ptr %oob_fd
  ret void
}
declare ptr @malloc(i64)
declare void @free(ptr)
