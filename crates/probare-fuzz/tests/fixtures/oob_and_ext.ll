; ModuleID = 'oob_and_ext'
source_filename = "oob_and_ext.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-f80:128-n8:16:32:64-S128"
target triple = "x86_64-unknown-linux-gnu"

declare i32 @external_hook(i32)

define i32 @vulnerable_with_ext(i32 %idx, i32 %flag) !dbg !6 {
entry:
  %buf = alloca [4 x i32], align 16
  %p0 = getelementptr inbounds [4 x i32], ptr %buf, i64 0, i64 0
  store i32 10, ptr %p0, align 4
  %is_ext = icmp eq i32 %flag, 1337
  br i1 %is_ext, label %ext_call, label %check_oob

ext_call:
  %ext_v = call i32 @external_hook(i32 %idx), !dbg !10
  ret i32 %ext_v

check_oob:
  %is_trigger = icmp eq i32 %idx, 7
  br i1 %is_trigger, label %oob_store, label %safe_exit

oob_store:
  %idx64 = sext i32 %idx to i64
  %bad_ptr = getelementptr [4 x i32], ptr %buf, i64 0, i64 %idx64, !dbg !11
  store i32 99, ptr %bad_ptr, align 4, !dbg !11
  ret i32 99

safe_exit:
  ret i32 0
}

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!3, !4}

!0 = distinct !DICompileUnit(language: DW_LANG_C99, file: !1, producer: "clang", isOptimized: true, runtimeVersion: 0, emissionKind: FullDebug)
!1 = !DIFile(filename: "oob_and_ext.c", directory: ".")
!3 = !{i32 7, !"Dwarf Version", i32 5}
!4 = !{i32 2, !"Debug Info Version", i32 3}
!6 = distinct !DISubprogram(name: "vulnerable_with_ext", scope: !1, file: !1, line: 10, scopeLine: 10, unit: !0)
!10 = !DILocation(line: 25, column: 12, scope: !6)
!11 = !DILocation(line: 42, column: 5, scope: !6)
