; ModuleID = 'tmp.ll'
source_filename = "program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f() #0 !dbg !8 {
    #dbg_value(i32 0, !13, !DIExpression(), !14)
    #dbg_value(i32 0, !15, !DIExpression(), !17)
  br label %1, !dbg !18

1:                                                ; preds = %5, %0
  %.01 = phi i32 [ 0, %0 ], [ %6, %5 ], !dbg !19
  %.0 = phi i32 [ 0, %0 ], [ %4, %5 ], !dbg !20
    #dbg_value(i32 %.0, !13, !DIExpression(), !14)
    #dbg_value(i32 %.01, !15, !DIExpression(), !17)
  %2 = icmp slt i32 %.01, 3, !dbg !21
  br i1 %2, label %3, label %7, !dbg !23

3:                                                ; preds = %1
  %4 = add nsw i32 %.0, 1073741824, !dbg !24
    #dbg_value(i32 %4, !13, !DIExpression(), !14)
  br label %5, !dbg !25

5:                                                ; preds = %3
  %6 = add nsw i32 %.01, 1, !dbg !26
    #dbg_value(i32 %6, !15, !DIExpression(), !17)
  br label %1, !dbg !27, !llvm.loop !28

7:                                                ; preds = %1
  ret i32 %.0, !dbg !31
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "program.c", directory: "/home/charles/Probare/conformance-c/cases/421_loop_nsw_overflow", checksumkind: CSK_MD5, checksum: "ab2253d66ed308e0ff1faa84253d4db2")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f", scope: !1, file: !1, line: 1, type: !9, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "s", scope: !8, file: !1, line: 1, type: !11)
!14 = !DILocation(line: 0, scope: !8)
!15 = !DILocalVariable(name: "i", scope: !16, file: !1, line: 1, type: !11)
!16 = distinct !DILexicalBlock(scope: !8, file: !1, line: 1, column: 26)
!17 = !DILocation(line: 0, scope: !16)
!18 = !DILocation(line: 1, column: 31, scope: !16)
!19 = !DILocation(line: 1, scope: !16)
!20 = !DILocation(line: 1, scope: !8)
!21 = !DILocation(line: 1, column: 44, scope: !22)
!22 = distinct !DILexicalBlock(scope: !16, file: !1, line: 1, column: 26)
!23 = !DILocation(line: 1, column: 26, scope: !16)
!24 = !DILocation(line: 1, column: 56, scope: !22)
!25 = !DILocation(line: 1, column: 54, scope: !22)
!26 = !DILocation(line: 1, column: 50, scope: !22)
!27 = !DILocation(line: 1, column: 26, scope: !22)
!28 = distinct !{!28, !23, !29, !30}
!29 = !DILocation(line: 1, column: 59, scope: !16)
!30 = !{!"llvm.loop.mustprogress"}
!31 = !DILocation(line: 1, column: 71, scope: !8)
