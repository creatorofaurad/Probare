; ModuleID = 'tmp.ll'
source_filename = "program.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

%struct.S = type { i8, i32 }

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @f() #0 !dbg !8 {
  %1 = alloca %struct.S, align 4
    #dbg_declare(ptr %1, !13, !DIExpression(), !20)
  %2 = getelementptr inbounds nuw %struct.S, ptr %1, i32 0, i32 1, !dbg !21
  store i32 7, ptr %2, align 4, !dbg !22
  %3 = getelementptr inbounds nuw %struct.S, ptr %1, i32 0, i32 0, !dbg !23
  store i8 1, ptr %3, align 4, !dbg !24
  %4 = getelementptr inbounds nuw %struct.S, ptr %1, i32 0, i32 1, !dbg !25
  %5 = load i32, ptr %4, align 4, !dbg !25
  ret i32 %5, !dbg !26
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "program.c", directory: "/home/charles/Probare/conformance-c/cases/464_struct", checksumkind: CSK_MD5, checksum: "9afe6f8921a33f1b315f45d099c978c5")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "f", scope: !1, file: !1, line: 2, type: !9, scopeLine: 2, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !12)
!9 = !DISubroutineType(types: !10)
!10 = !{!11}
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !{}
!13 = !DILocalVariable(name: "s", scope: !8, file: !1, line: 2, type: !14)
!14 = distinct !DICompositeType(tag: DW_TAG_structure_type, name: "S", file: !1, line: 1, size: 64, elements: !15)
!15 = !{!16, !18}
!16 = !DIDerivedType(tag: DW_TAG_member, name: "a", scope: !14, file: !1, line: 1, baseType: !17, size: 8)
!17 = !DIBasicType(name: "unsigned char", size: 8, encoding: DW_ATE_unsigned_char)
!18 = !DIDerivedType(tag: DW_TAG_member, name: "b", scope: !14, file: !1, line: 1, baseType: !19, size: 32, offset: 32)
!19 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!20 = !DILocation(line: 2, column: 24, scope: !8)
!21 = !DILocation(line: 2, column: 29, scope: !8)
!22 = !DILocation(line: 2, column: 31, scope: !8)
!23 = !DILocation(line: 2, column: 38, scope: !8)
!24 = !DILocation(line: 2, column: 40, scope: !8)
!25 = !DILocation(line: 2, column: 54, scope: !8)
!26 = !DILocation(line: 2, column: 45, scope: !8)
