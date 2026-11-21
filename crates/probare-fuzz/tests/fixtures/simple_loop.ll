; ModuleID = 'simple_loop'
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-f80:128-n8:16:32:64-S128"
target triple = "x86_64-unknown-linux-gnu"

define i32 @bounded_loop(i32 %n) {
entry:
  br label %loop_hdr

loop_hdr:
  %i = phi i32 [ 0, %entry ], [ %next_i, %loop_body ]
  %acc = phi i32 [ 0, %entry ], [ %next_acc, %loop_body ]
  %cmp = icmp ult i32 %i, %n
  br i1 %cmp, label %loop_body, label %exit

loop_body:
  %next_acc = add i32 %acc, 1
  %next_i = add i32 %i, 1
  br label %loop_hdr

exit:
  ret i32 %acc
}
