; ModuleID = '/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c'
source_filename = "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

; Function Attrs: noinline nounwind uwtable
define dso_local zeroext i16 @zephyr_rb_idx_advance_harness(i32 noundef %value, i16 noundef zeroext %size) #0 !dbg !21 {
entry:
  %value.addr = alloca i32, align 4
  %size.addr = alloca i16, align 2
  %lim = alloca i32, align 4
  store i32 %value, ptr %value.addr, align 4
    #dbg_declare(ptr %value.addr, !26, !DIExpression(), !27)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !28, !DIExpression(), !29)
    #dbg_declare(ptr %lim, !30, !DIExpression(), !31)
  %0 = load i16, ptr %size.addr, align 2, !dbg !32
  %conv = zext i16 %0 to i32, !dbg !33
  %mul = mul i32 2, %conv, !dbg !34
  store i32 %mul, ptr %lim, align 4, !dbg !31
  %1 = load i32, ptr %value.addr, align 4, !dbg !35
  %2 = load i32, ptr %lim, align 4, !dbg !36
  %cmp = icmp uge i32 %1, %2, !dbg !37
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !35

cond.true:                                        ; preds = %entry
  %3 = load i32, ptr %value.addr, align 4, !dbg !38
  %4 = load i32, ptr %lim, align 4, !dbg !39
  %sub = sub i32 %3, %4, !dbg !40
  br label %cond.end, !dbg !35

cond.false:                                       ; preds = %entry
  %5 = load i32, ptr %value.addr, align 4, !dbg !41
  br label %cond.end, !dbg !35

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %5, %cond.false ], !dbg !35
  %conv2 = trunc i32 %cond to i16, !dbg !42
  ret i16 %conv2, !dbg !43
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_ring_buf_size_get_harness(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size) #0 !dbg !44 {
entry:
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %occ = alloca i16, align 2
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !47, !DIExpression(), !48)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !49, !DIExpression(), !50)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !51, !DIExpression(), !52)
    #dbg_declare(ptr %occ, !53, !DIExpression(), !54)
  %0 = load i16, ptr %write_idx.addr, align 2, !dbg !55
  %conv = zext i16 %0 to i32, !dbg !55
  %1 = load i16, ptr %read_idx.addr, align 2, !dbg !56
  %conv1 = zext i16 %1 to i32, !dbg !56
  %sub = sub nsw i32 %conv, %conv1, !dbg !57
  %conv2 = trunc i32 %sub to i16, !dbg !55
  store i16 %conv2, ptr %occ, align 2, !dbg !54
  %2 = load i16, ptr %write_idx.addr, align 2, !dbg !58
  %conv3 = zext i16 %2 to i32, !dbg !58
  %3 = load i16, ptr %read_idx.addr, align 2, !dbg !60
  %conv4 = zext i16 %3 to i32, !dbg !60
  %cmp = icmp slt i32 %conv3, %conv4, !dbg !61
  br i1 %cmp, label %if.then, label %if.end, !dbg !61

if.then:                                          ; preds = %entry
  %4 = load i16, ptr %occ, align 2, !dbg !62
  %conv6 = zext i16 %4 to i32, !dbg !62
  %5 = load i16, ptr %size.addr, align 2, !dbg !64
  %conv7 = zext i16 %5 to i32, !dbg !64
  %mul = mul i32 2, %conv7, !dbg !65
  %add = add i32 %conv6, %mul, !dbg !66
  %conv8 = trunc i32 %add to i16, !dbg !67
  store i16 %conv8, ptr %occ, align 2, !dbg !68
  br label %if.end, !dbg !69

if.end:                                           ; preds = %if.then, %entry
  %6 = load i16, ptr %occ, align 2, !dbg !70
  %conv9 = zext i16 %6 to i32, !dbg !70
  ret i32 %conv9, !dbg !71
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_ring_buf_space_get_harness(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size) #0 !dbg !72 {
entry:
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %capacity = alloca i32, align 4
  %occ = alloca i16, align 2
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !73, !DIExpression(), !74)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !75, !DIExpression(), !76)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !77, !DIExpression(), !78)
    #dbg_declare(ptr %capacity, !79, !DIExpression(), !80)
  %0 = load i16, ptr %size.addr, align 2, !dbg !81
  %conv = zext i16 %0 to i32, !dbg !81
  store i32 %conv, ptr %capacity, align 4, !dbg !80
    #dbg_declare(ptr %occ, !82, !DIExpression(), !83)
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !84
  %conv1 = zext i16 %1 to i32, !dbg !84
  %2 = load i16, ptr %read_idx.addr, align 2, !dbg !85
  %conv2 = zext i16 %2 to i32, !dbg !85
  %sub = sub nsw i32 %conv1, %conv2, !dbg !86
  %conv3 = trunc i32 %sub to i16, !dbg !84
  store i16 %conv3, ptr %occ, align 2, !dbg !83
  %3 = load i16, ptr %write_idx.addr, align 2, !dbg !87
  %conv4 = zext i16 %3 to i32, !dbg !87
  %4 = load i16, ptr %read_idx.addr, align 2, !dbg !89
  %conv5 = zext i16 %4 to i32, !dbg !89
  %cmp = icmp slt i32 %conv4, %conv5, !dbg !90
  br i1 %cmp, label %if.then, label %if.end, !dbg !90

if.then:                                          ; preds = %entry
  %5 = load i16, ptr %occ, align 2, !dbg !91
  %conv7 = zext i16 %5 to i32, !dbg !91
  %6 = load i16, ptr %size.addr, align 2, !dbg !93
  %conv8 = zext i16 %6 to i32, !dbg !93
  %mul = mul i32 2, %conv8, !dbg !94
  %add = add i32 %conv7, %mul, !dbg !95
  %conv9 = trunc i32 %add to i16, !dbg !96
  store i16 %conv9, ptr %occ, align 2, !dbg !97
  br label %if.end, !dbg !98

if.end:                                           ; preds = %if.then, %entry
  %7 = load i32, ptr %capacity, align 4, !dbg !99
  %8 = load i16, ptr %occ, align 2, !dbg !100
  %conv10 = zext i16 %8 to i32, !dbg !100
  %sub11 = sub i32 %7, %conv10, !dbg !101
  ret i32 %sub11, !dbg !102
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_ring_buf_put_offset_harness(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size, i32 noundef %offset) #0 !dbg !103 {
entry:
  %retval = alloca i32, align 4
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %offset.addr = alloca i32, align 4
  %buffer = alloca [64 x i8], align 16
  %occ = alloca i16, align 2
  %space = alloca i32, align 4
  %cur_write = alloca i32, align 4
  %lim = alloca i32, align 4
  %adv = alloca i32, align 4
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !106, !DIExpression(), !107)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !108, !DIExpression(), !109)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !110, !DIExpression(), !111)
  store i32 %offset, ptr %offset.addr, align 4
    #dbg_declare(ptr %offset.addr, !112, !DIExpression(), !113)
    #dbg_declare(ptr %buffer, !114, !DIExpression(), !121)
  %0 = load i16, ptr %size.addr, align 2, !dbg !122
  %conv = zext i16 %0 to i32, !dbg !122
  %cmp = icmp ne i32 %conv, 64, !dbg !124
  br i1 %cmp, label %if.then, label %if.end, !dbg !124

if.then:                                          ; preds = %entry
  store i32 0, ptr %retval, align 4, !dbg !125
  br label %return, !dbg !125

if.end:                                           ; preds = %entry
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !127
  %conv2 = zext i16 %1 to i32, !dbg !127
  %2 = load i16, ptr %size.addr, align 2, !dbg !129
  %conv3 = zext i16 %2 to i32, !dbg !129
  %mul = mul nsw i32 2, %conv3, !dbg !130
  %cmp4 = icmp sge i32 %conv2, %mul, !dbg !131
  br i1 %cmp4, label %if.then11, label %lor.lhs.false, !dbg !132

lor.lhs.false:                                    ; preds = %if.end
  %3 = load i16, ptr %read_idx.addr, align 2, !dbg !133
  %conv6 = zext i16 %3 to i32, !dbg !133
  %4 = load i16, ptr %size.addr, align 2, !dbg !134
  %conv7 = zext i16 %4 to i32, !dbg !134
  %mul8 = mul nsw i32 2, %conv7, !dbg !135
  %cmp9 = icmp sge i32 %conv6, %mul8, !dbg !136
  br i1 %cmp9, label %if.then11, label %if.end12, !dbg !132

if.then11:                                        ; preds = %lor.lhs.false, %if.end
  store i32 0, ptr %retval, align 4, !dbg !137
  br label %return, !dbg !137

if.end12:                                         ; preds = %lor.lhs.false
    #dbg_declare(ptr %occ, !139, !DIExpression(), !140)
  %5 = load i16, ptr %write_idx.addr, align 2, !dbg !141
  %conv13 = zext i16 %5 to i32, !dbg !141
  %6 = load i16, ptr %read_idx.addr, align 2, !dbg !142
  %conv14 = zext i16 %6 to i32, !dbg !142
  %sub = sub nsw i32 %conv13, %conv14, !dbg !143
  %conv15 = trunc i32 %sub to i16, !dbg !141
  store i16 %conv15, ptr %occ, align 2, !dbg !140
  %7 = load i16, ptr %write_idx.addr, align 2, !dbg !144
  %conv16 = zext i16 %7 to i32, !dbg !144
  %8 = load i16, ptr %read_idx.addr, align 2, !dbg !146
  %conv17 = zext i16 %8 to i32, !dbg !146
  %cmp18 = icmp slt i32 %conv16, %conv17, !dbg !147
  br i1 %cmp18, label %if.then20, label %if.end25, !dbg !147

if.then20:                                        ; preds = %if.end12
  %9 = load i16, ptr %occ, align 2, !dbg !148
  %conv21 = zext i16 %9 to i32, !dbg !148
  %10 = load i16, ptr %size.addr, align 2, !dbg !150
  %conv22 = zext i16 %10 to i32, !dbg !150
  %mul23 = mul i32 2, %conv22, !dbg !151
  %add = add i32 %conv21, %mul23, !dbg !152
  %conv24 = trunc i32 %add to i16, !dbg !153
  store i16 %conv24, ptr %occ, align 2, !dbg !154
  br label %if.end25, !dbg !155

if.end25:                                         ; preds = %if.then20, %if.end12
    #dbg_declare(ptr %space, !156, !DIExpression(), !157)
  %11 = load i16, ptr %size.addr, align 2, !dbg !158
  %conv26 = zext i16 %11 to i32, !dbg !159
  %12 = load i16, ptr %occ, align 2, !dbg !160
  %conv27 = zext i16 %12 to i32, !dbg !161
  %sub28 = sub i32 %conv26, %conv27, !dbg !162
  store i32 %sub28, ptr %space, align 4, !dbg !157
  %13 = load i32, ptr %offset.addr, align 4, !dbg !163
  %14 = load i32, ptr %space, align 4, !dbg !165
  %cmp29 = icmp ugt i32 %13, %14, !dbg !166
  br i1 %cmp29, label %if.then31, label %if.end32, !dbg !166

if.then31:                                        ; preds = %if.end25
  store i32 0, ptr %retval, align 4, !dbg !167
  br label %return, !dbg !167

if.end32:                                         ; preds = %if.end25
    #dbg_declare(ptr %cur_write, !169, !DIExpression(), !170)
  %15 = load i16, ptr %write_idx.addr, align 2, !dbg !171
  %conv33 = zext i16 %15 to i32, !dbg !171
  store i32 %conv33, ptr %cur_write, align 4, !dbg !170
  %16 = load i32, ptr %offset.addr, align 4, !dbg !172
  %cmp34 = icmp ugt i32 %16, 0, !dbg !174
  br i1 %cmp34, label %if.then36, label %if.end43, !dbg !174

if.then36:                                        ; preds = %if.end32
    #dbg_declare(ptr %lim, !175, !DIExpression(), !177)
  %17 = load i16, ptr %size.addr, align 2, !dbg !178
  %conv37 = zext i16 %17 to i32, !dbg !179
  %mul38 = mul i32 2, %conv37, !dbg !180
  store i32 %mul38, ptr %lim, align 4, !dbg !177
    #dbg_declare(ptr %adv, !181, !DIExpression(), !182)
  %18 = load i32, ptr %cur_write, align 4, !dbg !183
  %19 = load i32, ptr %offset.addr, align 4, !dbg !184
  %add39 = add i32 %18, %19, !dbg !185
  store i32 %add39, ptr %adv, align 4, !dbg !182
  %20 = load i32, ptr %adv, align 4, !dbg !186
  %21 = load i32, ptr %lim, align 4, !dbg !187
  %cmp40 = icmp uge i32 %20, %21, !dbg !188
  br i1 %cmp40, label %cond.true, label %cond.false, !dbg !189

cond.true:                                        ; preds = %if.then36
  %22 = load i32, ptr %adv, align 4, !dbg !190
  %23 = load i32, ptr %lim, align 4, !dbg !191
  %sub42 = sub i32 %22, %23, !dbg !192
  br label %cond.end, !dbg !189

cond.false:                                       ; preds = %if.then36
  %24 = load i32, ptr %adv, align 4, !dbg !193
  br label %cond.end, !dbg !189

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub42, %cond.true ], [ %24, %cond.false ], !dbg !189
  store i32 %cond, ptr %cur_write, align 4, !dbg !194
  br label %if.end43, !dbg !195

if.end43:                                         ; preds = %cond.end, %if.end32
    #dbg_declare(ptr %off, !196, !DIExpression(), !197)
    #dbg_declare(ptr %avail, !198, !DIExpression(), !199)
  %25 = load i32, ptr %cur_write, align 4, !dbg !200
  %26 = load i16, ptr %size.addr, align 2, !dbg !202
  %conv44 = zext i16 %26 to i32, !dbg !202
  %cmp45 = icmp uge i32 %25, %conv44, !dbg !203
  br i1 %cmp45, label %if.then47, label %if.else, !dbg !203

if.then47:                                        ; preds = %if.end43
  %27 = load i32, ptr %cur_write, align 4, !dbg !204
  %28 = load i16, ptr %size.addr, align 2, !dbg !206
  %conv48 = zext i16 %28 to i32, !dbg !206
  %sub49 = sub i32 %27, %conv48, !dbg !207
  %conv50 = trunc i32 %sub49 to i16, !dbg !208
  store i16 %conv50, ptr %off, align 2, !dbg !209
  %29 = load i16, ptr %read_idx.addr, align 2, !dbg !210
  %conv51 = zext i16 %29 to i32, !dbg !210
  %30 = load i16, ptr %size.addr, align 2, !dbg !211
  %conv52 = zext i16 %30 to i32, !dbg !211
  %cmp53 = icmp sge i32 %conv51, %conv52, !dbg !212
  br i1 %cmp53, label %cond.true55, label %cond.false57, !dbg !210

cond.true55:                                      ; preds = %if.then47
  %31 = load i16, ptr %size.addr, align 2, !dbg !213
  %conv56 = zext i16 %31 to i32, !dbg !213
  br label %cond.end59, !dbg !210

cond.false57:                                     ; preds = %if.then47
  %32 = load i16, ptr %read_idx.addr, align 2, !dbg !214
  %conv58 = zext i16 %32 to i32, !dbg !214
  br label %cond.end59, !dbg !210

cond.end59:                                       ; preds = %cond.false57, %cond.true55
  %cond60 = phi i32 [ %conv56, %cond.true55 ], [ %conv58, %cond.false57 ], !dbg !210
  %33 = load i16, ptr %off, align 2, !dbg !215
  %conv61 = zext i16 %33 to i32, !dbg !215
  %sub62 = sub nsw i32 %cond60, %conv61, !dbg !216
  %conv63 = trunc i32 %sub62 to i16, !dbg !217
  store i16 %conv63, ptr %avail, align 2, !dbg !218
  br label %if.end80, !dbg !219

if.else:                                          ; preds = %if.end43
  %34 = load i32, ptr %cur_write, align 4, !dbg !220
  %conv64 = trunc i32 %34 to i16, !dbg !222
  store i16 %conv64, ptr %off, align 2, !dbg !223
  %35 = load i16, ptr %read_idx.addr, align 2, !dbg !224
  %conv65 = zext i16 %35 to i32, !dbg !224
  %36 = load i16, ptr %size.addr, align 2, !dbg !225
  %conv66 = zext i16 %36 to i32, !dbg !225
  %cmp67 = icmp sge i32 %conv65, %conv66, !dbg !226
  br i1 %cmp67, label %cond.true69, label %cond.false73, !dbg !224

cond.true69:                                      ; preds = %if.else
  %37 = load i16, ptr %read_idx.addr, align 2, !dbg !227
  %conv70 = zext i16 %37 to i32, !dbg !227
  %38 = load i16, ptr %size.addr, align 2, !dbg !228
  %conv71 = zext i16 %38 to i32, !dbg !228
  %sub72 = sub nsw i32 %conv70, %conv71, !dbg !229
  br label %cond.end75, !dbg !224

cond.false73:                                     ; preds = %if.else
  %39 = load i16, ptr %size.addr, align 2, !dbg !230
  %conv74 = zext i16 %39 to i32, !dbg !230
  br label %cond.end75, !dbg !224

cond.end75:                                       ; preds = %cond.false73, %cond.true69
  %cond76 = phi i32 [ %sub72, %cond.true69 ], [ %conv74, %cond.false73 ], !dbg !224
  %40 = load i16, ptr %off, align 2, !dbg !231
  %conv77 = zext i16 %40 to i32, !dbg !231
  %sub78 = sub nsw i32 %cond76, %conv77, !dbg !232
  %conv79 = trunc i32 %sub78 to i16, !dbg !233
  store i16 %conv79, ptr %avail, align 2, !dbg !234
  br label %if.end80

if.end80:                                         ; preds = %cond.end75, %cond.end59
  %41 = load i16, ptr %off, align 2, !dbg !235
  %idxprom = zext i16 %41 to i64, !dbg !236
  %arrayidx = getelementptr inbounds nuw [64 x i8], ptr %buffer, i64 0, i64 %idxprom, !dbg !236
  store i8 -86, ptr %arrayidx, align 1, !dbg !237
  %42 = load i16, ptr %avail, align 2, !dbg !238
  %conv81 = zext i16 %42 to i32, !dbg !239
  store i32 %conv81, ptr %retval, align 4, !dbg !240
  br label %return, !dbg !240

return:                                           ; preds = %if.end80, %if.then31, %if.then11, %if.then
  %43 = load i32, ptr %retval, align 4, !dbg !241
  ret i32 %43, !dbg !241
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @zephyr_ring_buf_get_offset_harness(i16 noundef zeroext %write_idx, i16 noundef zeroext %read_idx, i16 noundef zeroext %size, i32 noundef %offset) #0 !dbg !242 {
entry:
  %retval = alloca i32, align 4
  %write_idx.addr = alloca i16, align 2
  %read_idx.addr = alloca i16, align 2
  %size.addr = alloca i16, align 2
  %offset.addr = alloca i32, align 4
  %buffer = alloca [64 x i8], align 16
  %occ = alloca i16, align 2
  %cur_read = alloca i32, align 4
  %lim = alloca i32, align 4
  %adv = alloca i32, align 4
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  %byte = alloca i8, align 1
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !243, !DIExpression(), !244)
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !245, !DIExpression(), !246)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !247, !DIExpression(), !248)
  store i32 %offset, ptr %offset.addr, align 4
    #dbg_declare(ptr %offset.addr, !249, !DIExpression(), !250)
    #dbg_declare(ptr %buffer, !251, !DIExpression(), !252)
  %0 = load i16, ptr %size.addr, align 2, !dbg !253
  %conv = zext i16 %0 to i32, !dbg !253
  %cmp = icmp ne i32 %conv, 64, !dbg !255
  br i1 %cmp, label %if.then, label %if.end, !dbg !255

if.then:                                          ; preds = %entry
  store i32 0, ptr %retval, align 4, !dbg !256
  br label %return, !dbg !256

if.end:                                           ; preds = %entry
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !258
  %conv2 = zext i16 %1 to i32, !dbg !258
  %2 = load i16, ptr %size.addr, align 2, !dbg !260
  %conv3 = zext i16 %2 to i32, !dbg !260
  %mul = mul nsw i32 2, %conv3, !dbg !261
  %cmp4 = icmp sge i32 %conv2, %mul, !dbg !262
  br i1 %cmp4, label %if.then11, label %lor.lhs.false, !dbg !263

lor.lhs.false:                                    ; preds = %if.end
  %3 = load i16, ptr %read_idx.addr, align 2, !dbg !264
  %conv6 = zext i16 %3 to i32, !dbg !264
  %4 = load i16, ptr %size.addr, align 2, !dbg !265
  %conv7 = zext i16 %4 to i32, !dbg !265
  %mul8 = mul nsw i32 2, %conv7, !dbg !266
  %cmp9 = icmp sge i32 %conv6, %mul8, !dbg !267
  br i1 %cmp9, label %if.then11, label %if.end12, !dbg !263

if.then11:                                        ; preds = %lor.lhs.false, %if.end
  store i32 0, ptr %retval, align 4, !dbg !268
  br label %return, !dbg !268

if.end12:                                         ; preds = %lor.lhs.false
    #dbg_declare(ptr %occ, !270, !DIExpression(), !271)
  %5 = load i16, ptr %write_idx.addr, align 2, !dbg !272
  %conv13 = zext i16 %5 to i32, !dbg !272
  %6 = load i16, ptr %read_idx.addr, align 2, !dbg !273
  %conv14 = zext i16 %6 to i32, !dbg !273
  %sub = sub nsw i32 %conv13, %conv14, !dbg !274
  %conv15 = trunc i32 %sub to i16, !dbg !272
  store i16 %conv15, ptr %occ, align 2, !dbg !271
  %7 = load i16, ptr %write_idx.addr, align 2, !dbg !275
  %conv16 = zext i16 %7 to i32, !dbg !275
  %8 = load i16, ptr %read_idx.addr, align 2, !dbg !277
  %conv17 = zext i16 %8 to i32, !dbg !277
  %cmp18 = icmp slt i32 %conv16, %conv17, !dbg !278
  br i1 %cmp18, label %if.then20, label %if.end25, !dbg !278

if.then20:                                        ; preds = %if.end12
  %9 = load i16, ptr %occ, align 2, !dbg !279
  %conv21 = zext i16 %9 to i32, !dbg !279
  %10 = load i16, ptr %size.addr, align 2, !dbg !281
  %conv22 = zext i16 %10 to i32, !dbg !281
  %mul23 = mul i32 2, %conv22, !dbg !282
  %add = add i32 %conv21, %mul23, !dbg !283
  %conv24 = trunc i32 %add to i16, !dbg !284
  store i16 %conv24, ptr %occ, align 2, !dbg !285
  br label %if.end25, !dbg !286

if.end25:                                         ; preds = %if.then20, %if.end12
  %11 = load i32, ptr %offset.addr, align 4, !dbg !287
  %12 = load i16, ptr %occ, align 2, !dbg !289
  %conv26 = zext i16 %12 to i32, !dbg !289
  %cmp27 = icmp ugt i32 %11, %conv26, !dbg !290
  br i1 %cmp27, label %if.then29, label %if.end30, !dbg !290

if.then29:                                        ; preds = %if.end25
  store i32 0, ptr %retval, align 4, !dbg !291
  br label %return, !dbg !291

if.end30:                                         ; preds = %if.end25
    #dbg_declare(ptr %cur_read, !293, !DIExpression(), !294)
  %13 = load i16, ptr %read_idx.addr, align 2, !dbg !295
  %conv31 = zext i16 %13 to i32, !dbg !295
  store i32 %conv31, ptr %cur_read, align 4, !dbg !294
  %14 = load i32, ptr %offset.addr, align 4, !dbg !296
  %cmp32 = icmp ugt i32 %14, 0, !dbg !298
  br i1 %cmp32, label %if.then34, label %if.end41, !dbg !298

if.then34:                                        ; preds = %if.end30
    #dbg_declare(ptr %lim, !299, !DIExpression(), !301)
  %15 = load i16, ptr %size.addr, align 2, !dbg !302
  %conv35 = zext i16 %15 to i32, !dbg !303
  %mul36 = mul i32 2, %conv35, !dbg !304
  store i32 %mul36, ptr %lim, align 4, !dbg !301
    #dbg_declare(ptr %adv, !305, !DIExpression(), !306)
  %16 = load i32, ptr %cur_read, align 4, !dbg !307
  %17 = load i32, ptr %offset.addr, align 4, !dbg !308
  %add37 = add i32 %16, %17, !dbg !309
  store i32 %add37, ptr %adv, align 4, !dbg !306
  %18 = load i32, ptr %adv, align 4, !dbg !310
  %19 = load i32, ptr %lim, align 4, !dbg !311
  %cmp38 = icmp uge i32 %18, %19, !dbg !312
  br i1 %cmp38, label %cond.true, label %cond.false, !dbg !313

cond.true:                                        ; preds = %if.then34
  %20 = load i32, ptr %adv, align 4, !dbg !314
  %21 = load i32, ptr %lim, align 4, !dbg !315
  %sub40 = sub i32 %20, %21, !dbg !316
  br label %cond.end, !dbg !313

cond.false:                                       ; preds = %if.then34
  %22 = load i32, ptr %adv, align 4, !dbg !317
  br label %cond.end, !dbg !313

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub40, %cond.true ], [ %22, %cond.false ], !dbg !313
  store i32 %cond, ptr %cur_read, align 4, !dbg !318
  br label %if.end41, !dbg !319

if.end41:                                         ; preds = %cond.end, %if.end30
    #dbg_declare(ptr %off, !320, !DIExpression(), !321)
    #dbg_declare(ptr %avail, !322, !DIExpression(), !323)
  %23 = load i32, ptr %cur_read, align 4, !dbg !324
  %24 = load i16, ptr %size.addr, align 2, !dbg !326
  %conv42 = zext i16 %24 to i32, !dbg !326
  %cmp43 = icmp uge i32 %23, %conv42, !dbg !327
  br i1 %cmp43, label %if.then45, label %if.else, !dbg !327

if.then45:                                        ; preds = %if.end41
  %25 = load i32, ptr %cur_read, align 4, !dbg !328
  %26 = load i16, ptr %size.addr, align 2, !dbg !330
  %conv46 = zext i16 %26 to i32, !dbg !330
  %sub47 = sub i32 %25, %conv46, !dbg !331
  %conv48 = trunc i32 %sub47 to i16, !dbg !332
  store i16 %conv48, ptr %off, align 2, !dbg !333
  %27 = load i16, ptr %write_idx.addr, align 2, !dbg !334
  %conv49 = zext i16 %27 to i32, !dbg !334
  %28 = load i16, ptr %size.addr, align 2, !dbg !335
  %conv50 = zext i16 %28 to i32, !dbg !335
  %cmp51 = icmp sge i32 %conv49, %conv50, !dbg !336
  br i1 %cmp51, label %cond.true53, label %cond.false55, !dbg !334

cond.true53:                                      ; preds = %if.then45
  %29 = load i16, ptr %write_idx.addr, align 2, !dbg !337
  %conv54 = zext i16 %29 to i32, !dbg !337
  br label %cond.end58, !dbg !334

cond.false55:                                     ; preds = %if.then45
  %30 = load i16, ptr %size.addr, align 2, !dbg !338
  %conv56 = zext i16 %30 to i32, !dbg !338
  %mul57 = mul i32 2, %conv56, !dbg !339
  br label %cond.end58, !dbg !334

cond.end58:                                       ; preds = %cond.false55, %cond.true53
  %cond59 = phi i32 [ %conv54, %cond.true53 ], [ %mul57, %cond.false55 ], !dbg !334
  %31 = load i32, ptr %cur_read, align 4, !dbg !340
  %sub60 = sub i32 %cond59, %31, !dbg !341
  %conv61 = trunc i32 %sub60 to i16, !dbg !342
  store i16 %conv61, ptr %avail, align 2, !dbg !343
  br label %if.end75, !dbg !344

if.else:                                          ; preds = %if.end41
  %32 = load i32, ptr %cur_read, align 4, !dbg !345
  %conv62 = trunc i32 %32 to i16, !dbg !347
  store i16 %conv62, ptr %off, align 2, !dbg !348
  %33 = load i16, ptr %write_idx.addr, align 2, !dbg !349
  %conv63 = zext i16 %33 to i32, !dbg !349
  %34 = load i16, ptr %size.addr, align 2, !dbg !350
  %conv64 = zext i16 %34 to i32, !dbg !350
  %cmp65 = icmp sge i32 %conv63, %conv64, !dbg !351
  br i1 %cmp65, label %cond.true67, label %cond.false69, !dbg !349

cond.true67:                                      ; preds = %if.else
  %35 = load i16, ptr %size.addr, align 2, !dbg !352
  %conv68 = zext i16 %35 to i32, !dbg !352
  br label %cond.end71, !dbg !349

cond.false69:                                     ; preds = %if.else
  %36 = load i16, ptr %write_idx.addr, align 2, !dbg !353
  %conv70 = zext i16 %36 to i32, !dbg !353
  br label %cond.end71, !dbg !349

cond.end71:                                       ; preds = %cond.false69, %cond.true67
  %cond72 = phi i32 [ %conv68, %cond.true67 ], [ %conv70, %cond.false69 ], !dbg !349
  %37 = load i32, ptr %cur_read, align 4, !dbg !354
  %sub73 = sub i32 %cond72, %37, !dbg !355
  %conv74 = trunc i32 %sub73 to i16, !dbg !356
  store i16 %conv74, ptr %avail, align 2, !dbg !357
  br label %if.end75

if.end75:                                         ; preds = %cond.end71, %cond.end58
  %38 = load i16, ptr %off, align 2, !dbg !358
  %idxprom = zext i16 %38 to i64, !dbg !359
  %arrayidx = getelementptr inbounds nuw [64 x i8], ptr %buffer, i64 0, i64 %idxprom, !dbg !359
  store i8 85, ptr %arrayidx, align 1, !dbg !360
    #dbg_declare(ptr %byte, !361, !DIExpression(), !362)
  %39 = load i16, ptr %off, align 2, !dbg !363
  %idxprom76 = zext i16 %39 to i64, !dbg !364
  %arrayidx77 = getelementptr inbounds nuw [64 x i8], ptr %buffer, i64 0, i64 %idxprom76, !dbg !364
  %40 = load i8, ptr %arrayidx77, align 1, !dbg !364
  store i8 %40, ptr %byte, align 1, !dbg !362
  %41 = load i8, ptr %byte, align 1, !dbg !365
  %conv78 = zext i8 %41 to i32, !dbg !366
  %42 = load i16, ptr %avail, align 2, !dbg !367
  %conv79 = zext i16 %42 to i32, !dbg !368
  %add80 = add nsw i32 %conv78, %conv79, !dbg !369
  store i32 %add80, ptr %retval, align 4, !dbg !370
  br label %return, !dbg !370

return:                                           ; preds = %if.end75, %if.then29, %if.then11, %if.then
  %43 = load i32, ptr %retval, align 4, !dbg !371
  ret i32 %43, !dbg !371
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!15, !16, !17, !18, !19}
!llvm.ident = !{!20}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "2dc44bf05de4d391182b7bb61021afed")
!2 = !{!3, !8, !11}
!3 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !4, line: 26, baseType: !5)
!4 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!5 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !6, line: 42, baseType: !7)
!6 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!7 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!8 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !4, line: 25, baseType: !9)
!9 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !6, line: 40, baseType: !10)
!10 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!11 = !DIDerivedType(tag: DW_TAG_typedef, name: "int32_t", file: !12, line: 26, baseType: !13)
!12 = !DIFile(filename: "/usr/include/bits/stdint-intn.h", directory: "", checksumkind: CSK_MD5, checksum: "10d5fe006d042c979d10252beb26dc83")
!13 = !DIDerivedType(tag: DW_TAG_typedef, name: "__int32_t", file: !6, line: 41, baseType: !14)
!14 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!15 = !{i32 7, !"Dwarf Version", i32 5}
!16 = !{i32 2, !"Debug Info Version", i32 3}
!17 = !{i32 1, !"wchar_size", i32 4}
!18 = !{i32 7, !"uwtable", i32 2}
!19 = !{i32 7, !"frame-pointer", i32 2}
!20 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!21 = distinct !DISubprogram(name: "zephyr_rb_idx_advance_harness", scope: !22, file: !22, line: 9, type: !23, scopeLine: 9, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!22 = !DIFile(filename: "upstream_targets/zephyr/harnesses/zephyr_rb_audit_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "2dc44bf05de4d391182b7bb61021afed")
!23 = !DISubroutineType(types: !24)
!24 = !{!8, !3, !8}
!25 = !{}
!26 = !DILocalVariable(name: "value", arg: 1, scope: !21, file: !22, line: 9, type: !3)
!27 = !DILocation(line: 9, column: 49, scope: !21)
!28 = !DILocalVariable(name: "size", arg: 2, scope: !21, file: !22, line: 9, type: !8)
!29 = !DILocation(line: 9, column: 65, scope: !21)
!30 = !DILocalVariable(name: "lim", scope: !21, file: !22, line: 10, type: !3)
!31 = !DILocation(line: 10, column: 14, scope: !21)
!32 = !DILocation(line: 10, column: 35, scope: !21)
!33 = !DILocation(line: 10, column: 25, scope: !21)
!34 = !DILocation(line: 10, column: 23, scope: !21)
!35 = !DILocation(line: 11, column: 23, scope: !21)
!36 = !DILocation(line: 11, column: 32, scope: !21)
!37 = !DILocation(line: 11, column: 29, scope: !21)
!38 = !DILocation(line: 11, column: 38, scope: !21)
!39 = !DILocation(line: 11, column: 46, scope: !21)
!40 = !DILocation(line: 11, column: 44, scope: !21)
!41 = !DILocation(line: 11, column: 52, scope: !21)
!42 = !DILocation(line: 11, column: 12, scope: !21)
!43 = !DILocation(line: 11, column: 5, scope: !21)
!44 = distinct !DISubprogram(name: "zephyr_ring_buf_size_get_harness", scope: !22, file: !22, line: 20, type: !45, scopeLine: 20, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!45 = !DISubroutineType(types: !46)
!46 = !{!3, !8, !8, !8}
!47 = !DILocalVariable(name: "write_idx", arg: 1, scope: !44, file: !22, line: 20, type: !8)
!48 = !DILocation(line: 20, column: 52, scope: !44)
!49 = !DILocalVariable(name: "read_idx", arg: 2, scope: !44, file: !22, line: 20, type: !8)
!50 = !DILocation(line: 20, column: 72, scope: !44)
!51 = !DILocalVariable(name: "size", arg: 3, scope: !44, file: !22, line: 20, type: !8)
!52 = !DILocation(line: 20, column: 91, scope: !44)
!53 = !DILocalVariable(name: "occ", scope: !44, file: !22, line: 21, type: !8)
!54 = !DILocation(line: 21, column: 14, scope: !44)
!55 = !DILocation(line: 21, column: 20, scope: !44)
!56 = !DILocation(line: 21, column: 32, scope: !44)
!57 = !DILocation(line: 21, column: 30, scope: !44)
!58 = !DILocation(line: 22, column: 9, scope: !59)
!59 = distinct !DILexicalBlock(scope: !44, file: !22, line: 22, column: 9)
!60 = !DILocation(line: 22, column: 21, scope: !59)
!61 = !DILocation(line: 22, column: 19, scope: !59)
!62 = !DILocation(line: 23, column: 26, scope: !63)
!63 = distinct !DILexicalBlock(scope: !59, file: !22, line: 22, column: 31)
!64 = !DILocation(line: 23, column: 37, scope: !63)
!65 = !DILocation(line: 23, column: 35, scope: !63)
!66 = !DILocation(line: 23, column: 30, scope: !63)
!67 = !DILocation(line: 23, column: 15, scope: !63)
!68 = !DILocation(line: 23, column: 13, scope: !63)
!69 = !DILocation(line: 24, column: 5, scope: !63)
!70 = !DILocation(line: 25, column: 12, scope: !44)
!71 = !DILocation(line: 25, column: 5, scope: !44)
!72 = distinct !DISubprogram(name: "zephyr_ring_buf_space_get_harness", scope: !22, file: !22, line: 30, type: !45, scopeLine: 30, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!73 = !DILocalVariable(name: "write_idx", arg: 1, scope: !72, file: !22, line: 30, type: !8)
!74 = !DILocation(line: 30, column: 53, scope: !72)
!75 = !DILocalVariable(name: "read_idx", arg: 2, scope: !72, file: !22, line: 30, type: !8)
!76 = !DILocation(line: 30, column: 73, scope: !72)
!77 = !DILocalVariable(name: "size", arg: 3, scope: !72, file: !22, line: 30, type: !8)
!78 = !DILocation(line: 30, column: 92, scope: !72)
!79 = !DILocalVariable(name: "capacity", scope: !72, file: !22, line: 31, type: !3)
!80 = !DILocation(line: 31, column: 14, scope: !72)
!81 = !DILocation(line: 31, column: 25, scope: !72)
!82 = !DILocalVariable(name: "occ", scope: !72, file: !22, line: 32, type: !8)
!83 = !DILocation(line: 32, column: 14, scope: !72)
!84 = !DILocation(line: 32, column: 20, scope: !72)
!85 = !DILocation(line: 32, column: 32, scope: !72)
!86 = !DILocation(line: 32, column: 30, scope: !72)
!87 = !DILocation(line: 33, column: 9, scope: !88)
!88 = distinct !DILexicalBlock(scope: !72, file: !22, line: 33, column: 9)
!89 = !DILocation(line: 33, column: 21, scope: !88)
!90 = !DILocation(line: 33, column: 19, scope: !88)
!91 = !DILocation(line: 34, column: 26, scope: !92)
!92 = distinct !DILexicalBlock(scope: !88, file: !22, line: 33, column: 31)
!93 = !DILocation(line: 34, column: 37, scope: !92)
!94 = !DILocation(line: 34, column: 35, scope: !92)
!95 = !DILocation(line: 34, column: 30, scope: !92)
!96 = !DILocation(line: 34, column: 15, scope: !92)
!97 = !DILocation(line: 34, column: 13, scope: !92)
!98 = !DILocation(line: 35, column: 5, scope: !92)
!99 = !DILocation(line: 36, column: 12, scope: !72)
!100 = !DILocation(line: 36, column: 23, scope: !72)
!101 = !DILocation(line: 36, column: 21, scope: !72)
!102 = !DILocation(line: 36, column: 5, scope: !72)
!103 = distinct !DISubprogram(name: "zephyr_ring_buf_put_offset_harness", scope: !22, file: !22, line: 42, type: !104, scopeLine: 42, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!104 = !DISubroutineType(types: !105)
!105 = !{!11, !8, !8, !8, !3}
!106 = !DILocalVariable(name: "write_idx", arg: 1, scope: !103, file: !22, line: 42, type: !8)
!107 = !DILocation(line: 42, column: 53, scope: !103)
!108 = !DILocalVariable(name: "read_idx", arg: 2, scope: !103, file: !22, line: 42, type: !8)
!109 = !DILocation(line: 42, column: 73, scope: !103)
!110 = !DILocalVariable(name: "size", arg: 3, scope: !103, file: !22, line: 42, type: !8)
!111 = !DILocation(line: 42, column: 92, scope: !103)
!112 = !DILocalVariable(name: "offset", arg: 4, scope: !103, file: !22, line: 42, type: !3)
!113 = !DILocation(line: 42, column: 107, scope: !103)
!114 = !DILocalVariable(name: "buffer", scope: !103, file: !22, line: 43, type: !115)
!115 = !DICompositeType(tag: DW_TAG_array_type, baseType: !116, size: 512, elements: !119)
!116 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint8_t", file: !4, line: 24, baseType: !117)
!117 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint8_t", file: !6, line: 38, baseType: !118)
!118 = !DIBasicType(name: "unsigned char", size: 8, encoding: DW_ATE_unsigned_char)
!119 = !{!120}
!120 = !DISubrange(count: 64)
!121 = !DILocation(line: 43, column: 13, scope: !103)
!122 = !DILocation(line: 46, column: 9, scope: !123)
!123 = distinct !DILexicalBlock(scope: !103, file: !22, line: 46, column: 9)
!124 = !DILocation(line: 46, column: 14, scope: !123)
!125 = !DILocation(line: 47, column: 9, scope: !126)
!126 = distinct !DILexicalBlock(scope: !123, file: !22, line: 46, column: 35)
!127 = !DILocation(line: 49, column: 9, scope: !128)
!128 = distinct !DILexicalBlock(scope: !103, file: !22, line: 49, column: 9)
!129 = !DILocation(line: 49, column: 26, scope: !128)
!130 = !DILocation(line: 49, column: 24, scope: !128)
!131 = !DILocation(line: 49, column: 19, scope: !128)
!132 = !DILocation(line: 49, column: 31, scope: !128)
!133 = !DILocation(line: 49, column: 34, scope: !128)
!134 = !DILocation(line: 49, column: 50, scope: !128)
!135 = !DILocation(line: 49, column: 48, scope: !128)
!136 = !DILocation(line: 49, column: 43, scope: !128)
!137 = !DILocation(line: 50, column: 9, scope: !138)
!138 = distinct !DILexicalBlock(scope: !128, file: !22, line: 49, column: 56)
!139 = !DILocalVariable(name: "occ", scope: !103, file: !22, line: 53, type: !8)
!140 = !DILocation(line: 53, column: 14, scope: !103)
!141 = !DILocation(line: 53, column: 20, scope: !103)
!142 = !DILocation(line: 53, column: 32, scope: !103)
!143 = !DILocation(line: 53, column: 30, scope: !103)
!144 = !DILocation(line: 54, column: 9, scope: !145)
!145 = distinct !DILexicalBlock(scope: !103, file: !22, line: 54, column: 9)
!146 = !DILocation(line: 54, column: 21, scope: !145)
!147 = !DILocation(line: 54, column: 19, scope: !145)
!148 = !DILocation(line: 55, column: 26, scope: !149)
!149 = distinct !DILexicalBlock(scope: !145, file: !22, line: 54, column: 31)
!150 = !DILocation(line: 55, column: 37, scope: !149)
!151 = !DILocation(line: 55, column: 35, scope: !149)
!152 = !DILocation(line: 55, column: 30, scope: !149)
!153 = !DILocation(line: 55, column: 15, scope: !149)
!154 = !DILocation(line: 55, column: 13, scope: !149)
!155 = !DILocation(line: 56, column: 5, scope: !149)
!156 = !DILocalVariable(name: "space", scope: !103, file: !22, line: 57, type: !3)
!157 = !DILocation(line: 57, column: 14, scope: !103)
!158 = !DILocation(line: 57, column: 32, scope: !103)
!159 = !DILocation(line: 57, column: 22, scope: !103)
!160 = !DILocation(line: 57, column: 49, scope: !103)
!161 = !DILocation(line: 57, column: 39, scope: !103)
!162 = !DILocation(line: 57, column: 37, scope: !103)
!163 = !DILocation(line: 58, column: 9, scope: !164)
!164 = distinct !DILexicalBlock(scope: !103, file: !22, line: 58, column: 9)
!165 = !DILocation(line: 58, column: 18, scope: !164)
!166 = !DILocation(line: 58, column: 16, scope: !164)
!167 = !DILocation(line: 59, column: 9, scope: !168)
!168 = distinct !DILexicalBlock(scope: !164, file: !22, line: 58, column: 25)
!169 = !DILocalVariable(name: "cur_write", scope: !103, file: !22, line: 62, type: !3)
!170 = !DILocation(line: 62, column: 14, scope: !103)
!171 = !DILocation(line: 62, column: 26, scope: !103)
!172 = !DILocation(line: 63, column: 9, scope: !173)
!173 = distinct !DILexicalBlock(scope: !103, file: !22, line: 63, column: 9)
!174 = !DILocation(line: 63, column: 16, scope: !173)
!175 = !DILocalVariable(name: "lim", scope: !176, file: !22, line: 64, type: !3)
!176 = distinct !DILexicalBlock(scope: !173, file: !22, line: 63, column: 21)
!177 = !DILocation(line: 64, column: 18, scope: !176)
!178 = !DILocation(line: 64, column: 39, scope: !176)
!179 = !DILocation(line: 64, column: 29, scope: !176)
!180 = !DILocation(line: 64, column: 27, scope: !176)
!181 = !DILocalVariable(name: "adv", scope: !176, file: !22, line: 65, type: !3)
!182 = !DILocation(line: 65, column: 18, scope: !176)
!183 = !DILocation(line: 65, column: 24, scope: !176)
!184 = !DILocation(line: 65, column: 36, scope: !176)
!185 = !DILocation(line: 65, column: 34, scope: !176)
!186 = !DILocation(line: 66, column: 22, scope: !176)
!187 = !DILocation(line: 66, column: 29, scope: !176)
!188 = !DILocation(line: 66, column: 26, scope: !176)
!189 = !DILocation(line: 66, column: 21, scope: !176)
!190 = !DILocation(line: 66, column: 37, scope: !176)
!191 = !DILocation(line: 66, column: 43, scope: !176)
!192 = !DILocation(line: 66, column: 41, scope: !176)
!193 = !DILocation(line: 66, column: 50, scope: !176)
!194 = !DILocation(line: 66, column: 19, scope: !176)
!195 = !DILocation(line: 67, column: 5, scope: !176)
!196 = !DILocalVariable(name: "off", scope: !103, file: !22, line: 69, type: !8)
!197 = !DILocation(line: 69, column: 14, scope: !103)
!198 = !DILocalVariable(name: "avail", scope: !103, file: !22, line: 70, type: !8)
!199 = !DILocation(line: 70, column: 14, scope: !103)
!200 = !DILocation(line: 71, column: 9, scope: !201)
!201 = distinct !DILexicalBlock(scope: !103, file: !22, line: 71, column: 9)
!202 = !DILocation(line: 71, column: 22, scope: !201)
!203 = !DILocation(line: 71, column: 19, scope: !201)
!204 = !DILocation(line: 72, column: 26, scope: !205)
!205 = distinct !DILexicalBlock(scope: !201, file: !22, line: 71, column: 28)
!206 = !DILocation(line: 72, column: 38, scope: !205)
!207 = !DILocation(line: 72, column: 36, scope: !205)
!208 = !DILocation(line: 72, column: 15, scope: !205)
!209 = !DILocation(line: 72, column: 13, scope: !205)
!210 = !DILocation(line: 73, column: 29, scope: !205)
!211 = !DILocation(line: 73, column: 41, scope: !205)
!212 = !DILocation(line: 73, column: 38, scope: !205)
!213 = !DILocation(line: 73, column: 48, scope: !205)
!214 = !DILocation(line: 73, column: 55, scope: !205)
!215 = !DILocation(line: 73, column: 67, scope: !205)
!216 = !DILocation(line: 73, column: 65, scope: !205)
!217 = !DILocation(line: 73, column: 17, scope: !205)
!218 = !DILocation(line: 73, column: 15, scope: !205)
!219 = !DILocation(line: 74, column: 5, scope: !205)
!220 = !DILocation(line: 75, column: 25, scope: !221)
!221 = distinct !DILexicalBlock(scope: !201, file: !22, line: 74, column: 12)
!222 = !DILocation(line: 75, column: 15, scope: !221)
!223 = !DILocation(line: 75, column: 13, scope: !221)
!224 = !DILocation(line: 76, column: 29, scope: !221)
!225 = !DILocation(line: 76, column: 41, scope: !221)
!226 = !DILocation(line: 76, column: 38, scope: !221)
!227 = !DILocation(line: 76, column: 48, scope: !221)
!228 = !DILocation(line: 76, column: 59, scope: !221)
!229 = !DILocation(line: 76, column: 57, scope: !221)
!230 = !DILocation(line: 76, column: 66, scope: !221)
!231 = !DILocation(line: 76, column: 74, scope: !221)
!232 = !DILocation(line: 76, column: 72, scope: !221)
!233 = !DILocation(line: 76, column: 17, scope: !221)
!234 = !DILocation(line: 76, column: 15, scope: !221)
!235 = !DILocation(line: 81, column: 12, scope: !103)
!236 = !DILocation(line: 81, column: 5, scope: !103)
!237 = !DILocation(line: 81, column: 17, scope: !103)
!238 = !DILocation(line: 83, column: 21, scope: !103)
!239 = !DILocation(line: 83, column: 12, scope: !103)
!240 = !DILocation(line: 83, column: 5, scope: !103)
!241 = !DILocation(line: 84, column: 1, scope: !103)
!242 = distinct !DISubprogram(name: "zephyr_ring_buf_get_offset_harness", scope: !22, file: !22, line: 87, type: !104, scopeLine: 87, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!243 = !DILocalVariable(name: "write_idx", arg: 1, scope: !242, file: !22, line: 87, type: !8)
!244 = !DILocation(line: 87, column: 53, scope: !242)
!245 = !DILocalVariable(name: "read_idx", arg: 2, scope: !242, file: !22, line: 87, type: !8)
!246 = !DILocation(line: 87, column: 73, scope: !242)
!247 = !DILocalVariable(name: "size", arg: 3, scope: !242, file: !22, line: 87, type: !8)
!248 = !DILocation(line: 87, column: 92, scope: !242)
!249 = !DILocalVariable(name: "offset", arg: 4, scope: !242, file: !22, line: 87, type: !3)
!250 = !DILocation(line: 87, column: 107, scope: !242)
!251 = !DILocalVariable(name: "buffer", scope: !242, file: !22, line: 88, type: !115)
!252 = !DILocation(line: 88, column: 13, scope: !242)
!253 = !DILocation(line: 90, column: 9, scope: !254)
!254 = distinct !DILexicalBlock(scope: !242, file: !22, line: 90, column: 9)
!255 = !DILocation(line: 90, column: 14, scope: !254)
!256 = !DILocation(line: 91, column: 9, scope: !257)
!257 = distinct !DILexicalBlock(scope: !254, file: !22, line: 90, column: 35)
!258 = !DILocation(line: 93, column: 9, scope: !259)
!259 = distinct !DILexicalBlock(scope: !242, file: !22, line: 93, column: 9)
!260 = !DILocation(line: 93, column: 26, scope: !259)
!261 = !DILocation(line: 93, column: 24, scope: !259)
!262 = !DILocation(line: 93, column: 19, scope: !259)
!263 = !DILocation(line: 93, column: 31, scope: !259)
!264 = !DILocation(line: 93, column: 34, scope: !259)
!265 = !DILocation(line: 93, column: 50, scope: !259)
!266 = !DILocation(line: 93, column: 48, scope: !259)
!267 = !DILocation(line: 93, column: 43, scope: !259)
!268 = !DILocation(line: 94, column: 9, scope: !269)
!269 = distinct !DILexicalBlock(scope: !259, file: !22, line: 93, column: 56)
!270 = !DILocalVariable(name: "occ", scope: !242, file: !22, line: 97, type: !8)
!271 = !DILocation(line: 97, column: 14, scope: !242)
!272 = !DILocation(line: 97, column: 20, scope: !242)
!273 = !DILocation(line: 97, column: 32, scope: !242)
!274 = !DILocation(line: 97, column: 30, scope: !242)
!275 = !DILocation(line: 98, column: 9, scope: !276)
!276 = distinct !DILexicalBlock(scope: !242, file: !22, line: 98, column: 9)
!277 = !DILocation(line: 98, column: 21, scope: !276)
!278 = !DILocation(line: 98, column: 19, scope: !276)
!279 = !DILocation(line: 99, column: 26, scope: !280)
!280 = distinct !DILexicalBlock(scope: !276, file: !22, line: 98, column: 31)
!281 = !DILocation(line: 99, column: 37, scope: !280)
!282 = !DILocation(line: 99, column: 35, scope: !280)
!283 = !DILocation(line: 99, column: 30, scope: !280)
!284 = !DILocation(line: 99, column: 15, scope: !280)
!285 = !DILocation(line: 99, column: 13, scope: !280)
!286 = !DILocation(line: 100, column: 5, scope: !280)
!287 = !DILocation(line: 101, column: 9, scope: !288)
!288 = distinct !DILexicalBlock(scope: !242, file: !22, line: 101, column: 9)
!289 = !DILocation(line: 101, column: 18, scope: !288)
!290 = !DILocation(line: 101, column: 16, scope: !288)
!291 = !DILocation(line: 102, column: 9, scope: !292)
!292 = distinct !DILexicalBlock(scope: !288, file: !22, line: 101, column: 23)
!293 = !DILocalVariable(name: "cur_read", scope: !242, file: !22, line: 105, type: !3)
!294 = !DILocation(line: 105, column: 14, scope: !242)
!295 = !DILocation(line: 105, column: 25, scope: !242)
!296 = !DILocation(line: 106, column: 9, scope: !297)
!297 = distinct !DILexicalBlock(scope: !242, file: !22, line: 106, column: 9)
!298 = !DILocation(line: 106, column: 16, scope: !297)
!299 = !DILocalVariable(name: "lim", scope: !300, file: !22, line: 107, type: !3)
!300 = distinct !DILexicalBlock(scope: !297, file: !22, line: 106, column: 21)
!301 = !DILocation(line: 107, column: 18, scope: !300)
!302 = !DILocation(line: 107, column: 39, scope: !300)
!303 = !DILocation(line: 107, column: 29, scope: !300)
!304 = !DILocation(line: 107, column: 27, scope: !300)
!305 = !DILocalVariable(name: "adv", scope: !300, file: !22, line: 108, type: !3)
!306 = !DILocation(line: 108, column: 18, scope: !300)
!307 = !DILocation(line: 108, column: 24, scope: !300)
!308 = !DILocation(line: 108, column: 35, scope: !300)
!309 = !DILocation(line: 108, column: 33, scope: !300)
!310 = !DILocation(line: 109, column: 21, scope: !300)
!311 = !DILocation(line: 109, column: 28, scope: !300)
!312 = !DILocation(line: 109, column: 25, scope: !300)
!313 = !DILocation(line: 109, column: 20, scope: !300)
!314 = !DILocation(line: 109, column: 36, scope: !300)
!315 = !DILocation(line: 109, column: 42, scope: !300)
!316 = !DILocation(line: 109, column: 40, scope: !300)
!317 = !DILocation(line: 109, column: 49, scope: !300)
!318 = !DILocation(line: 109, column: 18, scope: !300)
!319 = !DILocation(line: 110, column: 5, scope: !300)
!320 = !DILocalVariable(name: "off", scope: !242, file: !22, line: 112, type: !8)
!321 = !DILocation(line: 112, column: 14, scope: !242)
!322 = !DILocalVariable(name: "avail", scope: !242, file: !22, line: 113, type: !8)
!323 = !DILocation(line: 113, column: 14, scope: !242)
!324 = !DILocation(line: 114, column: 9, scope: !325)
!325 = distinct !DILexicalBlock(scope: !242, file: !22, line: 114, column: 9)
!326 = !DILocation(line: 114, column: 21, scope: !325)
!327 = !DILocation(line: 114, column: 18, scope: !325)
!328 = !DILocation(line: 115, column: 26, scope: !329)
!329 = distinct !DILexicalBlock(scope: !325, file: !22, line: 114, column: 27)
!330 = !DILocation(line: 115, column: 37, scope: !329)
!331 = !DILocation(line: 115, column: 35, scope: !329)
!332 = !DILocation(line: 115, column: 15, scope: !329)
!333 = !DILocation(line: 115, column: 13, scope: !329)
!334 = !DILocation(line: 116, column: 29, scope: !329)
!335 = !DILocation(line: 116, column: 42, scope: !329)
!336 = !DILocation(line: 116, column: 39, scope: !329)
!337 = !DILocation(line: 116, column: 49, scope: !329)
!338 = !DILocation(line: 116, column: 66, scope: !329)
!339 = !DILocation(line: 116, column: 64, scope: !329)
!340 = !DILocation(line: 116, column: 74, scope: !329)
!341 = !DILocation(line: 116, column: 72, scope: !329)
!342 = !DILocation(line: 116, column: 17, scope: !329)
!343 = !DILocation(line: 116, column: 15, scope: !329)
!344 = !DILocation(line: 117, column: 5, scope: !329)
!345 = !DILocation(line: 118, column: 25, scope: !346)
!346 = distinct !DILexicalBlock(scope: !325, file: !22, line: 117, column: 12)
!347 = !DILocation(line: 118, column: 15, scope: !346)
!348 = !DILocation(line: 118, column: 13, scope: !346)
!349 = !DILocation(line: 119, column: 29, scope: !346)
!350 = !DILocation(line: 119, column: 42, scope: !346)
!351 = !DILocation(line: 119, column: 39, scope: !346)
!352 = !DILocation(line: 119, column: 49, scope: !346)
!353 = !DILocation(line: 119, column: 56, scope: !346)
!354 = !DILocation(line: 119, column: 69, scope: !346)
!355 = !DILocation(line: 119, column: 67, scope: !346)
!356 = !DILocation(line: 119, column: 17, scope: !346)
!357 = !DILocation(line: 119, column: 15, scope: !346)
!358 = !DILocation(line: 122, column: 12, scope: !242)
!359 = !DILocation(line: 122, column: 5, scope: !242)
!360 = !DILocation(line: 122, column: 17, scope: !242)
!361 = !DILocalVariable(name: "byte", scope: !242, file: !22, line: 123, type: !116)
!362 = !DILocation(line: 123, column: 13, scope: !242)
!363 = !DILocation(line: 123, column: 27, scope: !242)
!364 = !DILocation(line: 123, column: 20, scope: !242)
!365 = !DILocation(line: 125, column: 21, scope: !242)
!366 = !DILocation(line: 125, column: 12, scope: !242)
!367 = !DILocation(line: 125, column: 37, scope: !242)
!368 = !DILocation(line: 125, column: 28, scope: !242)
!369 = !DILocation(line: 125, column: 26, scope: !242)
!370 = !DILocation(line: 125, column: 5, scope: !242)
!371 = !DILocation(line: 126, column: 1, scope: !242)
