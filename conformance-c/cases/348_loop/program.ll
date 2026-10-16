; ModuleID = '348_loop/program.ll'
source_filename = "348_loop/program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f9(i32 noundef %0) #0 !dbg !8 {
    #dbg_value(i32 %0, !13, !DIExpression(), !14)
    #dbg_value(i32 0, !15, !DIExpression(), !14)
    #dbg_value(i32 0, !16, !DIExpression(), !14)
  br label %2, !dbg !17

2:                                                ; preds = %4, %1
  %.01 = phi i32 [ 0, %1 ], [ %6, %4 ], !dbg !18
  %.0 = phi i32 [ 0, %1 ], [ %5, %4 ], !dbg !18
    #dbg_value(i32 %.0, !16, !DIExpression(), !14)
    #dbg_value(i32 %.01, !15, !DIExpression(), !14)
  %3 = icmp slt i32 %.01, %0, !dbg !19
  br i1 %3, label %4, label %7, !dbg !17

4:                                                ; preds = %2
  %5 = add nsw i32 %.0, %.01, !dbg !20
    #dbg_value(i32 %5, !16, !DIExpression(), !14)
  %6 = add nsw i32 %.01, 1, !dbg !22
    #dbg_value(i32 %6, !15, !DIExpression(), !14)
  br label %2, !dbg !17, !llvm.loop !23

7:                                                ; preds = %2
  ret i32 %.0, !dbg !26
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "348_loop/program.c", directory: "/home/charles/.hermes/cache/scratch/t5/cases", checksumkind: CSK_MD5, checksum: "3e757cd27d2a5e3bb6a853726b3c602d")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f9", scope: !1, file: !1, line: 1, type: !9, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11, !11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "n", arg: 1, scope: !8, file: !1, line: 1, type: !11)
!14 = !DILocation(line: 0, scope: !8)
!15 = !DILocalVariable(name: "i", scope: !8, file: !1, line: 1, type: !11)
!16 = !DILocalVariable(name: "s", scope: !8, file: !1, line: 1, type: !11)
!17 = !DILocation(line: 1, column: 35, scope: !8)
!18 = !DILocation(line: 1, scope: !8)
!19 = !DILocation(line: 1, column: 44, scope: !8)
!20 = !DILocation(line: 1, column: 53, scope: !21)
!21 = distinct !DILexicalBlock(scope: !8, file: !1, line: 1, column: 49)
!22 = !DILocation(line: 1, column: 60, scope: !21)
!23 = distinct !{!23, !17, !24, !25}
!24 = !DILocation(line: 1, column: 64, scope: !8)
!25 = !{!"llvm.loop.mustprogress"}
!26 = !DILocation(line: 1, column: 66, scope: !8)
