; ModuleID = 'tmp.ll'
source_filename = "program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f(i32 noundef %0) #0 !dbg !8 {
  %2 = alloca [4 x i32], align 16
    #dbg_value(i32 %0, !13, !DIExpression(), !14)
    #dbg_declare(ptr %2, !15, !DIExpression(), !19)
  %3 = sext i32 %0 to i64, !dbg !20
  %4 = getelementptr inbounds [4 x i32], ptr %2, i64 0, i64 %3, !dbg !20
  store i32 0, ptr %4, align 4, !dbg !21
  %5 = sext i32 %0 to i64, !dbg !22
  %6 = getelementptr inbounds [4 x i32], ptr %2, i64 0, i64 %5, !dbg !22
  %7 = load i32, ptr %6, align 4, !dbg !22
  ret i32 %7, !dbg !23
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "program.c", directory: "/home/charles/Probare/conformance-c/cases/460_oob_unguarded", checksumkind: CSK_MD5, checksum: "6f0b9817e56c39f2fe419bb0f6cb3f07")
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
!20 = !DILocation(line: 1, column: 26, scope: !8)
!21 = !DILocation(line: 1, column: 31, scope: !8)
!22 = !DILocation(line: 1, column: 43, scope: !8)
!23 = !DILocation(line: 1, column: 36, scope: !8)
