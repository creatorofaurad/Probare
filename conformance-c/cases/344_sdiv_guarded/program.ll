; ModuleID = '344_sdiv_guarded/program.ll'
source_filename = "344_sdiv_guarded/program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f5(i32 noundef %0, i32 noundef %1) #0 !dbg !8 {
    #dbg_value(i32 %0, !13, !DIExpression(), !14)
    #dbg_value(i32 %1, !15, !DIExpression(), !14)
  %3 = icmp ne i32 %1, 0, !dbg !16
  br i1 %3, label %4, label %10, !dbg !18

4:                                                ; preds = %2
  %5 = icmp eq i32 %0, -2147483648, !dbg !19
  br i1 %5, label %6, label %8, !dbg !20

6:                                                ; preds = %4
  %7 = icmp eq i32 %1, -1, !dbg !21
  br i1 %7, label %10, label %8, !dbg !18

8:                                                ; preds = %6, %4
  %9 = sdiv i32 %0, %1, !dbg !22
  br label %11, !dbg !23

10:                                               ; preds = %6, %2
  br label %11, !dbg !24

11:                                               ; preds = %10, %8
  %.0 = phi i32 [ 0, %10 ], [ %9, %8 ], !dbg !25
  ret i32 %.0, !dbg !26
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "344_sdiv_guarded/program.c", directory: "/home/charles/.hermes/cache/scratch/t5/cases", checksumkind: CSK_MD5, checksum: "d88b008f2d9cf5c3e7dea023eb1fa508")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f5", scope: !1, file: !1, line: 1, type: !9, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11, !11, !11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "a", arg: 1, scope: !8, file: !1, line: 1, type: !11)
!14 = !DILocation(line: 0, scope: !8)
!15 = !DILocalVariable(name: "b", arg: 2, scope: !8, file: !1, line: 1, type: !11)
!16 = !DILocation(line: 1, column: 30, scope: !17)
!17 = distinct !DILexicalBlock(scope: !8, file: !1, line: 1, column: 28)
!18 = !DILocation(line: 1, column: 35, scope: !17)
!19 = !DILocation(line: 1, column: 42, scope: !17)
!20 = !DILocation(line: 1, column: 61, scope: !17)
!21 = !DILocation(line: 1, column: 66, scope: !17)
!22 = !DILocation(line: 1, column: 83, scope: !17)
!23 = !DILocation(line: 1, column: 74, scope: !17)
!24 = !DILocation(line: 1, column: 88, scope: !8)
!25 = !DILocation(line: 1, scope: !8)
!26 = !DILocation(line: 1, column: 98, scope: !8)
