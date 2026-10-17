; ModuleID = '/home/charles/upstream_targets/freertos-kernel/harnesses/freertos_sb_audit_harness.c'
source_filename = "/home/charles/upstream_targets/freertos-kernel/harnesses/freertos_sb_audit_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @freertos_prvBytesInBuffer(i32 noundef %xLength, i32 noundef %xHead, i32 noundef %xTail) #0 !dbg !8 {
entry:
  %xLength.addr = alloca i32, align 4
  %xHead.addr = alloca i32, align 4
  %xTail.addr = alloca i32, align 4
  %xCount = alloca i32, align 4
  store i32 %xLength, ptr %xLength.addr, align 4
    #dbg_declare(ptr %xLength.addr, !18, !DIExpression(), !19)
  store i32 %xHead, ptr %xHead.addr, align 4
    #dbg_declare(ptr %xHead.addr, !20, !DIExpression(), !21)
  store i32 %xTail, ptr %xTail.addr, align 4
    #dbg_declare(ptr %xTail.addr, !22, !DIExpression(), !23)
    #dbg_declare(ptr %xCount, !24, !DIExpression(), !25)
  %0 = load i32, ptr %xLength.addr, align 4, !dbg !26
  %1 = load i32, ptr %xHead.addr, align 4, !dbg !27
  %add = add i32 %0, %1, !dbg !28
  %2 = load i32, ptr %xTail.addr, align 4, !dbg !29
  %sub = sub i32 %add, %2, !dbg !30
  store i32 %sub, ptr %xCount, align 4, !dbg !25
  %3 = load i32, ptr %xCount, align 4, !dbg !31
  %4 = load i32, ptr %xLength.addr, align 4, !dbg !32
  %cmp = icmp uge i32 %3, %4, !dbg !33
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !34

cond.true:                                        ; preds = %entry
  %5 = load i32, ptr %xCount, align 4, !dbg !35
  %6 = load i32, ptr %xLength.addr, align 4, !dbg !36
  %sub1 = sub i32 %5, %6, !dbg !37
  br label %cond.end, !dbg !34

cond.false:                                       ; preds = %entry
  %7 = load i32, ptr %xCount, align 4, !dbg !38
  br label %cond.end, !dbg !34

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub1, %cond.true ], [ %7, %cond.false ], !dbg !34
  ret i32 %cond, !dbg !39
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @freertos_xStreamBufferSpacesAvailable(i32 noundef %xLength, i32 noundef %xHead, i32 noundef %xTail) #0 !dbg !40 {
entry:
  %xLength.addr = alloca i32, align 4
  %xHead.addr = alloca i32, align 4
  %xTail.addr = alloca i32, align 4
  %xSpace = alloca i32, align 4
  store i32 %xLength, ptr %xLength.addr, align 4
    #dbg_declare(ptr %xLength.addr, !41, !DIExpression(), !42)
  store i32 %xHead, ptr %xHead.addr, align 4
    #dbg_declare(ptr %xHead.addr, !43, !DIExpression(), !44)
  store i32 %xTail, ptr %xTail.addr, align 4
    #dbg_declare(ptr %xTail.addr, !45, !DIExpression(), !46)
    #dbg_declare(ptr %xSpace, !47, !DIExpression(), !48)
  %0 = load i32, ptr %xLength.addr, align 4, !dbg !49
  %1 = load i32, ptr %xTail.addr, align 4, !dbg !50
  %add = add i32 %0, %1, !dbg !51
  %2 = load i32, ptr %xHead.addr, align 4, !dbg !52
  %sub = sub i32 %add, %2, !dbg !53
  %sub1 = sub i32 %sub, 1, !dbg !54
  store i32 %sub1, ptr %xSpace, align 4, !dbg !48
  %3 = load i32, ptr %xSpace, align 4, !dbg !55
  %4 = load i32, ptr %xLength.addr, align 4, !dbg !56
  %cmp = icmp uge i32 %3, %4, !dbg !57
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !58

cond.true:                                        ; preds = %entry
  %5 = load i32, ptr %xSpace, align 4, !dbg !59
  %6 = load i32, ptr %xLength.addr, align 4, !dbg !60
  %sub2 = sub i32 %5, %6, !dbg !61
  br label %cond.end, !dbg !58

cond.false:                                       ; preds = %entry
  %7 = load i32, ptr %xSpace, align 4, !dbg !62
  br label %cond.end, !dbg !58

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub2, %cond.true ], [ %7, %cond.false ], !dbg !58
  ret i32 %cond, !dbg !63
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @freertos_prvWriteHeadAdvance(i32 noundef %xLength, i32 noundef %xHead, i32 noundef %xCount) #0 !dbg !64 {
entry:
  %xLength.addr = alloca i32, align 4
  %xHead.addr = alloca i32, align 4
  %xCount.addr = alloca i32, align 4
  %newHead = alloca i32, align 4
  store i32 %xLength, ptr %xLength.addr, align 4
    #dbg_declare(ptr %xLength.addr, !65, !DIExpression(), !66)
  store i32 %xHead, ptr %xHead.addr, align 4
    #dbg_declare(ptr %xHead.addr, !67, !DIExpression(), !68)
  store i32 %xCount, ptr %xCount.addr, align 4
    #dbg_declare(ptr %xCount.addr, !69, !DIExpression(), !70)
    #dbg_declare(ptr %newHead, !71, !DIExpression(), !72)
  %0 = load i32, ptr %xHead.addr, align 4, !dbg !73
  %1 = load i32, ptr %xCount.addr, align 4, !dbg !74
  %add = add i32 %0, %1, !dbg !75
  store i32 %add, ptr %newHead, align 4, !dbg !72
  %2 = load i32, ptr %newHead, align 4, !dbg !76
  %3 = load i32, ptr %xLength.addr, align 4, !dbg !77
  %cmp = icmp uge i32 %2, %3, !dbg !78
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !79

cond.true:                                        ; preds = %entry
  %4 = load i32, ptr %newHead, align 4, !dbg !80
  %5 = load i32, ptr %xLength.addr, align 4, !dbg !81
  %sub = sub i32 %4, %5, !dbg !82
  br label %cond.end, !dbg !79

cond.false:                                       ; preds = %entry
  %6 = load i32, ptr %newHead, align 4, !dbg !83
  br label %cond.end, !dbg !79

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %6, %cond.false ], !dbg !79
  ret i32 %cond, !dbg !84
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @freertos_prvReadTailAdvance(i32 noundef %xLength, i32 noundef %xTail, i32 noundef %xCount) #0 !dbg !85 {
entry:
  %xLength.addr = alloca i32, align 4
  %xTail.addr = alloca i32, align 4
  %xCount.addr = alloca i32, align 4
  %newTail = alloca i32, align 4
  store i32 %xLength, ptr %xLength.addr, align 4
    #dbg_declare(ptr %xLength.addr, !86, !DIExpression(), !87)
  store i32 %xTail, ptr %xTail.addr, align 4
    #dbg_declare(ptr %xTail.addr, !88, !DIExpression(), !89)
  store i32 %xCount, ptr %xCount.addr, align 4
    #dbg_declare(ptr %xCount.addr, !90, !DIExpression(), !91)
    #dbg_declare(ptr %newTail, !92, !DIExpression(), !93)
  %0 = load i32, ptr %xTail.addr, align 4, !dbg !94
  %1 = load i32, ptr %xCount.addr, align 4, !dbg !95
  %add = add i32 %0, %1, !dbg !96
  store i32 %add, ptr %newTail, align 4, !dbg !93
  %2 = load i32, ptr %newTail, align 4, !dbg !97
  %3 = load i32, ptr %xLength.addr, align 4, !dbg !98
  %cmp = icmp uge i32 %2, %3, !dbg !99
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !100

cond.true:                                        ; preds = %entry
  %4 = load i32, ptr %newTail, align 4, !dbg !101
  %5 = load i32, ptr %xLength.addr, align 4, !dbg !102
  %sub = sub i32 %4, %5, !dbg !103
  br label %cond.end, !dbg !100

cond.false:                                       ; preds = %entry
  %6 = load i32, ptr %newTail, align 4, !dbg !104
  br label %cond.end, !dbg !100

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %6, %cond.false ], !dbg !100
  ret i32 %cond, !dbg !105
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/freertos-kernel/harnesses/freertos_sb_audit_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "2cd4a4651e8756c4b345a90f76d5e096")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "freertos_prvBytesInBuffer", scope: !9, file: !9, line: 14, type: !10, scopeLine: 14, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!9 = !DIFile(filename: "upstream_targets/freertos-kernel/harnesses/freertos_sb_audit_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "2cd4a4651e8756c4b345a90f76d5e096")
!10 = !DISubroutineType(types: !11)
!11 = !{!12, !12, !12, !12}
!12 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !13, line: 26, baseType: !14)
!13 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!14 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !15, line: 42, baseType: !16)
!15 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!16 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!17 = !{}
!18 = !DILocalVariable(name: "xLength", arg: 1, scope: !8, file: !9, line: 14, type: !12)
!19 = !DILocation(line: 14, column: 45, scope: !8)
!20 = !DILocalVariable(name: "xHead", arg: 2, scope: !8, file: !9, line: 14, type: !12)
!21 = !DILocation(line: 14, column: 63, scope: !8)
!22 = !DILocalVariable(name: "xTail", arg: 3, scope: !8, file: !9, line: 14, type: !12)
!23 = !DILocation(line: 14, column: 79, scope: !8)
!24 = !DILocalVariable(name: "xCount", scope: !8, file: !9, line: 15, type: !12)
!25 = !DILocation(line: 15, column: 14, scope: !8)
!26 = !DILocation(line: 15, column: 23, scope: !8)
!27 = !DILocation(line: 15, column: 33, scope: !8)
!28 = !DILocation(line: 15, column: 31, scope: !8)
!29 = !DILocation(line: 15, column: 41, scope: !8)
!30 = !DILocation(line: 15, column: 39, scope: !8)
!31 = !DILocation(line: 16, column: 13, scope: !8)
!32 = !DILocation(line: 16, column: 23, scope: !8)
!33 = !DILocation(line: 16, column: 20, scope: !8)
!34 = !DILocation(line: 16, column: 12, scope: !8)
!35 = !DILocation(line: 16, column: 35, scope: !8)
!36 = !DILocation(line: 16, column: 44, scope: !8)
!37 = !DILocation(line: 16, column: 42, scope: !8)
!38 = !DILocation(line: 16, column: 55, scope: !8)
!39 = !DILocation(line: 16, column: 5, scope: !8)
!40 = distinct !DISubprogram(name: "freertos_xStreamBufferSpacesAvailable", scope: !9, file: !9, line: 20, type: !10, scopeLine: 20, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!41 = !DILocalVariable(name: "xLength", arg: 1, scope: !40, file: !9, line: 20, type: !12)
!42 = !DILocation(line: 20, column: 57, scope: !40)
!43 = !DILocalVariable(name: "xHead", arg: 2, scope: !40, file: !9, line: 20, type: !12)
!44 = !DILocation(line: 20, column: 75, scope: !40)
!45 = !DILocalVariable(name: "xTail", arg: 3, scope: !40, file: !9, line: 20, type: !12)
!46 = !DILocation(line: 20, column: 91, scope: !40)
!47 = !DILocalVariable(name: "xSpace", scope: !40, file: !9, line: 21, type: !12)
!48 = !DILocation(line: 21, column: 14, scope: !40)
!49 = !DILocation(line: 21, column: 23, scope: !40)
!50 = !DILocation(line: 21, column: 33, scope: !40)
!51 = !DILocation(line: 21, column: 31, scope: !40)
!52 = !DILocation(line: 21, column: 41, scope: !40)
!53 = !DILocation(line: 21, column: 39, scope: !40)
!54 = !DILocation(line: 21, column: 47, scope: !40)
!55 = !DILocation(line: 22, column: 13, scope: !40)
!56 = !DILocation(line: 22, column: 23, scope: !40)
!57 = !DILocation(line: 22, column: 20, scope: !40)
!58 = !DILocation(line: 22, column: 12, scope: !40)
!59 = !DILocation(line: 22, column: 35, scope: !40)
!60 = !DILocation(line: 22, column: 44, scope: !40)
!61 = !DILocation(line: 22, column: 42, scope: !40)
!62 = !DILocation(line: 22, column: 55, scope: !40)
!63 = !DILocation(line: 22, column: 5, scope: !40)
!64 = distinct !DISubprogram(name: "freertos_prvWriteHeadAdvance", scope: !9, file: !9, line: 26, type: !10, scopeLine: 26, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!65 = !DILocalVariable(name: "xLength", arg: 1, scope: !64, file: !9, line: 26, type: !12)
!66 = !DILocation(line: 26, column: 48, scope: !64)
!67 = !DILocalVariable(name: "xHead", arg: 2, scope: !64, file: !9, line: 26, type: !12)
!68 = !DILocation(line: 26, column: 66, scope: !64)
!69 = !DILocalVariable(name: "xCount", arg: 3, scope: !64, file: !9, line: 26, type: !12)
!70 = !DILocation(line: 26, column: 82, scope: !64)
!71 = !DILocalVariable(name: "newHead", scope: !64, file: !9, line: 27, type: !12)
!72 = !DILocation(line: 27, column: 14, scope: !64)
!73 = !DILocation(line: 27, column: 24, scope: !64)
!74 = !DILocation(line: 27, column: 32, scope: !64)
!75 = !DILocation(line: 27, column: 30, scope: !64)
!76 = !DILocation(line: 28, column: 13, scope: !64)
!77 = !DILocation(line: 28, column: 24, scope: !64)
!78 = !DILocation(line: 28, column: 21, scope: !64)
!79 = !DILocation(line: 28, column: 12, scope: !64)
!80 = !DILocation(line: 28, column: 36, scope: !64)
!81 = !DILocation(line: 28, column: 46, scope: !64)
!82 = !DILocation(line: 28, column: 44, scope: !64)
!83 = !DILocation(line: 28, column: 57, scope: !64)
!84 = !DILocation(line: 28, column: 5, scope: !64)
!85 = distinct !DISubprogram(name: "freertos_prvReadTailAdvance", scope: !9, file: !9, line: 32, type: !10, scopeLine: 32, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!86 = !DILocalVariable(name: "xLength", arg: 1, scope: !85, file: !9, line: 32, type: !12)
!87 = !DILocation(line: 32, column: 47, scope: !85)
!88 = !DILocalVariable(name: "xTail", arg: 2, scope: !85, file: !9, line: 32, type: !12)
!89 = !DILocation(line: 32, column: 65, scope: !85)
!90 = !DILocalVariable(name: "xCount", arg: 3, scope: !85, file: !9, line: 32, type: !12)
!91 = !DILocation(line: 32, column: 81, scope: !85)
!92 = !DILocalVariable(name: "newTail", scope: !85, file: !9, line: 33, type: !12)
!93 = !DILocation(line: 33, column: 14, scope: !85)
!94 = !DILocation(line: 33, column: 24, scope: !85)
!95 = !DILocation(line: 33, column: 32, scope: !85)
!96 = !DILocation(line: 33, column: 30, scope: !85)
!97 = !DILocation(line: 34, column: 13, scope: !85)
!98 = !DILocation(line: 34, column: 24, scope: !85)
!99 = !DILocation(line: 34, column: 21, scope: !85)
!100 = !DILocation(line: 34, column: 12, scope: !85)
!101 = !DILocation(line: 34, column: 36, scope: !85)
!102 = !DILocation(line: 34, column: 46, scope: !85)
!103 = !DILocation(line: 34, column: 44, scope: !85)
!104 = !DILocation(line: 34, column: 57, scope: !85)
!105 = !DILocation(line: 34, column: 5, scope: !85)
