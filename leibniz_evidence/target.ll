; ModuleID = 'benchmarks/sparse_kernel.c'
source_filename = "benchmarks/sparse_kernel.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local void @sparse_accumulate(ptr noalias noundef %dst, ptr noalias noundef %src, ptr noalias noundef %mask, i32 noundef %n) #0 !dbg !8 {
entry:
  %dst.addr = alloca ptr, align 8
  %src.addr = alloca ptr, align 8
  %mask.addr = alloca ptr, align 8
  %n.addr = alloca i32, align 4
  %i = alloca i32, align 4
  store ptr %dst, ptr %dst.addr, align 8
    #dbg_declare(ptr %dst.addr, !22, !DIExpression(), !23)
  store ptr %src, ptr %src.addr, align 8
    #dbg_declare(ptr %src.addr, !24, !DIExpression(), !25)
  store ptr %mask, ptr %mask.addr, align 8
    #dbg_declare(ptr %mask.addr, !26, !DIExpression(), !27)
  store i32 %n, ptr %n.addr, align 4
    #dbg_declare(ptr %n.addr, !28, !DIExpression(), !29)
    #dbg_declare(ptr %i, !30, !DIExpression(), !32)
  store i32 0, ptr %i, align 4, !dbg !32
  br label %for.cond, !dbg !33

for.cond:                                         ; preds = %for.inc, %entry
  %0 = load i32, ptr %i, align 4, !dbg !34
  %1 = load i32, ptr %n.addr, align 4, !dbg !36
  %cmp = icmp slt i32 %0, %1, !dbg !37
  br i1 %cmp, label %for.body, label %for.end, !dbg !38

for.body:                                         ; preds = %for.cond
  %2 = load ptr, ptr %mask.addr, align 8, !dbg !39
  %3 = load i32, ptr %i, align 4, !dbg !42
  %idxprom = sext i32 %3 to i64, !dbg !39
  %arrayidx = getelementptr inbounds i32, ptr %2, i64 %idxprom, !dbg !39
  %4 = load i32, ptr %arrayidx, align 4, !dbg !39
  %cmp1 = icmp sgt i32 %4, 0, !dbg !43
  br i1 %cmp1, label %if.then, label %if.end, !dbg !43

if.then:                                          ; preds = %for.body
  %5 = load ptr, ptr %src.addr, align 8, !dbg !44
  %6 = load i32, ptr %i, align 4, !dbg !46
  %idxprom2 = sext i32 %6 to i64, !dbg !44
  %arrayidx3 = getelementptr inbounds float, ptr %5, i64 %idxprom2, !dbg !44
  %7 = load float, ptr %arrayidx3, align 4, !dbg !44
  %8 = load ptr, ptr %dst.addr, align 8, !dbg !47
  %9 = load i32, ptr %i, align 4, !dbg !48
  %idxprom4 = sext i32 %9 to i64, !dbg !47
  %arrayidx5 = getelementptr inbounds float, ptr %8, i64 %idxprom4, !dbg !47
  %10 = load float, ptr %arrayidx5, align 4, !dbg !49
  %11 = call float @llvm.fmuladd.f32(float %7, float 2.500000e+00, float %10), !dbg !49
  store float %11, ptr %arrayidx5, align 4, !dbg !49
  br label %if.end, !dbg !50

if.end:                                           ; preds = %if.then, %for.body
  br label %for.inc, !dbg !51

for.inc:                                          ; preds = %if.end
  %12 = load i32, ptr %i, align 4, !dbg !52
  %inc = add nsw i32 %12, 1, !dbg !52
  store i32 %inc, ptr %i, align 4, !dbg !52
  br label %for.cond, !dbg !53, !llvm.loop !54

for.end:                                          ; preds = %for.cond
  ret void, !dbg !57
}

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare float @llvm.fmuladd.f32(float, float, float) #1

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }
attributes #1 = { nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2, !3, !4, !5, !6}
!llvm.ident = !{!7}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "benchmarks/sparse_kernel.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "d8080470b4ae079cd6c48af04db7f96c")
!2 = !{i32 7, !"Dwarf Version", i32 5}
!3 = !{i32 2, !"Debug Info Version", i32 3}
!4 = !{i32 1, !"wchar_size", i32 4}
!5 = !{i32 7, !"uwtable", i32 2}
!6 = !{i32 7, !"frame-pointer", i32 2}
!7 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!8 = distinct !DISubprogram(name: "sparse_accumulate", scope: !1, file: !1, line: 4, type: !9, scopeLine: 4, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !21)
!9 = !DISubroutineType(types: !10)
!10 = !{null, !11, !14, !17, !20}
!11 = !DIDerivedType(tag: DW_TAG_restrict_type, baseType: !12)
!12 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !13, size: 64)
!13 = !DIBasicType(name: "float", size: 32, encoding: DW_ATE_float)
!14 = !DIDerivedType(tag: DW_TAG_restrict_type, baseType: !15)
!15 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !16, size: 64)
!16 = !DIDerivedType(tag: DW_TAG_const_type, baseType: !13)
!17 = !DIDerivedType(tag: DW_TAG_restrict_type, baseType: !18)
!18 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !19, size: 64)
!19 = !DIDerivedType(tag: DW_TAG_const_type, baseType: !20)
!20 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!21 = !{}
!22 = !DILocalVariable(name: "dst", arg: 1, scope: !8, file: !1, line: 4, type: !11)
!23 = !DILocation(line: 4, column: 40, scope: !8)
!24 = !DILocalVariable(name: "src", arg: 2, scope: !8, file: !1, line: 4, type: !14)
!25 = !DILocation(line: 4, column: 67, scope: !8)
!26 = !DILocalVariable(name: "mask", arg: 3, scope: !8, file: !1, line: 4, type: !17)
!27 = !DILocation(line: 4, column: 92, scope: !8)
!28 = !DILocalVariable(name: "n", arg: 4, scope: !8, file: !1, line: 4, type: !20)
!29 = !DILocation(line: 4, column: 102, scope: !8)
!30 = !DILocalVariable(name: "i", scope: !31, file: !1, line: 5, type: !20)
!31 = distinct !DILexicalBlock(scope: !8, file: !1, line: 5, column: 5)
!32 = !DILocation(line: 5, column: 14, scope: !31)
!33 = !DILocation(line: 5, column: 10, scope: !31)
!34 = !DILocation(line: 5, column: 21, scope: !35)
!35 = distinct !DILexicalBlock(scope: !31, file: !1, line: 5, column: 5)
!36 = !DILocation(line: 5, column: 25, scope: !35)
!37 = !DILocation(line: 5, column: 23, scope: !35)
!38 = !DILocation(line: 5, column: 5, scope: !31)
!39 = !DILocation(line: 6, column: 13, scope: !40)
!40 = distinct !DILexicalBlock(scope: !41, file: !1, line: 6, column: 13)
!41 = distinct !DILexicalBlock(scope: !35, file: !1, line: 5, column: 33)
!42 = !DILocation(line: 6, column: 18, scope: !40)
!43 = !DILocation(line: 6, column: 21, scope: !40)
!44 = !DILocation(line: 7, column: 23, scope: !45)
!45 = distinct !DILexicalBlock(scope: !40, file: !1, line: 6, column: 26)
!46 = !DILocation(line: 7, column: 27, scope: !45)
!47 = !DILocation(line: 7, column: 13, scope: !45)
!48 = !DILocation(line: 7, column: 17, scope: !45)
!49 = !DILocation(line: 7, column: 20, scope: !45)
!50 = !DILocation(line: 8, column: 9, scope: !45)
!51 = !DILocation(line: 9, column: 5, scope: !41)
!52 = !DILocation(line: 5, column: 29, scope: !35)
!53 = !DILocation(line: 5, column: 5, scope: !35)
!54 = distinct !{!54, !38, !55, !56}
!55 = !DILocation(line: 9, column: 5, scope: !31)
!56 = !{!"llvm.loop.mustprogress"}
!57 = !DILocation(line: 10, column: 1, scope: !8)
