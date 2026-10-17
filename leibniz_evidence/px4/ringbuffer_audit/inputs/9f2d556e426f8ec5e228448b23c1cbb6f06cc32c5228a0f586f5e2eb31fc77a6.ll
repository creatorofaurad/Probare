; ModuleID = '/home/charles/upstream_targets/px4-autopilot/harnesses/px4_rb_audit_harness.c'
source_filename = "/home/charles/upstream_targets/px4-autopilot/harnesses/px4_rb_audit_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @px4_space_available(i32 noundef %start, i32 noundef %end, i32 noundef %size) #0 !dbg !8 {
entry:
  %retval = alloca i32, align 4
  %start.addr = alloca i32, align 4
  %end.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  store i32 %start, ptr %start.addr, align 4
    #dbg_declare(ptr %start.addr, !18, !DIExpression(), !19)
  store i32 %end, ptr %end.addr, align 4
    #dbg_declare(ptr %end.addr, !20, !DIExpression(), !21)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !22, !DIExpression(), !23)
  %0 = load i32, ptr %start.addr, align 4, !dbg !24
  %1 = load i32, ptr %end.addr, align 4, !dbg !26
  %cmp = icmp ugt i32 %0, %1, !dbg !27
  br i1 %cmp, label %if.then, label %if.else, !dbg !27

if.then:                                          ; preds = %entry
  %2 = load i32, ptr %start.addr, align 4, !dbg !28
  %3 = load i32, ptr %end.addr, align 4, !dbg !30
  %sub = sub i32 %2, %3, !dbg !31
  %sub1 = sub i32 %sub, 1, !dbg !32
  store i32 %sub1, ptr %retval, align 4, !dbg !33
  br label %return, !dbg !33

if.else:                                          ; preds = %entry
  %4 = load i32, ptr %start.addr, align 4, !dbg !34
  %5 = load i32, ptr %end.addr, align 4, !dbg !36
  %sub2 = sub i32 %4, %5, !dbg !37
  %sub3 = sub i32 %sub2, 1, !dbg !38
  %6 = load i32, ptr %size.addr, align 4, !dbg !39
  %add = add i32 %sub3, %6, !dbg !40
  store i32 %add, ptr %retval, align 4, !dbg !41
  br label %return, !dbg !41

return:                                           ; preds = %if.else, %if.then
  %7 = load i32, ptr %retval, align 4, !dbg !42
  ret i32 %7, !dbg !42
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @px4_space_used(i32 noundef %start, i32 noundef %end, i32 noundef %size) #0 !dbg !43 {
entry:
  %retval = alloca i32, align 4
  %start.addr = alloca i32, align 4
  %end.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  store i32 %start, ptr %start.addr, align 4
    #dbg_declare(ptr %start.addr, !44, !DIExpression(), !45)
  store i32 %end, ptr %end.addr, align 4
    #dbg_declare(ptr %end.addr, !46, !DIExpression(), !47)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !48, !DIExpression(), !49)
  %0 = load i32, ptr %start.addr, align 4, !dbg !50
  %1 = load i32, ptr %end.addr, align 4, !dbg !52
  %cmp = icmp ule i32 %0, %1, !dbg !53
  br i1 %cmp, label %if.then, label %if.else, !dbg !53

if.then:                                          ; preds = %entry
  %2 = load i32, ptr %end.addr, align 4, !dbg !54
  %3 = load i32, ptr %start.addr, align 4, !dbg !56
  %sub = sub i32 %2, %3, !dbg !57
  store i32 %sub, ptr %retval, align 4, !dbg !58
  br label %return, !dbg !58

if.else:                                          ; preds = %entry
  %4 = load i32, ptr %end.addr, align 4, !dbg !59
  %5 = load i32, ptr %start.addr, align 4, !dbg !61
  %sub1 = sub i32 %4, %5, !dbg !62
  %6 = load i32, ptr %size.addr, align 4, !dbg !63
  %add = add i32 %sub1, %6, !dbg !64
  store i32 %add, ptr %retval, align 4, !dbg !65
  br label %return, !dbg !65

return:                                           ; preds = %if.else, %if.then
  %7 = load i32, ptr %retval, align 4, !dbg !66
  ret i32 %7, !dbg !66
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @px4_push_advance(i32 noundef %end, i32 noundef %buf_len, i32 noundef %size) #0 !dbg !67 {
entry:
  %end.addr = alloca i32, align 4
  %buf_len.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  %new_end = alloca i32, align 4
  store i32 %end, ptr %end.addr, align 4
    #dbg_declare(ptr %end.addr, !68, !DIExpression(), !69)
  store i32 %buf_len, ptr %buf_len.addr, align 4
    #dbg_declare(ptr %buf_len.addr, !70, !DIExpression(), !71)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !72, !DIExpression(), !73)
    #dbg_declare(ptr %new_end, !74, !DIExpression(), !75)
  %0 = load i32, ptr %end.addr, align 4, !dbg !76
  %1 = load i32, ptr %buf_len.addr, align 4, !dbg !77
  %add = add i32 %0, %1, !dbg !78
  store i32 %add, ptr %new_end, align 4, !dbg !75
  %2 = load i32, ptr %new_end, align 4, !dbg !79
  %3 = load i32, ptr %size.addr, align 4, !dbg !81
  %cmp = icmp uge i32 %2, %3, !dbg !82
  br i1 %cmp, label %if.then, label %if.end, !dbg !82

if.then:                                          ; preds = %entry
  %4 = load i32, ptr %size.addr, align 4, !dbg !83
  %5 = load i32, ptr %new_end, align 4, !dbg !85
  %sub = sub i32 %5, %4, !dbg !85
  store i32 %sub, ptr %new_end, align 4, !dbg !85
  br label %if.end, !dbg !86

if.end:                                           ; preds = %if.then, %entry
  %6 = load i32, ptr %new_end, align 4, !dbg !87
  ret i32 %6, !dbg !88
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @px4_pop_advance(i32 noundef %start, i32 noundef %buf_len, i32 noundef %size) #0 !dbg !89 {
entry:
  %start.addr = alloca i32, align 4
  %buf_len.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  %new_start = alloca i32, align 4
  store i32 %start, ptr %start.addr, align 4
    #dbg_declare(ptr %start.addr, !90, !DIExpression(), !91)
  store i32 %buf_len, ptr %buf_len.addr, align 4
    #dbg_declare(ptr %buf_len.addr, !92, !DIExpression(), !93)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !94, !DIExpression(), !95)
    #dbg_declare(ptr %new_start, !96, !DIExpression(), !97)
  %0 = load i32, ptr %start.addr, align 4, !dbg !98
  %1 = load i32, ptr %buf_len.addr, align 4, !dbg !99
  %add = add i32 %0, %1, !dbg !100
  store i32 %add, ptr %new_start, align 4, !dbg !97
  %2 = load i32, ptr %new_start, align 4, !dbg !101
  %3 = load i32, ptr %size.addr, align 4, !dbg !103
  %cmp = icmp uge i32 %2, %3, !dbg !104
  br i1 %cmp, label %if.then, label %if.end, !dbg !104

if.then:                                          ; preds = %entry
  %4 = load i32, ptr %size.addr, align 4, !dbg !105
  %5 = load i32, ptr %new_start, align 4, !dbg !107
  %sub = sub i32 %5, %4, !dbg !107
  store i32 %sub, ptr %new_start, align 4, !dbg !107
  br label %if.end, !dbg !108

if.end:                                           ; preds = %if.then, %entry
  %6 = load i32, ptr %new_start, align 4, !dbg !109
  ret i32 %6, !dbg !110
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/px4-autopilot/harnesses/px4_rb_audit_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "814e4e26ce309475c1b43592a4763358")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "px4_space_available", scope: !9, file: !9, line: 17, type: !10, scopeLine: 17, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!9 = !DIFile(filename: "upstream_targets/px4-autopilot/harnesses/px4_rb_audit_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "814e4e26ce309475c1b43592a4763358")
!10 = !DISubroutineType(types: !11)
!11 = !{!12, !12, !12, !12}
!12 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !13, line: 26, baseType: !14)
!13 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!14 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !15, line: 42, baseType: !16)
!15 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!16 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!17 = !{}
!18 = !DILocalVariable(name: "start", arg: 1, scope: !8, file: !9, line: 17, type: !12)
!19 = !DILocation(line: 17, column: 39, scope: !8)
!20 = !DILocalVariable(name: "end", arg: 2, scope: !8, file: !9, line: 17, type: !12)
!21 = !DILocation(line: 17, column: 55, scope: !8)
!22 = !DILocalVariable(name: "size", arg: 3, scope: !8, file: !9, line: 17, type: !12)
!23 = !DILocation(line: 17, column: 69, scope: !8)
!24 = !DILocation(line: 18, column: 9, scope: !25)
!25 = distinct !DILexicalBlock(scope: !8, file: !9, line: 18, column: 9)
!26 = !DILocation(line: 18, column: 17, scope: !25)
!27 = !DILocation(line: 18, column: 15, scope: !25)
!28 = !DILocation(line: 19, column: 16, scope: !29)
!29 = distinct !DILexicalBlock(scope: !25, file: !9, line: 18, column: 22)
!30 = !DILocation(line: 19, column: 24, scope: !29)
!31 = !DILocation(line: 19, column: 22, scope: !29)
!32 = !DILocation(line: 19, column: 28, scope: !29)
!33 = !DILocation(line: 19, column: 9, scope: !29)
!34 = !DILocation(line: 21, column: 16, scope: !35)
!35 = distinct !DILexicalBlock(scope: !25, file: !9, line: 20, column: 12)
!36 = !DILocation(line: 21, column: 24, scope: !35)
!37 = !DILocation(line: 21, column: 22, scope: !35)
!38 = !DILocation(line: 21, column: 28, scope: !35)
!39 = !DILocation(line: 21, column: 35, scope: !35)
!40 = !DILocation(line: 21, column: 33, scope: !35)
!41 = !DILocation(line: 21, column: 9, scope: !35)
!42 = !DILocation(line: 23, column: 1, scope: !8)
!43 = distinct !DISubprogram(name: "px4_space_used", scope: !9, file: !9, line: 29, type: !10, scopeLine: 29, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!44 = !DILocalVariable(name: "start", arg: 1, scope: !43, file: !9, line: 29, type: !12)
!45 = !DILocation(line: 29, column: 34, scope: !43)
!46 = !DILocalVariable(name: "end", arg: 2, scope: !43, file: !9, line: 29, type: !12)
!47 = !DILocation(line: 29, column: 50, scope: !43)
!48 = !DILocalVariable(name: "size", arg: 3, scope: !43, file: !9, line: 29, type: !12)
!49 = !DILocation(line: 29, column: 64, scope: !43)
!50 = !DILocation(line: 30, column: 9, scope: !51)
!51 = distinct !DILexicalBlock(scope: !43, file: !9, line: 30, column: 9)
!52 = !DILocation(line: 30, column: 18, scope: !51)
!53 = !DILocation(line: 30, column: 15, scope: !51)
!54 = !DILocation(line: 31, column: 16, scope: !55)
!55 = distinct !DILexicalBlock(scope: !51, file: !9, line: 30, column: 23)
!56 = !DILocation(line: 31, column: 22, scope: !55)
!57 = !DILocation(line: 31, column: 20, scope: !55)
!58 = !DILocation(line: 31, column: 9, scope: !55)
!59 = !DILocation(line: 33, column: 16, scope: !60)
!60 = distinct !DILexicalBlock(scope: !51, file: !9, line: 32, column: 12)
!61 = !DILocation(line: 33, column: 22, scope: !60)
!62 = !DILocation(line: 33, column: 20, scope: !60)
!63 = !DILocation(line: 33, column: 30, scope: !60)
!64 = !DILocation(line: 33, column: 28, scope: !60)
!65 = !DILocation(line: 33, column: 9, scope: !60)
!66 = !DILocation(line: 35, column: 1, scope: !43)
!67 = distinct !DISubprogram(name: "px4_push_advance", scope: !9, file: !9, line: 39, type: !10, scopeLine: 39, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!68 = !DILocalVariable(name: "end", arg: 1, scope: !67, file: !9, line: 39, type: !12)
!69 = !DILocation(line: 39, column: 36, scope: !67)
!70 = !DILocalVariable(name: "buf_len", arg: 2, scope: !67, file: !9, line: 39, type: !12)
!71 = !DILocation(line: 39, column: 50, scope: !67)
!72 = !DILocalVariable(name: "size", arg: 3, scope: !67, file: !9, line: 39, type: !12)
!73 = !DILocation(line: 39, column: 68, scope: !67)
!74 = !DILocalVariable(name: "new_end", scope: !67, file: !9, line: 40, type: !12)
!75 = !DILocation(line: 40, column: 14, scope: !67)
!76 = !DILocation(line: 40, column: 24, scope: !67)
!77 = !DILocation(line: 40, column: 30, scope: !67)
!78 = !DILocation(line: 40, column: 28, scope: !67)
!79 = !DILocation(line: 41, column: 9, scope: !80)
!80 = distinct !DILexicalBlock(scope: !67, file: !9, line: 41, column: 9)
!81 = !DILocation(line: 41, column: 20, scope: !80)
!82 = !DILocation(line: 41, column: 17, scope: !80)
!83 = !DILocation(line: 42, column: 20, scope: !84)
!84 = distinct !DILexicalBlock(scope: !80, file: !9, line: 41, column: 26)
!85 = !DILocation(line: 42, column: 17, scope: !84)
!86 = !DILocation(line: 43, column: 5, scope: !84)
!87 = !DILocation(line: 44, column: 12, scope: !67)
!88 = !DILocation(line: 44, column: 5, scope: !67)
!89 = distinct !DISubprogram(name: "px4_pop_advance", scope: !9, file: !9, line: 49, type: !10, scopeLine: 49, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!90 = !DILocalVariable(name: "start", arg: 1, scope: !89, file: !9, line: 49, type: !12)
!91 = !DILocation(line: 49, column: 35, scope: !89)
!92 = !DILocalVariable(name: "buf_len", arg: 2, scope: !89, file: !9, line: 49, type: !12)
!93 = !DILocation(line: 49, column: 51, scope: !89)
!94 = !DILocalVariable(name: "size", arg: 3, scope: !89, file: !9, line: 49, type: !12)
!95 = !DILocation(line: 49, column: 69, scope: !89)
!96 = !DILocalVariable(name: "new_start", scope: !89, file: !9, line: 50, type: !12)
!97 = !DILocation(line: 50, column: 14, scope: !89)
!98 = !DILocation(line: 50, column: 26, scope: !89)
!99 = !DILocation(line: 50, column: 34, scope: !89)
!100 = !DILocation(line: 50, column: 32, scope: !89)
!101 = !DILocation(line: 51, column: 9, scope: !102)
!102 = distinct !DILexicalBlock(scope: !89, file: !9, line: 51, column: 9)
!103 = !DILocation(line: 51, column: 22, scope: !102)
!104 = !DILocation(line: 51, column: 19, scope: !102)
!105 = !DILocation(line: 52, column: 22, scope: !106)
!106 = distinct !DILexicalBlock(scope: !102, file: !9, line: 51, column: 28)
!107 = !DILocation(line: 52, column: 19, scope: !106)
!108 = !DILocation(line: 53, column: 5, scope: !106)
!109 = !DILocation(line: 54, column: 12, scope: !89)
!110 = !DILocation(line: 54, column: 5, scope: !89)
