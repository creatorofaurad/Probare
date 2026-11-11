; ModuleID = '/home/charles/ttpip_harness_flat.c'
source_filename = "/home/charles/ttpip_harness_flat.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @main() #0 !dbg !8 {
entry:
  %retval = alloca i32, align 4
  %headroom = alloca i16, align 2
  %min_frame_len = alloca i16, align 2
  %frame_len = alloca i16, align 2
  %allocated_size = alloca i16, align 2
  %effective_len = alloca i16, align 2
  store i32 0, ptr %retval, align 4
    #dbg_declare(ptr %headroom, !14, !DIExpression(), !20)
    #dbg_declare(ptr %min_frame_len, !21, !DIExpression(), !22)
  store i16 60, ptr %min_frame_len, align 2, !dbg !22
    #dbg_declare(ptr %frame_len, !23, !DIExpression(), !24)
  store i16 26, ptr %frame_len, align 2, !dbg !24
    #dbg_declare(ptr %allocated_size, !25, !DIExpression(), !26)
  %0 = load i16, ptr %frame_len, align 2, !dbg !27
  %conv = zext i16 %0 to i32, !dbg !27
  %1 = load i16, ptr %headroom, align 2, !dbg !28
  %conv1 = zext i16 %1 to i32, !dbg !28
  %add = add nsw i32 %conv, %conv1, !dbg !29
  %conv2 = trunc i32 %add to i16, !dbg !27
  store i16 %conv2, ptr %allocated_size, align 2, !dbg !26
    #dbg_declare(ptr %effective_len, !30, !DIExpression(), !31)
  %2 = load i16, ptr %frame_len, align 2, !dbg !32
  %conv3 = zext i16 %2 to i32, !dbg !32
  %3 = load i16, ptr %min_frame_len, align 2, !dbg !33
  %conv4 = zext i16 %3 to i32, !dbg !33
  %cmp = icmp sgt i32 %conv3, %conv4, !dbg !34
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !35

cond.true:                                        ; preds = %entry
  %4 = load i16, ptr %frame_len, align 2, !dbg !36
  %conv6 = zext i16 %4 to i32, !dbg !36
  br label %cond.end, !dbg !35

cond.false:                                       ; preds = %entry
  %5 = load i16, ptr %min_frame_len, align 2, !dbg !37
  %conv7 = zext i16 %5 to i32, !dbg !37
  br label %cond.end, !dbg !35

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv6, %cond.true ], [ %conv7, %cond.false ], !dbg !35
  %conv8 = trunc i32 %cond to i16, !dbg !35
  store i16 %conv8, ptr %effective_len, align 2, !dbg !31
  %6 = load i16, ptr %effective_len, align 2, !dbg !38
  %conv9 = zext i16 %6 to i32, !dbg !38
  %7 = load i16, ptr %allocated_size, align 2, !dbg !40
  %conv10 = zext i16 %7 to i32, !dbg !40
  %cmp11 = icmp sgt i32 %conv9, %conv10, !dbg !41
  br i1 %cmp11, label %if.then, label %if.end, !dbg !41

if.then:                                          ; preds = %cond.end
  unreachable, !dbg !42

if.end:                                           ; preds = %cond.end
  ret i32 0, !dbg !44
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/ttpip_harness_flat.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "43c63cc2a1ba15a7931184385b59db47")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "main", scope: !9, file: !9, line: 3, type: !10, scopeLine: 3, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !13)
!9 = !DIFile(filename: "ttpip_harness_flat.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "43c63cc2a1ba15a7931184385b59db47")
!10 = !DISubroutineType(types: !11)
!11 = !{!12}
!12 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!13 = !{}
!14 = !DILocalVariable(name: "headroom", scope: !8, file: !9, line: 4, type: !15)
!15 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !16, line: 25, baseType: !17)
!16 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!17 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !18, line: 40, baseType: !19)
!18 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!19 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!20 = !DILocation(line: 4, column: 14, scope: !8)
!21 = !DILocalVariable(name: "min_frame_len", scope: !8, file: !9, line: 5, type: !15)
!22 = !DILocation(line: 5, column: 14, scope: !8)
!23 = !DILocalVariable(name: "frame_len", scope: !8, file: !9, line: 8, type: !15)
!24 = !DILocation(line: 8, column: 14, scope: !8)
!25 = !DILocalVariable(name: "allocated_size", scope: !8, file: !9, line: 9, type: !15)
!26 = !DILocation(line: 9, column: 14, scope: !8)
!27 = !DILocation(line: 9, column: 31, scope: !8)
!28 = !DILocation(line: 9, column: 43, scope: !8)
!29 = !DILocation(line: 9, column: 41, scope: !8)
!30 = !DILocalVariable(name: "effective_len", scope: !8, file: !9, line: 12, type: !15)
!31 = !DILocation(line: 12, column: 14, scope: !8)
!32 = !DILocation(line: 12, column: 31, scope: !8)
!33 = !DILocation(line: 12, column: 43, scope: !8)
!34 = !DILocation(line: 12, column: 41, scope: !8)
!35 = !DILocation(line: 12, column: 30, scope: !8)
!36 = !DILocation(line: 12, column: 60, scope: !8)
!37 = !DILocation(line: 12, column: 72, scope: !8)
!38 = !DILocation(line: 16, column: 9, scope: !39)
!39 = distinct !DILexicalBlock(scope: !8, file: !9, line: 16, column: 9)
!40 = !DILocation(line: 16, column: 25, scope: !39)
!41 = !DILocation(line: 16, column: 23, scope: !39)
!42 = !DILocation(line: 19, column: 9, scope: !43)
!43 = distinct !DILexicalBlock(scope: !39, file: !9, line: 16, column: 41)
!44 = !DILocation(line: 22, column: 5, scope: !8)
