; ModuleID = '/home/charles/upstream_targets/linux/include/linux/circ_buf_harness.c'
source_filename = "/home/charles/upstream_targets/linux/include/linux/circ_buf_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @harness_circ_cnt(i32 noundef %head, i32 noundef %tail, i32 noundef %size) #0 !dbg !8 {
entry:
  %head.addr = alloca i32, align 4
  %tail.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  store i32 %head, ptr %head.addr, align 4
    #dbg_declare(ptr %head.addr, !18, !DIExpression(), !19)
  store i32 %tail, ptr %tail.addr, align 4
    #dbg_declare(ptr %tail.addr, !20, !DIExpression(), !21)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !22, !DIExpression(), !23)
  %0 = load i32, ptr %head.addr, align 4, !dbg !24
  %1 = load i32, ptr %tail.addr, align 4, !dbg !25
  %sub = sub nsw i32 %0, %1, !dbg !26
  %2 = load i32, ptr %size.addr, align 4, !dbg !27
  %sub1 = sub nsw i32 %2, 1, !dbg !26
  %and = and i32 %sub, %sub1, !dbg !26
  ret i32 %and, !dbg !28
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @harness_circ_space(i32 noundef %head, i32 noundef %tail, i32 noundef %size) #0 !dbg !29 {
entry:
  %head.addr = alloca i32, align 4
  %tail.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  store i32 %head, ptr %head.addr, align 4
    #dbg_declare(ptr %head.addr, !30, !DIExpression(), !31)
  store i32 %tail, ptr %tail.addr, align 4
    #dbg_declare(ptr %tail.addr, !32, !DIExpression(), !33)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !34, !DIExpression(), !35)
  %0 = load i32, ptr %tail.addr, align 4, !dbg !36
  %1 = load i32, ptr %head.addr, align 4, !dbg !37
  %add = add nsw i32 %1, 1, !dbg !38
  %sub = sub nsw i32 %0, %add, !dbg !38
  %2 = load i32, ptr %size.addr, align 4, !dbg !39
  %sub1 = sub nsw i32 %2, 1, !dbg !38
  %and = and i32 %sub, %sub1, !dbg !38
  ret i32 %and, !dbg !40
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @harness_circ_cnt_to_end(i32 noundef %head, i32 noundef %tail, i32 noundef %size) #0 !dbg !41 {
entry:
  %head.addr = alloca i32, align 4
  %tail.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  %end = alloca i32, align 4
  %n = alloca i32, align 4
  %tmp = alloca i32, align 4
  store i32 %head, ptr %head.addr, align 4
    #dbg_declare(ptr %head.addr, !42, !DIExpression(), !43)
  store i32 %tail, ptr %tail.addr, align 4
    #dbg_declare(ptr %tail.addr, !44, !DIExpression(), !45)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !46, !DIExpression(), !47)
    #dbg_declare(ptr %end, !48, !DIExpression(), !50)
  %0 = load i32, ptr %size.addr, align 4, !dbg !51
  %1 = load i32, ptr %tail.addr, align 4, !dbg !52
  %sub = sub nsw i32 %0, %1, !dbg !50
  store i32 %sub, ptr %end, align 4, !dbg !50
    #dbg_declare(ptr %n, !53, !DIExpression(), !50)
  %2 = load i32, ptr %head.addr, align 4, !dbg !54
  %3 = load i32, ptr %end, align 4, !dbg !50
  %add = add nsw i32 %2, %3, !dbg !50
  %4 = load i32, ptr %size.addr, align 4, !dbg !51
  %sub1 = sub nsw i32 %4, 1, !dbg !50
  %and = and i32 %add, %sub1, !dbg !50
  store i32 %and, ptr %n, align 4, !dbg !50
  %5 = load i32, ptr %n, align 4, !dbg !50
  %6 = load i32, ptr %end, align 4, !dbg !50
  %cmp = icmp slt i32 %5, %6, !dbg !50
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !50

cond.true:                                        ; preds = %entry
  %7 = load i32, ptr %n, align 4, !dbg !50
  br label %cond.end, !dbg !50

cond.false:                                       ; preds = %entry
  %8 = load i32, ptr %end, align 4, !dbg !50
  br label %cond.end, !dbg !50

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %7, %cond.true ], [ %8, %cond.false ], !dbg !50
  store i32 %cond, ptr %tmp, align 4, !dbg !50
  %9 = load i32, ptr %tmp, align 4, !dbg !50
  ret i32 %9, !dbg !55
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @harness_circ_space_to_end(i32 noundef %head, i32 noundef %tail, i32 noundef %size) #0 !dbg !56 {
entry:
  %head.addr = alloca i32, align 4
  %tail.addr = alloca i32, align 4
  %size.addr = alloca i32, align 4
  %end = alloca i32, align 4
  %n = alloca i32, align 4
  %tmp = alloca i32, align 4
  store i32 %head, ptr %head.addr, align 4
    #dbg_declare(ptr %head.addr, !57, !DIExpression(), !58)
  store i32 %tail, ptr %tail.addr, align 4
    #dbg_declare(ptr %tail.addr, !59, !DIExpression(), !60)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !61, !DIExpression(), !62)
    #dbg_declare(ptr %end, !63, !DIExpression(), !65)
  %0 = load i32, ptr %size.addr, align 4, !dbg !66
  %sub = sub nsw i32 %0, 1, !dbg !65
  %1 = load i32, ptr %head.addr, align 4, !dbg !67
  %sub1 = sub nsw i32 %sub, %1, !dbg !65
  store i32 %sub1, ptr %end, align 4, !dbg !65
    #dbg_declare(ptr %n, !68, !DIExpression(), !65)
  %2 = load i32, ptr %end, align 4, !dbg !65
  %3 = load i32, ptr %tail.addr, align 4, !dbg !69
  %add = add nsw i32 %2, %3, !dbg !65
  %4 = load i32, ptr %size.addr, align 4, !dbg !66
  %sub2 = sub nsw i32 %4, 1, !dbg !65
  %and = and i32 %add, %sub2, !dbg !65
  store i32 %and, ptr %n, align 4, !dbg !65
  %5 = load i32, ptr %n, align 4, !dbg !65
  %6 = load i32, ptr %end, align 4, !dbg !65
  %cmp = icmp sle i32 %5, %6, !dbg !65
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !65

cond.true:                                        ; preds = %entry
  %7 = load i32, ptr %n, align 4, !dbg !65
  br label %cond.end, !dbg !65

cond.false:                                       ; preds = %entry
  %8 = load i32, ptr %end, align 4, !dbg !65
  %add3 = add nsw i32 %8, 1, !dbg !65
  br label %cond.end, !dbg !65

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %7, %cond.true ], [ %add3, %cond.false ], !dbg !65
  store i32 %cond, ptr %tmp, align 4, !dbg !65
  %9 = load i32, ptr %tmp, align 4, !dbg !65
  ret i32 %9, !dbg !70
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/linux/include/linux/circ_buf_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "5ac64bcdda581218829c8885ccfbd634")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "harness_circ_cnt", scope: !9, file: !9, line: 17, type: !10, scopeLine: 17, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!9 = !DIFile(filename: "upstream_targets/linux/include/linux/circ_buf_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "5ac64bcdda581218829c8885ccfbd634")
!10 = !DISubroutineType(types: !11)
!11 = !{!12, !12, !12, !12}
!12 = !DIDerivedType(tag: DW_TAG_typedef, name: "int32_t", file: !13, line: 26, baseType: !14)
!13 = !DIFile(filename: "/usr/include/bits/stdint-intn.h", directory: "", checksumkind: CSK_MD5, checksum: "10d5fe006d042c979d10252beb26dc83")
!14 = !DIDerivedType(tag: DW_TAG_typedef, name: "__int32_t", file: !15, line: 41, baseType: !16)
!15 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!16 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!17 = !{}
!18 = !DILocalVariable(name: "head", arg: 1, scope: !8, file: !9, line: 17, type: !12)
!19 = !DILocation(line: 17, column: 34, scope: !8)
!20 = !DILocalVariable(name: "tail", arg: 2, scope: !8, file: !9, line: 17, type: !12)
!21 = !DILocation(line: 17, column: 48, scope: !8)
!22 = !DILocalVariable(name: "size", arg: 3, scope: !8, file: !9, line: 17, type: !12)
!23 = !DILocation(line: 17, column: 62, scope: !8)
!24 = !DILocation(line: 21, column: 21, scope: !8)
!25 = !DILocation(line: 21, column: 27, scope: !8)
!26 = !DILocation(line: 21, column: 12, scope: !8)
!27 = !DILocation(line: 21, column: 33, scope: !8)
!28 = !DILocation(line: 21, column: 5, scope: !8)
!29 = distinct !DISubprogram(name: "harness_circ_space", scope: !9, file: !9, line: 29, type: !10, scopeLine: 29, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!30 = !DILocalVariable(name: "head", arg: 1, scope: !29, file: !9, line: 29, type: !12)
!31 = !DILocation(line: 29, column: 36, scope: !29)
!32 = !DILocalVariable(name: "tail", arg: 2, scope: !29, file: !9, line: 29, type: !12)
!33 = !DILocation(line: 29, column: 50, scope: !29)
!34 = !DILocalVariable(name: "size", arg: 3, scope: !29, file: !9, line: 29, type: !12)
!35 = !DILocation(line: 29, column: 64, scope: !29)
!36 = !DILocation(line: 30, column: 29, scope: !29)
!37 = !DILocation(line: 30, column: 23, scope: !29)
!38 = !DILocation(line: 30, column: 12, scope: !29)
!39 = !DILocation(line: 30, column: 35, scope: !29)
!40 = !DILocation(line: 30, column: 5, scope: !29)
!41 = distinct !DISubprogram(name: "harness_circ_cnt_to_end", scope: !9, file: !9, line: 37, type: !10, scopeLine: 37, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!42 = !DILocalVariable(name: "head", arg: 1, scope: !41, file: !9, line: 37, type: !12)
!43 = !DILocation(line: 37, column: 41, scope: !41)
!44 = !DILocalVariable(name: "tail", arg: 2, scope: !41, file: !9, line: 37, type: !12)
!45 = !DILocation(line: 37, column: 55, scope: !41)
!46 = !DILocalVariable(name: "size", arg: 3, scope: !41, file: !9, line: 37, type: !12)
!47 = !DILocation(line: 37, column: 69, scope: !41)
!48 = !DILocalVariable(name: "end", scope: !49, file: !9, line: 38, type: !16)
!49 = distinct !DILexicalBlock(scope: !41, file: !9, line: 38, column: 12)
!50 = !DILocation(line: 38, column: 12, scope: !49)
!51 = !DILocation(line: 38, column: 40, scope: !49)
!52 = !DILocation(line: 38, column: 34, scope: !49)
!53 = !DILocalVariable(name: "n", scope: !49, file: !9, line: 38, type: !16)
!54 = !DILocation(line: 38, column: 28, scope: !49)
!55 = !DILocation(line: 38, column: 5, scope: !41)
!56 = distinct !DISubprogram(name: "harness_circ_space_to_end", scope: !9, file: !9, line: 45, type: !10, scopeLine: 45, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!57 = !DILocalVariable(name: "head", arg: 1, scope: !56, file: !9, line: 45, type: !12)
!58 = !DILocation(line: 45, column: 43, scope: !56)
!59 = !DILocalVariable(name: "tail", arg: 2, scope: !56, file: !9, line: 45, type: !12)
!60 = !DILocation(line: 45, column: 57, scope: !56)
!61 = !DILocalVariable(name: "size", arg: 3, scope: !56, file: !9, line: 45, type: !12)
!62 = !DILocation(line: 45, column: 71, scope: !56)
!63 = !DILocalVariable(name: "end", scope: !64, file: !9, line: 46, type: !16)
!64 = distinct !DILexicalBlock(scope: !56, file: !9, line: 46, column: 12)
!65 = !DILocation(line: 46, column: 12, scope: !64)
!66 = !DILocation(line: 46, column: 42, scope: !64)
!67 = !DILocation(line: 46, column: 30, scope: !64)
!68 = !DILocalVariable(name: "n", scope: !64, file: !9, line: 46, type: !16)
!69 = !DILocation(line: 46, column: 36, scope: !64)
!70 = !DILocation(line: 46, column: 5, scope: !56)
