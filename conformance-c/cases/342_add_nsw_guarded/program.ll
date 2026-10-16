; ModuleID = '342_add_nsw_guarded/program.ll'
source_filename = "342_add_nsw_guarded/program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f3(i32 noundef %0, i32 noundef %1) #0 !dbg !8 {
    #dbg_value(i32 %0, !13, !DIExpression(), !14)
    #dbg_value(i32 %1, !15, !DIExpression(), !14)
  %3 = icmp slt i32 %0, 1000, !dbg !16
  br i1 %3, label %4, label %12, !dbg !18

4:                                                ; preds = %2
  %5 = icmp slt i32 %1, 1000, !dbg !19
  br i1 %5, label %6, label %12, !dbg !20

6:                                                ; preds = %4
  %7 = icmp sgt i32 %0, -1000, !dbg !21
  br i1 %7, label %8, label %12, !dbg !22

8:                                                ; preds = %6
  %9 = icmp sgt i32 %1, -1000, !dbg !23
  br i1 %9, label %10, label %12, !dbg !22

10:                                               ; preds = %8
  %11 = add nsw i32 %0, %1, !dbg !24
  br label %13, !dbg !25

12:                                               ; preds = %8, %6, %4, %2
  br label %13, !dbg !26

13:                                               ; preds = %12, %10
  %.0 = phi i32 [ %11, %10 ], [ 0, %12 ], !dbg !27
  ret i32 %.0, !dbg !28
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "342_add_nsw_guarded/program.c", directory: "/home/charles/.hermes/cache/scratch/t5/cases", checksumkind: CSK_MD5, checksum: "2694939a4a454a75750458e9ef87ac13")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f3", scope: !1, file: !1, line: 1, type: !9, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11, !11, !11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "a", arg: 1, scope: !8, file: !1, line: 1, type: !11)
!14 = !DILocation(line: 0, scope: !8)
!15 = !DILocalVariable(name: "b", arg: 2, scope: !8, file: !1, line: 1, type: !11)
!16 = !DILocation(line: 1, column: 30, scope: !17)
!17 = distinct !DILexicalBlock(scope: !8, file: !1, line: 1, column: 28)
!18 = !DILocation(line: 1, column: 37, scope: !17)
!19 = !DILocation(line: 1, column: 42, scope: !17)
!20 = !DILocation(line: 1, column: 49, scope: !17)
!21 = !DILocation(line: 1, column: 54, scope: !17)
!22 = !DILocation(line: 1, column: 62, scope: !17)
!23 = !DILocation(line: 1, column: 67, scope: !17)
!24 = !DILocation(line: 1, column: 85, scope: !17)
!25 = !DILocation(line: 1, column: 76, scope: !17)
!26 = !DILocation(line: 1, column: 90, scope: !8)
!27 = !DILocation(line: 1, scope: !8)
!28 = !DILocation(line: 1, column: 100, scope: !8)
