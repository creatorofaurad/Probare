; ModuleID = 'dead_and_safe'
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-f80:128-n8:16:32:64-S128"
target triple = "x86_64-unknown-linux-gnu"

define i32 @no_loop_branch(i32 %x) {
entry:
  %always_false = icmp eq i32 0, 1
  br i1 %always_false, label %dead_block, label %live_check

dead_block:
  %bad = sdiv i32 %x, 0
  ret i32 %bad

live_check:
  %masked = and i32 %x, 15
  %res = add nsw i32 %masked, 1
  ret i32 %res
}
