; ModuleID = 'tmp.ll'
source_filename = "program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f(i32 noundef %0) #0 !dbg !8 {
  %2 = alloca [4 x i32], align 16
    #dbg_value(i32 %0, !13, !DIExpression(), !14)
    #dbg_declare(ptr %2, !15, !DIExpression(), !19)
  %3 = icmp sge i32 %0, 0, !dbg !20
  br i1 %3, label %4, label %9, !dbg !22

4:                                                ; preds = %1
  %5 = icmp slt i32 %0, 4, !dbg !23
  br i1 %5, label %6, label %9, !dbg !22

6:                                                ; preds = %4
  %7 = sext i32 %0 to i64, !dbg !24
  %8 = getelementptr inbounds [4 x i32], ptr %2, i64 0, i64 %7, !dbg !24
  store i32 0, ptr %8, align 4, !dbg !25
  br label %9, !dbg !24

9:                                                ; preds = %6, %4, %1
  ret i32 0, !dbg !26
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "program.c", directory: "/home/charles/Probare/conformance-c/cases/461_oob_guarded", checksumkind: CSK_MD5, checksum: "e203e83e6f2a520fd0557367c5b52f16")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f", scope: !1, file: !1, line: 1, type: !9, scopeLine: 1, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11, !11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "i", arg: 1, scope: !8, file: !1, line: 1, type: !11)
!14 = !DILocation(line: 0, scope: !8)
!15 = !DILocalVariable(name: "a", scope: !8, file: !1, line: 1, type: !16)
!16 = !DICompositeType(tag: DW_TAG_array_type, baseType: !11, size: 128, elements: !17)
!17 = !{!18}
!18 = !DISubrange(count: 4)
!19 = !DILocation(line: 1, column: 20, scope: !8)
!20 = !DILocation(line: 1, column: 32, scope: !21)
!21 = distinct !DILexicalBlock(scope: !8, file: !1, line: 1, column: 30)
!22 = !DILocation(line: 1, column: 37, scope: !21)
!23 = !DILocation(line: 1, column: 42, scope: !21)
!24 = !DILocation(line: 1, column: 47, scope: !21)
!25 = !DILocation(line: 1, column: 52, scope: !21)
!26 = !DILocation(line: 1, column: 57, scope: !8)
