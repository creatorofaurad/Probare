; ModuleID = 'tmp.ll'
source_filename = "program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f() #0 !dbg !8 {
  %1 = alloca [4 x i32], align 16
    #dbg_declare(ptr %1, !13, !DIExpression(), !17)
  %2 = getelementptr inbounds [4 x i32], ptr %1, i64 0, i64 0, !dbg !18
  store i32 0, ptr %2, align 16, !dbg !19
  %3 = getelementptr inbounds [4 x i32], ptr %1, i64 0, i64 1, !dbg !20
  store i32 1, ptr %3, align 4, !dbg !21
  %4 = getelementptr inbounds [4 x i32], ptr %1, i64 0, i64 2, !dbg !22
  store i32 2, ptr %4, align 8, !dbg !23
  %5 = getelementptr inbounds [4 x i32], ptr %1, i64 0, i64 3, !dbg !24
  store i32 3, ptr %5, align 4, !dbg !25
  %6 = getelementptr inbounds [4 x i32], ptr %1, i64 0, i64 3, !dbg !26
  %7 = load i32, ptr %6, align 4, !dbg !26
  ret i32 %7, !dbg !27
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "program.c", directory: "/home/charles/Probare/conformance-c/cases/463_write_then_read", checksumkind: CSK_MD5, checksum: "edbc7f91144135d63f1fdefc76efb791")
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
!13 = !DILocalVariable(name: "a", scope: !8, file: !1, line: 1, type: !14)
!14 = !DICompositeType(tag: DW_TAG_array_type, baseType: !11, size: 128, elements: !15)
!15 = !{!16}
!16 = !DISubrange(count: 4)
!17 = !DILocation(line: 1, column: 19, scope: !8)
!18 = !DILocation(line: 1, column: 25, scope: !8)
!19 = !DILocation(line: 1, column: 29, scope: !8)
!20 = !DILocation(line: 1, column: 33, scope: !8)
!21 = !DILocation(line: 1, column: 37, scope: !8)
!22 = !DILocation(line: 1, column: 41, scope: !8)
!23 = !DILocation(line: 1, column: 45, scope: !8)
!24 = !DILocation(line: 1, column: 49, scope: !8)
!25 = !DILocation(line: 1, column: 53, scope: !8)
!26 = !DILocation(line: 1, column: 64, scope: !8)
!27 = !DILocation(line: 1, column: 57, scope: !8)
