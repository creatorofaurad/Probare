; ModuleID = '346_shl_guarded/program.ll'
source_filename = "346_shl_guarded/program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f7(i32 noundef %0, i32 noundef %1) #0 !dbg !10 {
    #dbg_value(i32 %0, !15, !DIExpression(), !16)
    #dbg_value(i32 %1, !17, !DIExpression(), !16)
  %3 = icmp ult i32 %1, 32, !dbg !18
  br i1 %3, label %4, label %6, !dbg !18

4:                                                ; preds = %2
  %5 = shl i32 %0, %1, !dbg !20
  br label %7, !dbg !21

6:                                                ; preds = %2
  br label %7, !dbg !22

7:                                                ; preds = %6, %4
  %.0 = phi i32 [ %5, %4 ], [ 0, %6 ], !dbg !23
  ret i32 %.0, !dbg !24
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!4, !5, !6, !7, !8}
!llvm.ident = !{!9}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "346_shl_guarded/program.c", directory: "/home/charles/.hermes/cache/scratch/t5/cases", checksumkind: CSK_MD5, checksum: "12134e178acc7e1c2b002272e734658e")
!2 = !{!3}
!3 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!4 = !{i32 7, !"Dwarf Version", i32 5}
!5 = !{i32 2, !"Debug Info Version", i32 3}
!6 = !{i32 1, !"wchar_size", i32 4}
!7 = !{i32 7, !"uwtable", i32 2}
!8 = !{i32 7, !"frame-pointer", i32 2}
!9 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!10 = distinct !DISubprogram(name: "f7", scope: !1, file: !1, line: 1, type: !11, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !14)
!11 = !DISubroutineType(types: !12)
!12 = !{!13, !13, !13}
!13 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!14 = !{}
!15 = !DILocalVariable(name: "a", arg: 1, scope: !10, file: !1, line: 1, type: !13)
!16 = !DILocation(line: 0, scope: !10)
!17 = !DILocalVariable(name: "b", arg: 2, scope: !10, file: !1, line: 1, type: !13)
!18 = !DILocation(line: 1, column: 40, scope: !19)
!19 = distinct !DILexicalBlock(scope: !10, file: !1, line: 1, column: 28)
!20 = !DILocation(line: 1, column: 55, scope: !19)
!21 = !DILocation(line: 1, column: 46, scope: !19)
!22 = !DILocation(line: 1, column: 61, scope: !10)
!23 = !DILocation(line: 1, scope: !10)
!24 = !DILocation(line: 1, column: 71, scope: !10)
