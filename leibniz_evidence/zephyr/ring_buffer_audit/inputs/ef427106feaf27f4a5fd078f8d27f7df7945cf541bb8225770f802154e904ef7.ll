; ModuleID = '/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c'
source_filename = "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local zeroext i16 @zephyr_rb_idx_advance(i32 noundef %value, i16 noundef zeroext %size) #0 !dbg !17 {
entry:
  %value.addr = alloca i32, align 4
  %size.addr = alloca i16, align 2
  %lim = alloca i32, align 4
  store i32 %value, ptr %value.addr, align 4
    #dbg_declare(ptr %value.addr, !22, !DIExpression(), !23)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !24, !DIExpression(), !25)
    #dbg_declare(ptr %lim, !26, !DIExpression(), !27)
  %0 = load i16, ptr %size.addr, align 2, !dbg !28
  %conv = zext i16 %0 to i32, !dbg !29
  %mul = mul i32 2, %conv, !dbg !30
  store i32 %mul, ptr %lim, align 4, !dbg !27
  %1 = load i32, ptr %value.addr, align 4, !dbg !31
  %2 = load i32, ptr %lim, align 4, !dbg !32
  %cmp = icmp uge i32 %1, %2, !dbg !33
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !31

cond.true:                                        ; preds = %entry
  %3 = load i32, ptr %value.addr, align 4, !dbg !34
  %4 = load i32, ptr %lim, align 4, !dbg !35
  %sub = sub i32 %3, %4, !dbg !36
  br label %cond.end, !dbg !31

cond.false:                                       ; preds = %entry
  %5 = load i32, ptr %value.addr, align 4, !dbg !37
  br label %cond.end, !dbg !31

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %5, %cond.false ], !dbg !31
  %conv2 = trunc i32 %cond to i16, !dbg !38
  ret i16 %conv2, !dbg !39
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_rb_size_get(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size) #0 !dbg !40 {
entry:
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %occ = alloca i16, align 2
  %adj = alloca i32, align 4
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !43, !DIExpression(), !44)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !45, !DIExpression(), !46)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !47, !DIExpression(), !48)
    #dbg_declare(ptr %occ, !49, !DIExpression(), !50)
  %0 = load i16, ptr %write_idx.addr, align 2, !dbg !51
  %conv = zext i16 %0 to i32, !dbg !51
  %1 = load i16, ptr %read_idx.addr, align 2, !dbg !52
  %conv1 = zext i16 %1 to i32, !dbg !52
  %sub = sub nsw i32 %conv, %conv1, !dbg !53
  %conv2 = trunc i32 %sub to i16, !dbg !51
  store i16 %conv2, ptr %occ, align 2, !dbg !50
    #dbg_declare(ptr %adj, !54, !DIExpression(), !55)
  %2 = load i16, ptr %write_idx.addr, align 2, !dbg !56
  %conv3 = zext i16 %2 to i32, !dbg !56
  %3 = load i16, ptr %read_idx.addr, align 2, !dbg !57
  %conv4 = zext i16 %3 to i32, !dbg !57
  %cmp = icmp slt i32 %conv3, %conv4, !dbg !58
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !59

cond.true:                                        ; preds = %entry
  %4 = load i16, ptr %size.addr, align 2, !dbg !60
  %conv6 = zext i16 %4 to i32, !dbg !61
  %mul = mul i32 2, %conv6, !dbg !62
  br label %cond.end, !dbg !59

cond.false:                                       ; preds = %entry
  br label %cond.end, !dbg !59

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %mul, %cond.true ], [ 0, %cond.false ], !dbg !59
  store i32 %cond, ptr %adj, align 4, !dbg !55
  %5 = load i16, ptr %occ, align 2, !dbg !63
  %conv7 = zext i16 %5 to i32, !dbg !64
  %6 = load i32, ptr %adj, align 4, !dbg !65
  %add = add i32 %conv7, %6, !dbg !66
  ret i32 %add, !dbg !67
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_rb_space_get(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size) #0 !dbg !68 {
entry:
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %capacity = alloca i32, align 4
  %occ = alloca i32, align 4
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !69, !DIExpression(), !70)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !71, !DIExpression(), !72)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !73, !DIExpression(), !74)
    #dbg_declare(ptr %capacity, !75, !DIExpression(), !76)
  %0 = load i16, ptr %size.addr, align 2, !dbg !77
  %conv = zext i16 %0 to i32, !dbg !78
  store i32 %conv, ptr %capacity, align 4, !dbg !76
    #dbg_declare(ptr %occ, !79, !DIExpression(), !80)
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !81
  %2 = load i16, ptr %read_idx.addr, align 2, !dbg !82
  %3 = load i16, ptr %size.addr, align 2, !dbg !83
  %call = call i32 @zephyr_rb_size_get(i16 noundef zeroext %1, i16 noundef zeroext %2, i16 noundef zeroext %3), !dbg !84
  store i32 %call, ptr %occ, align 4, !dbg !80
  %4 = load i32, ptr %capacity, align 4, !dbg !85
  %5 = load i32, ptr %occ, align 4, !dbg !86
  %sub = sub i32 %4, %5, !dbg !87
  ret i32 %sub, !dbg !88
}

; Function Attrs: noinline nounwind uwtable
define dso_local zeroext i16 @zephyr_rb_put_offset(i16 noundef zeroext %write_idx, i16 noundef zeroext %size) #0 !dbg !89 {
entry:
  %write_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !92, !DIExpression(), !93)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !94, !DIExpression(), !95)
  %0 = load i16, ptr %write_idx.addr, align 2, !dbg !96
  %conv = zext i16 %0 to i32, !dbg !96
  %1 = load i16, ptr %size.addr, align 2, !dbg !97
  %conv1 = zext i16 %1 to i32, !dbg !97
  %cmp = icmp sge i32 %conv, %conv1, !dbg !98
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !99

cond.true:                                        ; preds = %entry
  %2 = load i16, ptr %write_idx.addr, align 2, !dbg !100
  %conv3 = zext i16 %2 to i32, !dbg !100
  %3 = load i16, ptr %size.addr, align 2, !dbg !101
  %conv4 = zext i16 %3 to i32, !dbg !101
  %sub = sub nsw i32 %conv3, %conv4, !dbg !102
  br label %cond.end, !dbg !99

cond.false:                                       ; preds = %entry
  %4 = load i16, ptr %write_idx.addr, align 2, !dbg !103
  %conv5 = zext i16 %4 to i32, !dbg !103
  br label %cond.end, !dbg !99

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %conv5, %cond.false ], !dbg !99
  %conv6 = trunc i32 %cond to i16, !dbg !99
  ret i16 %conv6, !dbg !104
}

; Function Attrs: noinline nounwind uwtable
define dso_local zeroext i16 @zephyr_rb_get_offset(i16 noundef zeroext %read_idx, i16 noundef zeroext %size) #0 !dbg !105 {
entry:
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !106, !DIExpression(), !107)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !108, !DIExpression(), !109)
  %0 = load i16, ptr %read_idx.addr, align 2, !dbg !110
  %conv = zext i16 %0 to i32, !dbg !110
  %1 = load i16, ptr %size.addr, align 2, !dbg !111
  %conv1 = zext i16 %1 to i32, !dbg !111
  %cmp = icmp sge i32 %conv, %conv1, !dbg !112
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !113

cond.true:                                        ; preds = %entry
  %2 = load i16, ptr %read_idx.addr, align 2, !dbg !114
  %conv3 = zext i16 %2 to i32, !dbg !114
  %3 = load i16, ptr %size.addr, align 2, !dbg !115
  %conv4 = zext i16 %3 to i32, !dbg !115
  %sub = sub nsw i32 %conv3, %conv4, !dbg !116
  br label %cond.end, !dbg !113

cond.false:                                       ; preds = %entry
  %4 = load i16, ptr %read_idx.addr, align 2, !dbg !117
  %conv5 = zext i16 %4 to i32, !dbg !117
  br label %cond.end, !dbg !113

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %conv5, %cond.false ], !dbg !113
  %conv6 = trunc i32 %cond to i16, !dbg !113
  ret i16 %conv6, !dbg !118
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!11, !12, !13, !14, !15}
!llvm.ident = !{!16}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "8a2f0a809a0428a9a003d881703a5c1a")
!2 = !{!3, !8}
!3 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !4, line: 26, baseType: !5)
!4 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!5 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !6, line: 42, baseType: !7)
!6 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!7 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!8 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !4, line: 25, baseType: !9)
!9 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !6, line: 40, baseType: !10)
!10 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!11 = !{i32 7, !"Dwarf Version", i32 5}
!12 = !{i32 2, !"Debug Info Version", i32 3}
!13 = !{i32 1, !"wchar_size", i32 4}
!14 = !{i32 7, !"uwtable", i32 2}
!15 = !{i32 7, !"frame-pointer", i32 2}
!16 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!17 = distinct !DISubprogram(name: "zephyr_rb_idx_advance", scope: !18, file: !18, line: 15, type: !19, scopeLine: 15, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!18 = !DIFile(filename: "upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "8a2f0a809a0428a9a003d881703a5c1a")
!19 = !DISubroutineType(types: !20)
!20 = !{!8, !3, !8}
!21 = !{}
!22 = !DILocalVariable(name: "value", arg: 1, scope: !17, file: !18, line: 15, type: !3)
!23 = !DILocation(line: 15, column: 41, scope: !17)
!24 = !DILocalVariable(name: "size", arg: 2, scope: !17, file: !18, line: 15, type: !8)
!25 = !DILocation(line: 15, column: 57, scope: !17)
!26 = !DILocalVariable(name: "lim", scope: !17, file: !18, line: 16, type: !3)
!27 = !DILocation(line: 16, column: 14, scope: !17)
!28 = !DILocation(line: 16, column: 35, scope: !17)
!29 = !DILocation(line: 16, column: 25, scope: !17)
!30 = !DILocation(line: 16, column: 23, scope: !17)
!31 = !DILocation(line: 17, column: 23, scope: !17)
!32 = !DILocation(line: 17, column: 32, scope: !17)
!33 = !DILocation(line: 17, column: 29, scope: !17)
!34 = !DILocation(line: 17, column: 39, scope: !17)
!35 = !DILocation(line: 17, column: 47, scope: !17)
!36 = !DILocation(line: 17, column: 45, scope: !17)
!37 = !DILocation(line: 17, column: 54, scope: !17)
!38 = !DILocation(line: 17, column: 12, scope: !17)
!39 = !DILocation(line: 17, column: 5, scope: !17)
!40 = distinct !DISubprogram(name: "zephyr_rb_size_get", scope: !18, file: !18, line: 21, type: !41, scopeLine: 21, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!41 = !DISubroutineType(types: !42)
!42 = !{!3, !8, !8, !8}
!43 = !DILocalVariable(name: "write_idx", arg: 1, scope: !40, file: !18, line: 21, type: !8)
!44 = !DILocation(line: 21, column: 38, scope: !40)
!45 = !DILocalVariable(name: "read_idx", arg: 2, scope: !40, file: !18, line: 21, type: !8)
!46 = !DILocation(line: 21, column: 58, scope: !40)
!47 = !DILocalVariable(name: "size", arg: 3, scope: !40, file: !18, line: 21, type: !8)
!48 = !DILocation(line: 21, column: 77, scope: !40)
!49 = !DILocalVariable(name: "occ", scope: !40, file: !18, line: 22, type: !8)
!50 = !DILocation(line: 22, column: 14, scope: !40)
!51 = !DILocation(line: 22, column: 20, scope: !40)
!52 = !DILocation(line: 22, column: 32, scope: !40)
!53 = !DILocation(line: 22, column: 30, scope: !40)
!54 = !DILocalVariable(name: "adj", scope: !40, file: !18, line: 23, type: !3)
!55 = !DILocation(line: 23, column: 14, scope: !40)
!56 = !DILocation(line: 23, column: 21, scope: !40)
!57 = !DILocation(line: 23, column: 33, scope: !40)
!58 = !DILocation(line: 23, column: 31, scope: !40)
!59 = !DILocation(line: 23, column: 20, scope: !40)
!60 = !DILocation(line: 23, column: 61, scope: !40)
!61 = !DILocation(line: 23, column: 51, scope: !40)
!62 = !DILocation(line: 23, column: 49, scope: !40)
!63 = !DILocation(line: 24, column: 22, scope: !40)
!64 = !DILocation(line: 24, column: 12, scope: !40)
!65 = !DILocation(line: 24, column: 28, scope: !40)
!66 = !DILocation(line: 24, column: 26, scope: !40)
!67 = !DILocation(line: 24, column: 5, scope: !40)
!68 = distinct !DISubprogram(name: "zephyr_rb_space_get", scope: !18, file: !18, line: 28, type: !41, scopeLine: 28, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!69 = !DILocalVariable(name: "write_idx", arg: 1, scope: !68, file: !18, line: 28, type: !8)
!70 = !DILocation(line: 28, column: 39, scope: !68)
!71 = !DILocalVariable(name: "read_idx", arg: 2, scope: !68, file: !18, line: 28, type: !8)
!72 = !DILocation(line: 28, column: 59, scope: !68)
!73 = !DILocalVariable(name: "size", arg: 3, scope: !68, file: !18, line: 28, type: !8)
!74 = !DILocation(line: 28, column: 78, scope: !68)
!75 = !DILocalVariable(name: "capacity", scope: !68, file: !18, line: 29, type: !3)
!76 = !DILocation(line: 29, column: 14, scope: !68)
!77 = !DILocation(line: 29, column: 35, scope: !68)
!78 = !DILocation(line: 29, column: 25, scope: !68)
!79 = !DILocalVariable(name: "occ", scope: !68, file: !18, line: 30, type: !3)
!80 = !DILocation(line: 30, column: 14, scope: !68)
!81 = !DILocation(line: 30, column: 39, scope: !68)
!82 = !DILocation(line: 30, column: 50, scope: !68)
!83 = !DILocation(line: 30, column: 60, scope: !68)
!84 = !DILocation(line: 30, column: 20, scope: !68)
!85 = !DILocation(line: 31, column: 12, scope: !68)
!86 = !DILocation(line: 31, column: 23, scope: !68)
!87 = !DILocation(line: 31, column: 21, scope: !68)
!88 = !DILocation(line: 31, column: 5, scope: !68)
!89 = distinct !DISubprogram(name: "zephyr_rb_put_offset", scope: !18, file: !18, line: 35, type: !90, scopeLine: 35, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!90 = !DISubroutineType(types: !91)
!91 = !{!8, !8, !8}
!92 = !DILocalVariable(name: "write_idx", arg: 1, scope: !89, file: !18, line: 35, type: !8)
!93 = !DILocation(line: 35, column: 40, scope: !89)
!94 = !DILocalVariable(name: "size", arg: 2, scope: !89, file: !18, line: 35, type: !8)
!95 = !DILocation(line: 35, column: 60, scope: !89)
!96 = !DILocation(line: 36, column: 13, scope: !89)
!97 = !DILocation(line: 36, column: 26, scope: !89)
!98 = !DILocation(line: 36, column: 23, scope: !89)
!99 = !DILocation(line: 36, column: 12, scope: !89)
!100 = !DILocation(line: 36, column: 35, scope: !89)
!101 = !DILocation(line: 36, column: 47, scope: !89)
!102 = !DILocation(line: 36, column: 45, scope: !89)
!103 = !DILocation(line: 36, column: 55, scope: !89)
!104 = !DILocation(line: 36, column: 5, scope: !89)
!105 = distinct !DISubprogram(name: "zephyr_rb_get_offset", scope: !18, file: !18, line: 40, type: !90, scopeLine: 40, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!106 = !DILocalVariable(name: "read_idx", arg: 1, scope: !105, file: !18, line: 40, type: !8)
!107 = !DILocation(line: 40, column: 40, scope: !105)
!108 = !DILocalVariable(name: "size", arg: 2, scope: !105, file: !18, line: 40, type: !8)
!109 = !DILocation(line: 40, column: 59, scope: !105)
!110 = !DILocation(line: 41, column: 13, scope: !105)
!111 = !DILocation(line: 41, column: 25, scope: !105)
!112 = !DILocation(line: 41, column: 22, scope: !105)
!113 = !DILocation(line: 41, column: 12, scope: !105)
!114 = !DILocation(line: 41, column: 34, scope: !105)
!115 = !DILocation(line: 41, column: 45, scope: !105)
!116 = !DILocation(line: 41, column: 43, scope: !105)
!117 = !DILocation(line: 41, column: 53, scope: !105)
!118 = !DILocation(line: 41, column: 5, scope: !105)
