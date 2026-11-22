define i64 @heap_reused_slot_safe() {
entry:
  %a = call ptr @kmalloc(i64 32, i32 0)
  %b = call ptr @kmalloc(i64 32, i32 0)
  %d = call ptr @kmalloc(i64 32, i32 0)
  call void @kfree(ptr %b)
  call void @kfree(ptr %d)
  %c = call ptr @kmalloc(i64 32, i32 0)
  %slot = getelementptr inbounds i8, ptr %c, i64 8
  store i64 99, ptr %slot
  %v = load i64, ptr %slot
  ret i64 %v
}
declare ptr @kmalloc(i64, i32)
declare void @kfree(ptr)
