; ModuleID = '/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_contract_harness.c'
source_filename = "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_contract_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

%struct.ring_buf = type { ptr, i16, i16, i16 }

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @verify_zephyr_ring_buf_put_ptr(i16 noundef zeroext %read_idx, i16 noundef zeroext %write_idx, i32 noundef %offset) #0 !dbg !21 {
entry:
  %retval = alloca i32, align 4
  %read_idx.addr = alloca i16, align 2
  %write_idx.addr = alloca i16, align 2
  %offset.addr = alloca i32, align 4
  %storage = alloca [64 x i8], align 16
  %rb = alloca %struct.ring_buf, align 8
  %space = alloca i32, align 4
  %cur_write = alloca i16, align 2
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  %ptr = alloca ptr, align 8
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !26, !DIExpression(), !27)
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !28, !DIExpression(), !29)
  store i32 %offset, ptr %offset.addr, align 4
    #dbg_declare(ptr %offset.addr, !30, !DIExpression(), !31)
    #dbg_declare(ptr %storage, !32, !DIExpression(), !39)
  %0 = load i16, ptr %read_idx.addr, align 2, !dbg !40
  %conv = zext i16 %0 to i32, !dbg !40
  %cmp = icmp sge i32 %conv, 128, !dbg !42
  br i1 %cmp, label %if.then, label %lor.lhs.false, !dbg !43

lor.lhs.false:                                    ; preds = %entry
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !44
  %conv2 = zext i16 %1 to i32, !dbg !44
  %cmp3 = icmp sge i32 %conv2, 128, !dbg !45
  br i1 %cmp3, label %if.then, label %if.end, !dbg !43

if.then:                                          ; preds = %lor.lhs.false, %entry
  store i32 0, ptr %retval, align 4, !dbg !46
  br label %return, !dbg !46

if.end:                                           ; preds = %lor.lhs.false
    #dbg_declare(ptr %rb, !48, !DIExpression(), !56)
  %arraydecay = getelementptr inbounds [64 x i8], ptr %storage, i64 0, i64 0, !dbg !57
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !58
  store ptr %arraydecay, ptr %buffer, align 8, !dbg !59
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !60
  store i16 64, ptr %size, align 8, !dbg !61
  %2 = load i16, ptr %read_idx.addr, align 2, !dbg !62
  %read_idx5 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 2, !dbg !63
  store i16 %2, ptr %read_idx5, align 2, !dbg !64
  %3 = load i16, ptr %write_idx.addr, align 2, !dbg !65
  %write_idx6 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 3, !dbg !66
  store i16 %3, ptr %write_idx6, align 4, !dbg !67
    #dbg_declare(ptr %space, !68, !DIExpression(), !69)
  %call = call i32 @zephyr_ring_buf_space_get(ptr noundef %rb), !dbg !70
  store i32 %call, ptr %space, align 4, !dbg !69
  %4 = load i32, ptr %offset.addr, align 4, !dbg !71
  %5 = load i32, ptr %space, align 4, !dbg !73
  %cmp7 = icmp ugt i32 %4, %5, !dbg !74
  br i1 %cmp7, label %if.then9, label %if.end10, !dbg !74

if.then9:                                         ; preds = %if.end
  store i32 0, ptr %retval, align 4, !dbg !75
  br label %return, !dbg !75

if.end10:                                         ; preds = %if.end
    #dbg_declare(ptr %cur_write, !77, !DIExpression(), !78)
  %6 = load i16, ptr %write_idx.addr, align 2, !dbg !79
  store i16 %6, ptr %cur_write, align 2, !dbg !78
  %7 = load i32, ptr %offset.addr, align 4, !dbg !80
  %cmp11 = icmp ugt i32 %7, 0, !dbg !82
  br i1 %cmp11, label %if.then13, label %if.end17, !dbg !82

if.then13:                                        ; preds = %if.end10
  %8 = load i16, ptr %cur_write, align 2, !dbg !83
  %conv14 = zext i16 %8 to i32, !dbg !85
  %9 = load i32, ptr %offset.addr, align 4, !dbg !86
  %add = add i32 %conv14, %9, !dbg !87
  %size15 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !88
  %10 = load i16, ptr %size15, align 8, !dbg !88
  %call16 = call zeroext i16 @zephyr_rb_idx_advance(i32 noundef %add, i16 noundef zeroext %10), !dbg !89
  store i16 %call16, ptr %cur_write, align 2, !dbg !90
  br label %if.end17, !dbg !91

if.end17:                                         ; preds = %if.then13, %if.end10
    #dbg_declare(ptr %off, !92, !DIExpression(), !93)
    #dbg_declare(ptr %avail, !94, !DIExpression(), !95)
  %11 = load i16, ptr %cur_write, align 2, !dbg !96
  %conv18 = zext i16 %11 to i32, !dbg !96
  %size19 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !98
  %12 = load i16, ptr %size19, align 8, !dbg !98
  %conv20 = zext i16 %12 to i32, !dbg !99
  %cmp21 = icmp sge i32 %conv18, %conv20, !dbg !100
  br i1 %cmp21, label %if.then23, label %if.else, !dbg !100

if.then23:                                        ; preds = %if.end17
  %13 = load i16, ptr %cur_write, align 2, !dbg !101
  %conv24 = zext i16 %13 to i32, !dbg !101
  %size25 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !103
  %14 = load i16, ptr %size25, align 8, !dbg !103
  %conv26 = zext i16 %14 to i32, !dbg !104
  %sub = sub nsw i32 %conv24, %conv26, !dbg !105
  %conv27 = trunc i32 %sub to i16, !dbg !101
  store i16 %conv27, ptr %off, align 2, !dbg !106
  %15 = load i16, ptr %read_idx.addr, align 2, !dbg !107
  %conv28 = zext i16 %15 to i32, !dbg !107
  %size29 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !108
  %16 = load i16, ptr %size29, align 8, !dbg !108
  %conv30 = zext i16 %16 to i32, !dbg !109
  %cmp31 = icmp sge i32 %conv28, %conv30, !dbg !110
  br i1 %cmp31, label %cond.true, label %cond.false, !dbg !107

cond.true:                                        ; preds = %if.then23
  %size33 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !111
  %17 = load i16, ptr %size33, align 8, !dbg !111
  %conv34 = zext i16 %17 to i32, !dbg !112
  br label %cond.end, !dbg !107

cond.false:                                       ; preds = %if.then23
  %18 = load i16, ptr %read_idx.addr, align 2, !dbg !113
  %conv35 = zext i16 %18 to i32, !dbg !113
  br label %cond.end, !dbg !107

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv34, %cond.true ], [ %conv35, %cond.false ], !dbg !107
  %19 = load i16, ptr %off, align 2, !dbg !114
  %conv36 = zext i16 %19 to i32, !dbg !114
  %sub37 = sub nsw i32 %cond, %conv36, !dbg !115
  %conv38 = trunc i32 %sub37 to i16, !dbg !116
  store i16 %conv38, ptr %avail, align 2, !dbg !117
  br label %if.end57, !dbg !118

if.else:                                          ; preds = %if.end17
  %20 = load i16, ptr %cur_write, align 2, !dbg !119
  store i16 %20, ptr %off, align 2, !dbg !121
  %21 = load i16, ptr %read_idx.addr, align 2, !dbg !122
  %conv39 = zext i16 %21 to i32, !dbg !122
  %size40 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !123
  %22 = load i16, ptr %size40, align 8, !dbg !123
  %conv41 = zext i16 %22 to i32, !dbg !124
  %cmp42 = icmp sge i32 %conv39, %conv41, !dbg !125
  br i1 %cmp42, label %cond.true44, label %cond.false49, !dbg !122

cond.true44:                                      ; preds = %if.else
  %23 = load i16, ptr %read_idx.addr, align 2, !dbg !126
  %conv45 = zext i16 %23 to i32, !dbg !126
  %size46 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !127
  %24 = load i16, ptr %size46, align 8, !dbg !127
  %conv47 = zext i16 %24 to i32, !dbg !128
  %sub48 = sub nsw i32 %conv45, %conv47, !dbg !129
  br label %cond.end52, !dbg !122

cond.false49:                                     ; preds = %if.else
  %size50 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !130
  %25 = load i16, ptr %size50, align 8, !dbg !130
  %conv51 = zext i16 %25 to i32, !dbg !131
  br label %cond.end52, !dbg !122

cond.end52:                                       ; preds = %cond.false49, %cond.true44
  %cond53 = phi i32 [ %sub48, %cond.true44 ], [ %conv51, %cond.false49 ], !dbg !122
  %26 = load i16, ptr %off, align 2, !dbg !132
  %conv54 = zext i16 %26 to i32, !dbg !132
  %sub55 = sub nsw i32 %cond53, %conv54, !dbg !133
  %conv56 = trunc i32 %sub55 to i16, !dbg !134
  store i16 %conv56, ptr %avail, align 2, !dbg !135
  br label %if.end57

if.end57:                                         ; preds = %cond.end52, %cond.end
    #dbg_declare(ptr %ptr, !136, !DIExpression(), !137)
  %buffer58 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !138
  %27 = load ptr, ptr %buffer58, align 8, !dbg !138
  %28 = load i16, ptr %off, align 2, !dbg !139
  %idxprom = zext i16 %28 to i64, !dbg !140
  %arrayidx = getelementptr inbounds nuw i8, ptr %27, i64 %idxprom, !dbg !140
  store ptr %arrayidx, ptr %ptr, align 8, !dbg !137
  %29 = load ptr, ptr %ptr, align 8, !dbg !141
  store i8 -86, ptr %29, align 1, !dbg !142
  %30 = load i16, ptr %avail, align 2, !dbg !143
  %conv59 = zext i16 %30 to i32, !dbg !144
  store i32 %conv59, ptr %retval, align 4, !dbg !145
  br label %return, !dbg !145

return:                                           ; preds = %if.end57, %if.then9, %if.then
  %31 = load i32, ptr %retval, align 4, !dbg !146
  ret i32 %31, !dbg !146
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @zephyr_ring_buf_space_get(ptr noundef %rb) #0 !dbg !147 {
entry:
  %rb.addr = alloca ptr, align 8
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !152, !DIExpression(), !153)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !154
  %call = call i32 @zephyr_ring_buf_capacity_get(ptr noundef %0), !dbg !155
  %1 = load ptr, ptr %rb.addr, align 8, !dbg !156
  %call1 = call i32 @zephyr_ring_buf_size_get(ptr noundef %1), !dbg !157
  %sub = sub i32 %call, %call1, !dbg !158
  ret i32 %sub, !dbg !159
}

; Function Attrs: noinline nounwind uwtable
define internal zeroext i16 @zephyr_rb_idx_advance(i32 noundef %value, i16 noundef zeroext %size) #0 !dbg !160 {
entry:
  %value.addr = alloca i32, align 4
  %size.addr = alloca i16, align 2
  %lim = alloca i32, align 4
  store i32 %value, ptr %value.addr, align 4
    #dbg_declare(ptr %value.addr, !163, !DIExpression(), !164)
  store i16 %size, ptr %size.addr, align 2
    #dbg_declare(ptr %size.addr, !165, !DIExpression(), !166)
    #dbg_declare(ptr %lim, !167, !DIExpression(), !168)
  %0 = load i16, ptr %size.addr, align 2, !dbg !169
  %conv = zext i16 %0 to i32, !dbg !170
  %mul = mul i32 2, %conv, !dbg !171
  store i32 %mul, ptr %lim, align 4, !dbg !168
  %1 = load i32, ptr %value.addr, align 4, !dbg !172
  %2 = load i32, ptr %lim, align 4, !dbg !173
  %cmp = icmp uge i32 %1, %2, !dbg !174
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !172

cond.true:                                        ; preds = %entry
  %3 = load i32, ptr %value.addr, align 4, !dbg !175
  %4 = load i32, ptr %lim, align 4, !dbg !176
  %sub = sub i32 %3, %4, !dbg !177
  br label %cond.end, !dbg !172

cond.false:                                       ; preds = %entry
  %5 = load i32, ptr %value.addr, align 4, !dbg !178
  br label %cond.end, !dbg !172

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %sub, %cond.true ], [ %5, %cond.false ], !dbg !172
  %conv2 = trunc i32 %cond to i16, !dbg !179
  ret i16 %conv2, !dbg !180
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @verify_zephyr_ring_buf_get_ptr(i16 noundef zeroext %read_idx, i16 noundef zeroext %write_idx, i32 noundef %offset) #0 !dbg !181 {
entry:
  %retval = alloca i32, align 4
  %read_idx.addr = alloca i16, align 2
  %write_idx.addr = alloca i16, align 2
  %offset.addr = alloca i32, align 4
  %storage = alloca [64 x i8], align 16
  %rb = alloca %struct.ring_buf, align 8
  %size_avail = alloca i32, align 4
  %cur_read = alloca i16, align 2
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  %ptr = alloca ptr, align 8
  %val = alloca i8, align 1
  store i16 %read_idx, ptr %read_idx.addr, align 2
    #dbg_declare(ptr %read_idx.addr, !182, !DIExpression(), !183)
  store i16 %write_idx, ptr %write_idx.addr, align 2
    #dbg_declare(ptr %write_idx.addr, !184, !DIExpression(), !185)
  store i32 %offset, ptr %offset.addr, align 4
    #dbg_declare(ptr %offset.addr, !186, !DIExpression(), !187)
    #dbg_declare(ptr %storage, !188, !DIExpression(), !189)
  %0 = load i16, ptr %read_idx.addr, align 2, !dbg !190
  %conv = zext i16 %0 to i32, !dbg !190
  %cmp = icmp sge i32 %conv, 128, !dbg !192
  br i1 %cmp, label %if.then, label %lor.lhs.false, !dbg !193

lor.lhs.false:                                    ; preds = %entry
  %1 = load i16, ptr %write_idx.addr, align 2, !dbg !194
  %conv2 = zext i16 %1 to i32, !dbg !194
  %cmp3 = icmp sge i32 %conv2, 128, !dbg !195
  br i1 %cmp3, label %if.then, label %if.end, !dbg !193

if.then:                                          ; preds = %lor.lhs.false, %entry
  store i32 0, ptr %retval, align 4, !dbg !196
  br label %return, !dbg !196

if.end:                                           ; preds = %lor.lhs.false
    #dbg_declare(ptr %rb, !198, !DIExpression(), !199)
  %arraydecay = getelementptr inbounds [64 x i8], ptr %storage, i64 0, i64 0, !dbg !200
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !201
  store ptr %arraydecay, ptr %buffer, align 8, !dbg !202
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !203
  store i16 64, ptr %size, align 8, !dbg !204
  %2 = load i16, ptr %read_idx.addr, align 2, !dbg !205
  %read_idx5 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 2, !dbg !206
  store i16 %2, ptr %read_idx5, align 2, !dbg !207
  %3 = load i16, ptr %write_idx.addr, align 2, !dbg !208
  %write_idx6 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 3, !dbg !209
  store i16 %3, ptr %write_idx6, align 4, !dbg !210
    #dbg_declare(ptr %size_avail, !211, !DIExpression(), !212)
  %call = call i32 @zephyr_ring_buf_size_get(ptr noundef %rb), !dbg !213
  store i32 %call, ptr %size_avail, align 4, !dbg !212
  %4 = load i32, ptr %offset.addr, align 4, !dbg !214
  %5 = load i32, ptr %size_avail, align 4, !dbg !216
  %cmp7 = icmp ugt i32 %4, %5, !dbg !217
  br i1 %cmp7, label %if.then9, label %if.end10, !dbg !217

if.then9:                                         ; preds = %if.end
  store i32 0, ptr %retval, align 4, !dbg !218
  br label %return, !dbg !218

if.end10:                                         ; preds = %if.end
    #dbg_declare(ptr %cur_read, !220, !DIExpression(), !221)
  %6 = load i16, ptr %read_idx.addr, align 2, !dbg !222
  store i16 %6, ptr %cur_read, align 2, !dbg !221
  %7 = load i32, ptr %offset.addr, align 4, !dbg !223
  %cmp11 = icmp ugt i32 %7, 0, !dbg !225
  br i1 %cmp11, label %if.then13, label %if.end17, !dbg !225

if.then13:                                        ; preds = %if.end10
  %8 = load i16, ptr %cur_read, align 2, !dbg !226
  %conv14 = zext i16 %8 to i32, !dbg !228
  %9 = load i32, ptr %offset.addr, align 4, !dbg !229
  %add = add i32 %conv14, %9, !dbg !230
  %size15 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !231
  %10 = load i16, ptr %size15, align 8, !dbg !231
  %call16 = call zeroext i16 @zephyr_rb_idx_advance(i32 noundef %add, i16 noundef zeroext %10), !dbg !232
  store i16 %call16, ptr %cur_read, align 2, !dbg !233
  br label %if.end17, !dbg !234

if.end17:                                         ; preds = %if.then13, %if.end10
    #dbg_declare(ptr %off, !235, !DIExpression(), !236)
    #dbg_declare(ptr %avail, !237, !DIExpression(), !238)
  %11 = load i16, ptr %cur_read, align 2, !dbg !239
  %conv18 = zext i16 %11 to i32, !dbg !239
  %size19 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !241
  %12 = load i16, ptr %size19, align 8, !dbg !241
  %conv20 = zext i16 %12 to i32, !dbg !242
  %cmp21 = icmp sge i32 %conv18, %conv20, !dbg !243
  br i1 %cmp21, label %if.then23, label %if.else, !dbg !243

if.then23:                                        ; preds = %if.end17
  %13 = load i16, ptr %cur_read, align 2, !dbg !244
  %conv24 = zext i16 %13 to i32, !dbg !244
  %size25 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !246
  %14 = load i16, ptr %size25, align 8, !dbg !246
  %conv26 = zext i16 %14 to i32, !dbg !247
  %sub = sub nsw i32 %conv24, %conv26, !dbg !248
  %conv27 = trunc i32 %sub to i16, !dbg !244
  store i16 %conv27, ptr %off, align 2, !dbg !249
  %15 = load i16, ptr %write_idx.addr, align 2, !dbg !250
  %conv28 = zext i16 %15 to i32, !dbg !250
  %size29 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !251
  %16 = load i16, ptr %size29, align 8, !dbg !251
  %conv30 = zext i16 %16 to i32, !dbg !252
  %cmp31 = icmp sge i32 %conv28, %conv30, !dbg !253
  br i1 %cmp31, label %cond.true, label %cond.false, !dbg !250

cond.true:                                        ; preds = %if.then23
  %17 = load i16, ptr %write_idx.addr, align 2, !dbg !254
  %conv33 = zext i16 %17 to i32, !dbg !254
  br label %cond.end, !dbg !250

cond.false:                                       ; preds = %if.then23
  %size34 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !255
  %18 = load i16, ptr %size34, align 8, !dbg !255
  %conv35 = zext i16 %18 to i32, !dbg !256
  %mul = mul i32 2, %conv35, !dbg !257
  br label %cond.end, !dbg !250

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv33, %cond.true ], [ %mul, %cond.false ], !dbg !250
  %19 = load i16, ptr %cur_read, align 2, !dbg !258
  %conv36 = zext i16 %19 to i32, !dbg !258
  %sub37 = sub i32 %cond, %conv36, !dbg !259
  %conv38 = trunc i32 %sub37 to i16, !dbg !260
  store i16 %conv38, ptr %avail, align 2, !dbg !261
  br label %if.end54, !dbg !262

if.else:                                          ; preds = %if.end17
  %20 = load i16, ptr %cur_read, align 2, !dbg !263
  store i16 %20, ptr %off, align 2, !dbg !265
  %21 = load i16, ptr %write_idx.addr, align 2, !dbg !266
  %conv39 = zext i16 %21 to i32, !dbg !266
  %size40 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !267
  %22 = load i16, ptr %size40, align 8, !dbg !267
  %conv41 = zext i16 %22 to i32, !dbg !268
  %cmp42 = icmp sge i32 %conv39, %conv41, !dbg !269
  br i1 %cmp42, label %cond.true44, label %cond.false47, !dbg !266

cond.true44:                                      ; preds = %if.else
  %size45 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !270
  %23 = load i16, ptr %size45, align 8, !dbg !270
  %conv46 = zext i16 %23 to i32, !dbg !271
  br label %cond.end49, !dbg !266

cond.false47:                                     ; preds = %if.else
  %24 = load i16, ptr %write_idx.addr, align 2, !dbg !272
  %conv48 = zext i16 %24 to i32, !dbg !272
  br label %cond.end49, !dbg !266

cond.end49:                                       ; preds = %cond.false47, %cond.true44
  %cond50 = phi i32 [ %conv46, %cond.true44 ], [ %conv48, %cond.false47 ], !dbg !266
  %25 = load i16, ptr %cur_read, align 2, !dbg !273
  %conv51 = zext i16 %25 to i32, !dbg !273
  %sub52 = sub nsw i32 %cond50, %conv51, !dbg !274
  %conv53 = trunc i32 %sub52 to i16, !dbg !275
  store i16 %conv53, ptr %avail, align 2, !dbg !276
  br label %if.end54

if.end54:                                         ; preds = %cond.end49, %cond.end
    #dbg_declare(ptr %ptr, !277, !DIExpression(), !278)
  %buffer55 = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !279
  %26 = load ptr, ptr %buffer55, align 8, !dbg !279
  %27 = load i16, ptr %off, align 2, !dbg !280
  %idxprom = zext i16 %27 to i64, !dbg !281
  %arrayidx = getelementptr inbounds nuw i8, ptr %26, i64 %idxprom, !dbg !281
  store ptr %arrayidx, ptr %ptr, align 8, !dbg !278
    #dbg_declare(ptr %val, !282, !DIExpression(), !283)
  %28 = load ptr, ptr %ptr, align 8, !dbg !284
  %29 = load i8, ptr %28, align 1, !dbg !285
  store i8 %29, ptr %val, align 1, !dbg !283
  %30 = load i8, ptr %val, align 1, !dbg !286
  %conv56 = zext i8 %30 to i32, !dbg !287
  %31 = load i16, ptr %avail, align 2, !dbg !288
  %conv57 = zext i16 %31 to i32, !dbg !289
  %add58 = add nsw i32 %conv56, %conv57, !dbg !290
  store i32 %add58, ptr %retval, align 4, !dbg !291
  br label %return, !dbg !291

return:                                           ; preds = %if.end54, %if.then9, %if.then
  %32 = load i32, ptr %retval, align 4, !dbg !292
  ret i32 %32, !dbg !292
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @zephyr_ring_buf_size_get(ptr noundef %rb) #0 !dbg !293 {
entry:
  %rb.addr = alloca ptr, align 8
  %write_idx = alloca i16, align 2
  %read_idx = alloca i16, align 2
  %occ = alloca i16, align 2
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !294, !DIExpression(), !295)
    #dbg_declare(ptr %write_idx, !296, !DIExpression(), !297)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !298
  %write_idx1 = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 3, !dbg !299
  %1 = load i16, ptr %write_idx1, align 4, !dbg !299
  store i16 %1, ptr %write_idx, align 2, !dbg !297
    #dbg_declare(ptr %read_idx, !300, !DIExpression(), !301)
  %2 = load ptr, ptr %rb.addr, align 8, !dbg !302
  %read_idx2 = getelementptr inbounds nuw %struct.ring_buf, ptr %2, i32 0, i32 2, !dbg !303
  %3 = load i16, ptr %read_idx2, align 2, !dbg !303
  store i16 %3, ptr %read_idx, align 2, !dbg !301
    #dbg_declare(ptr %occ, !304, !DIExpression(), !305)
  %4 = load i16, ptr %write_idx, align 2, !dbg !306
  %conv = zext i16 %4 to i32, !dbg !306
  %5 = load i16, ptr %read_idx, align 2, !dbg !307
  %conv3 = zext i16 %5 to i32, !dbg !307
  %sub = sub nsw i32 %conv, %conv3, !dbg !308
  %conv4 = trunc i32 %sub to i16, !dbg !306
  store i16 %conv4, ptr %occ, align 2, !dbg !305
  %6 = load i16, ptr %write_idx, align 2, !dbg !309
  %conv5 = zext i16 %6 to i32, !dbg !309
  %7 = load i16, ptr %read_idx, align 2, !dbg !311
  %conv6 = zext i16 %7 to i32, !dbg !311
  %cmp = icmp slt i32 %conv5, %conv6, !dbg !312
  br i1 %cmp, label %if.then, label %if.end, !dbg !312

if.then:                                          ; preds = %entry
  %8 = load ptr, ptr %rb.addr, align 8, !dbg !313
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %8, i32 0, i32 1, !dbg !315
  %9 = load i16, ptr %size, align 8, !dbg !315
  %conv8 = zext i16 %9 to i32, !dbg !313
  %mul = mul i32 2, %conv8, !dbg !316
  %10 = load i16, ptr %occ, align 2, !dbg !317
  %conv9 = zext i16 %10 to i32, !dbg !317
  %add = add i32 %conv9, %mul, !dbg !317
  %conv10 = trunc i32 %add to i16, !dbg !317
  store i16 %conv10, ptr %occ, align 2, !dbg !317
  br label %if.end, !dbg !318

if.end:                                           ; preds = %if.then, %entry
  %11 = load i16, ptr %occ, align 2, !dbg !319
  %conv11 = zext i16 %11 to i32, !dbg !319
  ret i32 %conv11, !dbg !320
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @zephyr_ring_buf_capacity_get(ptr noundef %rb) #0 !dbg !321 {
entry:
  %rb.addr = alloca ptr, align 8
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !322, !DIExpression(), !323)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !324
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 1, !dbg !325
  %1 = load i16, ptr %size, align 8, !dbg !325
  %conv = zext i16 %1 to i32, !dbg !324
  ret i32 %conv, !dbg !326
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!15, !16, !17, !18, !19}
!llvm.ident = !{!20}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/zephyr/harnesses/zephyr_rb_contract_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "9d3053d9702cb41d96c9e8e29ae346bf")
!2 = !{!3, !8, !12}
!3 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !4, line: 26, baseType: !5)
!4 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!5 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !6, line: 42, baseType: !7)
!6 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!7 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!8 = !DIDerivedType(tag: DW_TAG_typedef, name: "int32_t", file: !9, line: 26, baseType: !10)
!9 = !DIFile(filename: "/usr/include/bits/stdint-intn.h", directory: "", checksumkind: CSK_MD5, checksum: "10d5fe006d042c979d10252beb26dc83")
!10 = !DIDerivedType(tag: DW_TAG_typedef, name: "__int32_t", file: !6, line: 41, baseType: !11)
!11 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!12 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !4, line: 25, baseType: !13)
!13 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !6, line: 40, baseType: !14)
!14 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!15 = !{i32 7, !"Dwarf Version", i32 5}
!16 = !{i32 2, !"Debug Info Version", i32 3}
!17 = !{i32 1, !"wchar_size", i32 4}
!18 = !{i32 7, !"uwtable", i32 2}
!19 = !{i32 7, !"frame-pointer", i32 2}
!20 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!21 = distinct !DISubprogram(name: "verify_zephyr_ring_buf_put_ptr", scope: !22, file: !22, line: 39, type: !23, scopeLine: 39, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!22 = !DIFile(filename: "upstream_targets/zephyr/harnesses/zephyr_rb_contract_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "9d3053d9702cb41d96c9e8e29ae346bf")
!23 = !DISubroutineType(types: !24)
!24 = !{!8, !12, !12, !3}
!25 = !{}
!26 = !DILocalVariable(name: "read_idx", arg: 1, scope: !21, file: !22, line: 39, type: !12)
!27 = !DILocation(line: 39, column: 49, scope: !21)
!28 = !DILocalVariable(name: "write_idx", arg: 2, scope: !21, file: !22, line: 39, type: !12)
!29 = !DILocation(line: 39, column: 68, scope: !21)
!30 = !DILocalVariable(name: "offset", arg: 3, scope: !21, file: !22, line: 39, type: !3)
!31 = !DILocation(line: 39, column: 88, scope: !21)
!32 = !DILocalVariable(name: "storage", scope: !21, file: !22, line: 40, type: !33)
!33 = !DICompositeType(tag: DW_TAG_array_type, baseType: !34, size: 512, elements: !37)
!34 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint8_t", file: !4, line: 24, baseType: !35)
!35 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint8_t", file: !6, line: 38, baseType: !36)
!36 = !DIBasicType(name: "unsigned char", size: 8, encoding: DW_ATE_unsigned_char)
!37 = !{!38}
!38 = !DISubrange(count: 64)
!39 = !DILocation(line: 40, column: 13, scope: !21)
!40 = !DILocation(line: 41, column: 9, scope: !41)
!41 = distinct !DILexicalBlock(scope: !21, file: !22, line: 41, column: 9)
!42 = !DILocation(line: 41, column: 18, scope: !41)
!43 = !DILocation(line: 41, column: 42, scope: !41)
!44 = !DILocation(line: 41, column: 45, scope: !41)
!45 = !DILocation(line: 41, column: 55, scope: !41)
!46 = !DILocation(line: 42, column: 9, scope: !47)
!47 = distinct !DILexicalBlock(scope: !41, file: !22, line: 41, column: 80)
!48 = !DILocalVariable(name: "rb", scope: !21, file: !22, line: 45, type: !49)
!49 = distinct !DICompositeType(tag: DW_TAG_structure_type, name: "ring_buf", file: !22, line: 7, size: 128, elements: !50)
!50 = !{!51, !53, !54, !55}
!51 = !DIDerivedType(tag: DW_TAG_member, name: "buffer", scope: !49, file: !22, line: 8, baseType: !52, size: 64)
!52 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !34, size: 64)
!53 = !DIDerivedType(tag: DW_TAG_member, name: "size", scope: !49, file: !22, line: 9, baseType: !12, size: 16, offset: 64)
!54 = !DIDerivedType(tag: DW_TAG_member, name: "read_idx", scope: !49, file: !22, line: 10, baseType: !12, size: 16, offset: 80)
!55 = !DIDerivedType(tag: DW_TAG_member, name: "write_idx", scope: !49, file: !22, line: 11, baseType: !12, size: 16, offset: 96)
!56 = !DILocation(line: 45, column: 21, scope: !21)
!57 = !DILocation(line: 46, column: 17, scope: !21)
!58 = !DILocation(line: 46, column: 8, scope: !21)
!59 = !DILocation(line: 46, column: 15, scope: !21)
!60 = !DILocation(line: 47, column: 8, scope: !21)
!61 = !DILocation(line: 47, column: 13, scope: !21)
!62 = !DILocation(line: 48, column: 19, scope: !21)
!63 = !DILocation(line: 48, column: 8, scope: !21)
!64 = !DILocation(line: 48, column: 17, scope: !21)
!65 = !DILocation(line: 49, column: 20, scope: !21)
!66 = !DILocation(line: 49, column: 8, scope: !21)
!67 = !DILocation(line: 49, column: 18, scope: !21)
!68 = !DILocalVariable(name: "space", scope: !21, file: !22, line: 51, type: !3)
!69 = !DILocation(line: 51, column: 14, scope: !21)
!70 = !DILocation(line: 51, column: 22, scope: !21)
!71 = !DILocation(line: 52, column: 9, scope: !72)
!72 = distinct !DILexicalBlock(scope: !21, file: !22, line: 52, column: 9)
!73 = !DILocation(line: 52, column: 18, scope: !72)
!74 = !DILocation(line: 52, column: 16, scope: !72)
!75 = !DILocation(line: 53, column: 9, scope: !76)
!76 = distinct !DILexicalBlock(scope: !72, file: !22, line: 52, column: 25)
!77 = !DILocalVariable(name: "cur_write", scope: !21, file: !22, line: 56, type: !12)
!78 = !DILocation(line: 56, column: 14, scope: !21)
!79 = !DILocation(line: 56, column: 26, scope: !21)
!80 = !DILocation(line: 57, column: 9, scope: !81)
!81 = distinct !DILexicalBlock(scope: !21, file: !22, line: 57, column: 9)
!82 = !DILocation(line: 57, column: 16, scope: !81)
!83 = !DILocation(line: 58, column: 53, scope: !84)
!84 = distinct !DILexicalBlock(scope: !81, file: !22, line: 57, column: 21)
!85 = !DILocation(line: 58, column: 43, scope: !84)
!86 = !DILocation(line: 58, column: 65, scope: !84)
!87 = !DILocation(line: 58, column: 63, scope: !84)
!88 = !DILocation(line: 58, column: 76, scope: !84)
!89 = !DILocation(line: 58, column: 21, scope: !84)
!90 = !DILocation(line: 58, column: 19, scope: !84)
!91 = !DILocation(line: 59, column: 5, scope: !84)
!92 = !DILocalVariable(name: "off", scope: !21, file: !22, line: 61, type: !12)
!93 = !DILocation(line: 61, column: 14, scope: !21)
!94 = !DILocalVariable(name: "avail", scope: !21, file: !22, line: 61, type: !12)
!95 = !DILocation(line: 61, column: 19, scope: !21)
!96 = !DILocation(line: 62, column: 9, scope: !97)
!97 = distinct !DILexicalBlock(scope: !21, file: !22, line: 62, column: 9)
!98 = !DILocation(line: 62, column: 25, scope: !97)
!99 = !DILocation(line: 62, column: 22, scope: !97)
!100 = !DILocation(line: 62, column: 19, scope: !97)
!101 = !DILocation(line: 63, column: 15, scope: !102)
!102 = distinct !DILexicalBlock(scope: !97, file: !22, line: 62, column: 31)
!103 = !DILocation(line: 63, column: 30, scope: !102)
!104 = !DILocation(line: 63, column: 27, scope: !102)
!105 = !DILocation(line: 63, column: 25, scope: !102)
!106 = !DILocation(line: 63, column: 13, scope: !102)
!107 = !DILocation(line: 64, column: 18, scope: !102)
!108 = !DILocation(line: 64, column: 33, scope: !102)
!109 = !DILocation(line: 64, column: 30, scope: !102)
!110 = !DILocation(line: 64, column: 27, scope: !102)
!111 = !DILocation(line: 64, column: 43, scope: !102)
!112 = !DILocation(line: 64, column: 40, scope: !102)
!113 = !DILocation(line: 64, column: 50, scope: !102)
!114 = !DILocation(line: 64, column: 62, scope: !102)
!115 = !DILocation(line: 64, column: 60, scope: !102)
!116 = !DILocation(line: 64, column: 17, scope: !102)
!117 = !DILocation(line: 64, column: 15, scope: !102)
!118 = !DILocation(line: 65, column: 5, scope: !102)
!119 = !DILocation(line: 66, column: 15, scope: !120)
!120 = distinct !DILexicalBlock(scope: !97, file: !22, line: 65, column: 12)
!121 = !DILocation(line: 66, column: 13, scope: !120)
!122 = !DILocation(line: 67, column: 18, scope: !120)
!123 = !DILocation(line: 67, column: 33, scope: !120)
!124 = !DILocation(line: 67, column: 30, scope: !120)
!125 = !DILocation(line: 67, column: 27, scope: !120)
!126 = !DILocation(line: 67, column: 40, scope: !120)
!127 = !DILocation(line: 67, column: 54, scope: !120)
!128 = !DILocation(line: 67, column: 51, scope: !120)
!129 = !DILocation(line: 67, column: 49, scope: !120)
!130 = !DILocation(line: 67, column: 64, scope: !120)
!131 = !DILocation(line: 67, column: 61, scope: !120)
!132 = !DILocation(line: 67, column: 72, scope: !120)
!133 = !DILocation(line: 67, column: 70, scope: !120)
!134 = !DILocation(line: 67, column: 17, scope: !120)
!135 = !DILocation(line: 67, column: 15, scope: !120)
!136 = !DILocalVariable(name: "ptr", scope: !21, file: !22, line: 71, type: !52)
!137 = !DILocation(line: 71, column: 14, scope: !21)
!138 = !DILocation(line: 71, column: 24, scope: !21)
!139 = !DILocation(line: 71, column: 31, scope: !21)
!140 = !DILocation(line: 71, column: 21, scope: !21)
!141 = !DILocation(line: 72, column: 6, scope: !21)
!142 = !DILocation(line: 72, column: 10, scope: !21)
!143 = !DILocation(line: 74, column: 21, scope: !21)
!144 = !DILocation(line: 74, column: 12, scope: !21)
!145 = !DILocation(line: 74, column: 5, scope: !21)
!146 = !DILocation(line: 75, column: 1, scope: !21)
!147 = distinct !DISubprogram(name: "zephyr_ring_buf_space_get", scope: !22, file: !22, line: 33, type: !148, scopeLine: 33, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !25)
!148 = !DISubroutineType(types: !149)
!149 = !{!3, !150}
!150 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !151, size: 64)
!151 = !DIDerivedType(tag: DW_TAG_const_type, baseType: !49)
!152 = !DILocalVariable(name: "rb", arg: 1, scope: !147, file: !22, line: 33, type: !150)
!153 = !DILocation(line: 33, column: 73, scope: !147)
!154 = !DILocation(line: 34, column: 41, scope: !147)
!155 = !DILocation(line: 34, column: 12, scope: !147)
!156 = !DILocation(line: 34, column: 72, scope: !147)
!157 = !DILocation(line: 34, column: 47, scope: !147)
!158 = !DILocation(line: 34, column: 45, scope: !147)
!159 = !DILocation(line: 34, column: 5, scope: !147)
!160 = distinct !DISubprogram(name: "zephyr_rb_idx_advance", scope: !22, file: !22, line: 14, type: !161, scopeLine: 14, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !25)
!161 = !DISubroutineType(types: !162)
!162 = !{!12, !3, !12}
!163 = !DILocalVariable(name: "value", arg: 1, scope: !160, file: !22, line: 14, type: !3)
!164 = !DILocation(line: 14, column: 55, scope: !160)
!165 = !DILocalVariable(name: "size", arg: 2, scope: !160, file: !22, line: 14, type: !12)
!166 = !DILocation(line: 14, column: 71, scope: !160)
!167 = !DILocalVariable(name: "lim", scope: !160, file: !22, line: 15, type: !3)
!168 = !DILocation(line: 15, column: 14, scope: !160)
!169 = !DILocation(line: 15, column: 35, scope: !160)
!170 = !DILocation(line: 15, column: 25, scope: !160)
!171 = !DILocation(line: 15, column: 23, scope: !160)
!172 = !DILocation(line: 16, column: 23, scope: !160)
!173 = !DILocation(line: 16, column: 32, scope: !160)
!174 = !DILocation(line: 16, column: 29, scope: !160)
!175 = !DILocation(line: 16, column: 38, scope: !160)
!176 = !DILocation(line: 16, column: 46, scope: !160)
!177 = !DILocation(line: 16, column: 44, scope: !160)
!178 = !DILocation(line: 16, column: 52, scope: !160)
!179 = !DILocation(line: 16, column: 12, scope: !160)
!180 = !DILocation(line: 16, column: 5, scope: !160)
!181 = distinct !DISubprogram(name: "verify_zephyr_ring_buf_get_ptr", scope: !22, file: !22, line: 79, type: !23, scopeLine: 79, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !25)
!182 = !DILocalVariable(name: "read_idx", arg: 1, scope: !181, file: !22, line: 79, type: !12)
!183 = !DILocation(line: 79, column: 49, scope: !181)
!184 = !DILocalVariable(name: "write_idx", arg: 2, scope: !181, file: !22, line: 79, type: !12)
!185 = !DILocation(line: 79, column: 68, scope: !181)
!186 = !DILocalVariable(name: "offset", arg: 3, scope: !181, file: !22, line: 79, type: !3)
!187 = !DILocation(line: 79, column: 88, scope: !181)
!188 = !DILocalVariable(name: "storage", scope: !181, file: !22, line: 80, type: !33)
!189 = !DILocation(line: 80, column: 13, scope: !181)
!190 = !DILocation(line: 81, column: 9, scope: !191)
!191 = distinct !DILexicalBlock(scope: !181, file: !22, line: 81, column: 9)
!192 = !DILocation(line: 81, column: 18, scope: !191)
!193 = !DILocation(line: 81, column: 42, scope: !191)
!194 = !DILocation(line: 81, column: 45, scope: !191)
!195 = !DILocation(line: 81, column: 55, scope: !191)
!196 = !DILocation(line: 82, column: 9, scope: !197)
!197 = distinct !DILexicalBlock(scope: !191, file: !22, line: 81, column: 80)
!198 = !DILocalVariable(name: "rb", scope: !181, file: !22, line: 85, type: !49)
!199 = !DILocation(line: 85, column: 21, scope: !181)
!200 = !DILocation(line: 86, column: 17, scope: !181)
!201 = !DILocation(line: 86, column: 8, scope: !181)
!202 = !DILocation(line: 86, column: 15, scope: !181)
!203 = !DILocation(line: 87, column: 8, scope: !181)
!204 = !DILocation(line: 87, column: 13, scope: !181)
!205 = !DILocation(line: 88, column: 19, scope: !181)
!206 = !DILocation(line: 88, column: 8, scope: !181)
!207 = !DILocation(line: 88, column: 17, scope: !181)
!208 = !DILocation(line: 89, column: 20, scope: !181)
!209 = !DILocation(line: 89, column: 8, scope: !181)
!210 = !DILocation(line: 89, column: 18, scope: !181)
!211 = !DILocalVariable(name: "size_avail", scope: !181, file: !22, line: 91, type: !3)
!212 = !DILocation(line: 91, column: 14, scope: !181)
!213 = !DILocation(line: 91, column: 27, scope: !181)
!214 = !DILocation(line: 92, column: 9, scope: !215)
!215 = distinct !DILexicalBlock(scope: !181, file: !22, line: 92, column: 9)
!216 = !DILocation(line: 92, column: 18, scope: !215)
!217 = !DILocation(line: 92, column: 16, scope: !215)
!218 = !DILocation(line: 93, column: 9, scope: !219)
!219 = distinct !DILexicalBlock(scope: !215, file: !22, line: 92, column: 30)
!220 = !DILocalVariable(name: "cur_read", scope: !181, file: !22, line: 96, type: !12)
!221 = !DILocation(line: 96, column: 14, scope: !181)
!222 = !DILocation(line: 96, column: 25, scope: !181)
!223 = !DILocation(line: 97, column: 9, scope: !224)
!224 = distinct !DILexicalBlock(scope: !181, file: !22, line: 97, column: 9)
!225 = !DILocation(line: 97, column: 16, scope: !224)
!226 = !DILocation(line: 98, column: 52, scope: !227)
!227 = distinct !DILexicalBlock(scope: !224, file: !22, line: 97, column: 21)
!228 = !DILocation(line: 98, column: 42, scope: !227)
!229 = !DILocation(line: 98, column: 63, scope: !227)
!230 = !DILocation(line: 98, column: 61, scope: !227)
!231 = !DILocation(line: 98, column: 74, scope: !227)
!232 = !DILocation(line: 98, column: 20, scope: !227)
!233 = !DILocation(line: 98, column: 18, scope: !227)
!234 = !DILocation(line: 99, column: 5, scope: !227)
!235 = !DILocalVariable(name: "off", scope: !181, file: !22, line: 101, type: !12)
!236 = !DILocation(line: 101, column: 14, scope: !181)
!237 = !DILocalVariable(name: "avail", scope: !181, file: !22, line: 101, type: !12)
!238 = !DILocation(line: 101, column: 19, scope: !181)
!239 = !DILocation(line: 102, column: 9, scope: !240)
!240 = distinct !DILexicalBlock(scope: !181, file: !22, line: 102, column: 9)
!241 = !DILocation(line: 102, column: 24, scope: !240)
!242 = !DILocation(line: 102, column: 21, scope: !240)
!243 = !DILocation(line: 102, column: 18, scope: !240)
!244 = !DILocation(line: 103, column: 15, scope: !245)
!245 = distinct !DILexicalBlock(scope: !240, file: !22, line: 102, column: 30)
!246 = !DILocation(line: 103, column: 29, scope: !245)
!247 = !DILocation(line: 103, column: 26, scope: !245)
!248 = !DILocation(line: 103, column: 24, scope: !245)
!249 = !DILocation(line: 103, column: 13, scope: !245)
!250 = !DILocation(line: 104, column: 18, scope: !245)
!251 = !DILocation(line: 104, column: 34, scope: !245)
!252 = !DILocation(line: 104, column: 31, scope: !245)
!253 = !DILocation(line: 104, column: 28, scope: !245)
!254 = !DILocation(line: 104, column: 41, scope: !245)
!255 = !DILocation(line: 104, column: 61, scope: !245)
!256 = !DILocation(line: 104, column: 58, scope: !245)
!257 = !DILocation(line: 104, column: 56, scope: !245)
!258 = !DILocation(line: 104, column: 69, scope: !245)
!259 = !DILocation(line: 104, column: 67, scope: !245)
!260 = !DILocation(line: 104, column: 17, scope: !245)
!261 = !DILocation(line: 104, column: 15, scope: !245)
!262 = !DILocation(line: 105, column: 5, scope: !245)
!263 = !DILocation(line: 106, column: 15, scope: !264)
!264 = distinct !DILexicalBlock(scope: !240, file: !22, line: 105, column: 12)
!265 = !DILocation(line: 106, column: 13, scope: !264)
!266 = !DILocation(line: 107, column: 18, scope: !264)
!267 = !DILocation(line: 107, column: 34, scope: !264)
!268 = !DILocation(line: 107, column: 31, scope: !264)
!269 = !DILocation(line: 107, column: 28, scope: !264)
!270 = !DILocation(line: 107, column: 44, scope: !264)
!271 = !DILocation(line: 107, column: 41, scope: !264)
!272 = !DILocation(line: 107, column: 51, scope: !264)
!273 = !DILocation(line: 107, column: 64, scope: !264)
!274 = !DILocation(line: 107, column: 62, scope: !264)
!275 = !DILocation(line: 107, column: 17, scope: !264)
!276 = !DILocation(line: 107, column: 15, scope: !264)
!277 = !DILocalVariable(name: "ptr", scope: !181, file: !22, line: 110, type: !52)
!278 = !DILocation(line: 110, column: 14, scope: !181)
!279 = !DILocation(line: 110, column: 24, scope: !181)
!280 = !DILocation(line: 110, column: 31, scope: !181)
!281 = !DILocation(line: 110, column: 21, scope: !181)
!282 = !DILocalVariable(name: "val", scope: !181, file: !22, line: 111, type: !34)
!283 = !DILocation(line: 111, column: 13, scope: !181)
!284 = !DILocation(line: 111, column: 20, scope: !181)
!285 = !DILocation(line: 111, column: 19, scope: !181)
!286 = !DILocation(line: 113, column: 21, scope: !181)
!287 = !DILocation(line: 113, column: 12, scope: !181)
!288 = !DILocation(line: 113, column: 36, scope: !181)
!289 = !DILocation(line: 113, column: 27, scope: !181)
!290 = !DILocation(line: 113, column: 25, scope: !181)
!291 = !DILocation(line: 113, column: 5, scope: !181)
!292 = !DILocation(line: 114, column: 1, scope: !181)
!293 = distinct !DISubprogram(name: "zephyr_ring_buf_size_get", scope: !22, file: !22, line: 23, type: !148, scopeLine: 23, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !25)
!294 = !DILocalVariable(name: "rb", arg: 1, scope: !293, file: !22, line: 23, type: !150)
!295 = !DILocation(line: 23, column: 72, scope: !293)
!296 = !DILocalVariable(name: "write_idx", scope: !293, file: !22, line: 24, type: !12)
!297 = !DILocation(line: 24, column: 14, scope: !293)
!298 = !DILocation(line: 24, column: 26, scope: !293)
!299 = !DILocation(line: 24, column: 30, scope: !293)
!300 = !DILocalVariable(name: "read_idx", scope: !293, file: !22, line: 25, type: !12)
!301 = !DILocation(line: 25, column: 14, scope: !293)
!302 = !DILocation(line: 25, column: 25, scope: !293)
!303 = !DILocation(line: 25, column: 29, scope: !293)
!304 = !DILocalVariable(name: "occ", scope: !293, file: !22, line: 26, type: !12)
!305 = !DILocation(line: 26, column: 14, scope: !293)
!306 = !DILocation(line: 26, column: 20, scope: !293)
!307 = !DILocation(line: 26, column: 32, scope: !293)
!308 = !DILocation(line: 26, column: 30, scope: !293)
!309 = !DILocation(line: 27, column: 9, scope: !310)
!310 = distinct !DILexicalBlock(scope: !293, file: !22, line: 27, column: 9)
!311 = !DILocation(line: 27, column: 21, scope: !310)
!312 = !DILocation(line: 27, column: 19, scope: !310)
!313 = !DILocation(line: 28, column: 21, scope: !314)
!314 = distinct !DILexicalBlock(scope: !310, file: !22, line: 27, column: 31)
!315 = !DILocation(line: 28, column: 25, scope: !314)
!316 = !DILocation(line: 28, column: 19, scope: !314)
!317 = !DILocation(line: 28, column: 13, scope: !314)
!318 = !DILocation(line: 29, column: 5, scope: !314)
!319 = !DILocation(line: 30, column: 12, scope: !293)
!320 = !DILocation(line: 30, column: 5, scope: !293)
!321 = distinct !DISubprogram(name: "zephyr_ring_buf_capacity_get", scope: !22, file: !22, line: 19, type: !148, scopeLine: 19, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !25)
!322 = !DILocalVariable(name: "rb", arg: 1, scope: !321, file: !22, line: 19, type: !150)
!323 = !DILocation(line: 19, column: 76, scope: !321)
!324 = !DILocation(line: 20, column: 12, scope: !321)
!325 = !DILocation(line: 20, column: 16, scope: !321)
!326 = !DILocation(line: 20, column: 5, scope: !321)
