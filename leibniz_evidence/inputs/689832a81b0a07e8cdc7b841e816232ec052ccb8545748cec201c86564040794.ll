; ModuleID = '/home/charles/ttpip_harness.c'
source_filename = "/home/charles/ttpip_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local void @probare_harness(i16 noundef zeroext %headroom, i16 noundef zeroext %min_frame_len) #0 !dbg !8 {
entry:
  %headroom.addr = alloca i16, align 2
  %min_frame_len.addr = alloca i16, align 2
  %frame_len = alloca i16, align 2
  %allocated_size = alloca i16, align 2
  %effective_len = alloca i16, align 2
  store i16 %headroom, ptr %headroom.addr, align 2
    #dbg_declare(ptr %headroom.addr, !18, !DIExpression(), !19)
  store i16 %min_frame_len, ptr %min_frame_len.addr, align 2
    #dbg_declare(ptr %min_frame_len.addr, !20, !DIExpression(), !21)
    #dbg_declare(ptr %frame_len, !22, !DIExpression(), !23)
  store i16 26, ptr %frame_len, align 2, !dbg !23
    #dbg_declare(ptr %allocated_size, !24, !DIExpression(), !25)
  %0 = load i16, ptr %frame_len, align 2, !dbg !26
  %conv = zext i16 %0 to i32, !dbg !26
  %1 = load i16, ptr %headroom.addr, align 2, !dbg !27
  %conv1 = zext i16 %1 to i32, !dbg !27
  %add = add nsw i32 %conv, %conv1, !dbg !28
  %conv2 = trunc i32 %add to i16, !dbg !26
  store i16 %conv2, ptr %allocated_size, align 2, !dbg !25
    #dbg_declare(ptr %effective_len, !29, !DIExpression(), !30)
  %2 = load i16, ptr %frame_len, align 2, !dbg !31
  %conv3 = zext i16 %2 to i32, !dbg !31
  %3 = load i16, ptr %min_frame_len.addr, align 2, !dbg !32
  %conv4 = zext i16 %3 to i32, !dbg !32
  %cmp = icmp sgt i32 %conv3, %conv4, !dbg !33
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !34

cond.true:                                        ; preds = %entry
  %4 = load i16, ptr %frame_len, align 2, !dbg !35
  %conv6 = zext i16 %4 to i32, !dbg !35
  br label %cond.end, !dbg !34

cond.false:                                       ; preds = %entry
  %5 = load i16, ptr %min_frame_len.addr, align 2, !dbg !36
  %conv7 = zext i16 %5 to i32, !dbg !36
  br label %cond.end, !dbg !34

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv6, %cond.true ], [ %conv7, %cond.false ], !dbg !34
  %conv8 = trunc i32 %cond to i16, !dbg !34
  store i16 %conv8, ptr %effective_len, align 2, !dbg !30
  %6 = load i16, ptr %effective_len, align 2, !dbg !37
  %conv9 = zext i16 %6 to i32, !dbg !37
  %7 = load i16, ptr %allocated_size, align 2, !dbg !39
  %conv10 = zext i16 %7 to i32, !dbg !39
  %cmp11 = icmp sgt i32 %conv9, %conv10, !dbg !40
  br i1 %cmp11, label %if.then, label %if.end, !dbg !40

if.then:                                          ; preds = %cond.end
  unreachable, !dbg !41

if.end:                                           ; preds = %cond.end
  ret void, !dbg !43
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @main() #0 !dbg !44 {
entry:
  %retval = alloca i32, align 4
  %headroom = alloca i16, align 2
  %min_frame_len = alloca i16, align 2
  store i32 0, ptr %retval, align 4
    #dbg_declare(ptr %headroom, !48, !DIExpression(), !49)
    #dbg_declare(ptr %min_frame_len, !50, !DIExpression(), !51)
  store i16 60, ptr %min_frame_len, align 2, !dbg !51
  %0 = load i16, ptr %headroom, align 2, !dbg !52
  %1 = load i16, ptr %min_frame_len, align 2, !dbg !53
  call void @probare_harness(i16 noundef zeroext %0, i16 noundef zeroext %1), !dbg !54
  ret i32 0, !dbg !55
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/ttpip_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "0f0c8e4efb394e77ad164abed9b709ff")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "probare_harness", scope: !9, file: !9, line: 4, type: !10, scopeLine: 4, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!9 = !DIFile(filename: "ttpip_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "0f0c8e4efb394e77ad164abed9b709ff")
!10 = !DISubroutineType(types: !11)
!11 = !{null, !12, !12}
!12 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !13, line: 25, baseType: !14)
!13 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!14 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !15, line: 40, baseType: !16)
!15 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!16 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!17 = !{}
!18 = !DILocalVariable(name: "headroom", arg: 1, scope: !8, file: !9, line: 4, type: !12)
!19 = !DILocation(line: 4, column: 31, scope: !8)
!20 = !DILocalVariable(name: "min_frame_len", arg: 2, scope: !8, file: !9, line: 4, type: !12)
!21 = !DILocation(line: 4, column: 50, scope: !8)
!22 = !DILocalVariable(name: "frame_len", scope: !8, file: !9, line: 6, type: !12)
!23 = !DILocation(line: 6, column: 14, scope: !8)
!24 = !DILocalVariable(name: "allocated_size", scope: !8, file: !9, line: 7, type: !12)
!25 = !DILocation(line: 7, column: 14, scope: !8)
!26 = !DILocation(line: 7, column: 31, scope: !8)
!27 = !DILocation(line: 7, column: 43, scope: !8)
!28 = !DILocation(line: 7, column: 41, scope: !8)
!29 = !DILocalVariable(name: "effective_len", scope: !8, file: !9, line: 10, type: !12)
!30 = !DILocation(line: 10, column: 14, scope: !8)
!31 = !DILocation(line: 10, column: 31, scope: !8)
!32 = !DILocation(line: 10, column: 43, scope: !8)
!33 = !DILocation(line: 10, column: 41, scope: !8)
!34 = !DILocation(line: 10, column: 30, scope: !8)
!35 = !DILocation(line: 10, column: 60, scope: !8)
!36 = !DILocation(line: 10, column: 72, scope: !8)
!37 = !DILocation(line: 14, column: 9, scope: !38)
!38 = distinct !DILexicalBlock(scope: !8, file: !9, line: 14, column: 9)
!39 = !DILocation(line: 14, column: 25, scope: !38)
!40 = !DILocation(line: 14, column: 23, scope: !38)
!41 = !DILocation(line: 17, column: 9, scope: !42)
!42 = distinct !DILexicalBlock(scope: !38, file: !9, line: 14, column: 41)
!43 = !DILocation(line: 19, column: 1, scope: !8)
!44 = distinct !DISubprogram(name: "main", scope: !9, file: !9, line: 21, type: !45, scopeLine: 21, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !17)
!45 = !DISubroutineType(types: !46)
!46 = !{!47}
!47 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!48 = !DILocalVariable(name: "headroom", scope: !44, file: !9, line: 23, type: !12)
!49 = !DILocation(line: 23, column: 14, scope: !44)
!50 = !DILocalVariable(name: "min_frame_len", scope: !44, file: !9, line: 24, type: !12)
!51 = !DILocation(line: 24, column: 14, scope: !44)
!52 = !DILocation(line: 26, column: 21, scope: !44)
!53 = !DILocation(line: 26, column: 31, scope: !44)
!54 = !DILocation(line: 26, column: 5, scope: !44)
!55 = !DILocation(line: 27, column: 5, scope: !44)
