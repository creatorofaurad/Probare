; ModuleID = '/home/charles/upstream_targets/zephyr/harnesses/ring_buffer_harness.c'
source_filename = "/home/charles/upstream_targets/zephyr/harnesses/ring_buffer_harness.c"
target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-redhat-linux-gnu"

%struct.ring_buf = type { ptr, i16, i16, i16 }

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @verify_ring_buf_put(i16 noundef zeroext %initial_read, i16 noundef zeroext %initial_write, i32 noundef %put_len) #0 !dbg !19 {
entry:
  %retval = alloca i32, align 4
  %initial_read.addr = alloca i16, align 2
  %initial_write.addr = alloca i16, align 2
  %put_len.addr = alloca i32, align 4
  %storage = alloca [64 x i8], align 16
  %input_payload = alloca [64 x i8], align 16
  %rb = alloca %struct.ring_buf, align 8
  store i16 %initial_read, ptr %initial_read.addr, align 2
    #dbg_declare(ptr %initial_read.addr, !27, !DIExpression(), !28)
  store i16 %initial_write, ptr %initial_write.addr, align 2
    #dbg_declare(ptr %initial_write.addr, !29, !DIExpression(), !30)
  store i32 %put_len, ptr %put_len.addr, align 4
    #dbg_declare(ptr %put_len.addr, !31, !DIExpression(), !32)
    #dbg_declare(ptr %storage, !33, !DIExpression(), !40)
    #dbg_declare(ptr %input_payload, !41, !DIExpression(), !42)
  %0 = load i16, ptr %initial_read.addr, align 2, !dbg !43
  %conv = zext i16 %0 to i32, !dbg !43
  %cmp = icmp sge i32 %conv, 128, !dbg !45
  br i1 %cmp, label %if.then, label %lor.lhs.false, !dbg !46

lor.lhs.false:                                    ; preds = %entry
  %1 = load i16, ptr %initial_write.addr, align 2, !dbg !47
  %conv2 = zext i16 %1 to i32, !dbg !47
  %cmp3 = icmp sge i32 %conv2, 128, !dbg !48
  br i1 %cmp3, label %if.then, label %if.end, !dbg !46

if.then:                                          ; preds = %lor.lhs.false, %entry
  store i32 0, ptr %retval, align 4, !dbg !49
  br label %return, !dbg !49

if.end:                                           ; preds = %lor.lhs.false
  %2 = load i32, ptr %put_len.addr, align 4, !dbg !51
  %cmp5 = icmp ugt i32 %2, 64, !dbg !53
  br i1 %cmp5, label %if.then7, label %if.end8, !dbg !53

if.then7:                                         ; preds = %if.end
  store i32 0, ptr %retval, align 4, !dbg !54
  br label %return, !dbg !54

if.end8:                                          ; preds = %if.end
    #dbg_declare(ptr %rb, !56, !DIExpression(), !65)
  %arraydecay = getelementptr inbounds [64 x i8], ptr %storage, i64 0, i64 0, !dbg !66
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !67
  store ptr %arraydecay, ptr %buffer, align 8, !dbg !68
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !69
  store i16 64, ptr %size, align 8, !dbg !70
  %3 = load i16, ptr %initial_read.addr, align 2, !dbg !71
  %read_idx = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 2, !dbg !72
  store i16 %3, ptr %read_idx, align 2, !dbg !73
  %4 = load i16, ptr %initial_write.addr, align 2, !dbg !74
  %write_idx = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 3, !dbg !75
  store i16 %4, ptr %write_idx, align 4, !dbg !76
  %arraydecay9 = getelementptr inbounds [64 x i8], ptr %input_payload, i64 0, i64 0, !dbg !77
  %5 = load i32, ptr %put_len.addr, align 4, !dbg !78
  %call = call i32 @ring_buf_put(ptr noundef %rb, ptr noundef %arraydecay9, i32 noundef %5), !dbg !79
  store i32 %call, ptr %retval, align 4, !dbg !80
  br label %return, !dbg !80

return:                                           ; preds = %if.end8, %if.then7, %if.then
  %6 = load i32, ptr %retval, align 4, !dbg !81
  ret i32 %6, !dbg !81
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @ring_buf_put(ptr noundef %rb, ptr noundef %data, i32 noundef %size) #0 !dbg !82 {
entry:
  %rb.addr = alloca ptr, align 8
  %data.addr = alloca ptr, align 8
  %size.addr = alloca i32, align 4
  %dst = alloca ptr, align 8
  %total = alloca i32, align 4
  %chunk = alloca i32, align 4
  %avail = alloca i32, align 4
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !88, !DIExpression(), !89)
  store ptr %data, ptr %data.addr, align 8
    #dbg_declare(ptr %data.addr, !90, !DIExpression(), !91)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !92, !DIExpression(), !93)
    #dbg_declare(ptr %dst, !94, !DIExpression(), !95)
    #dbg_declare(ptr %total, !96, !DIExpression(), !97)
  store i32 0, ptr %total, align 4, !dbg !97
    #dbg_declare(ptr %chunk, !98, !DIExpression(), !99)
    #dbg_declare(ptr %avail, !100, !DIExpression(), !101)
  br label %do.body, !dbg !102

do.body:                                          ; preds = %do.cond, %entry
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !103
  %1 = load i32, ptr %total, align 4, !dbg !105
  %conv = zext i32 %1 to i64, !dbg !105
  %call = call i32 @ring_buf_put_ptr(ptr noundef %0, ptr noundef %dst, i64 noundef %conv), !dbg !106
  store i32 %call, ptr %avail, align 4, !dbg !107
  %2 = load i32, ptr %avail, align 4, !dbg !108
  %3 = load i32, ptr %size.addr, align 4, !dbg !109
  %4 = load i32, ptr %total, align 4, !dbg !110
  %sub = sub i32 %3, %4, !dbg !111
  %cmp = icmp ult i32 %2, %sub, !dbg !112
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !112

cond.true:                                        ; preds = %do.body
  %5 = load i32, ptr %avail, align 4, !dbg !108
  br label %cond.end, !dbg !112

cond.false:                                       ; preds = %do.body
  %6 = load i32, ptr %size.addr, align 4, !dbg !109
  %7 = load i32, ptr %total, align 4, !dbg !110
  %sub2 = sub i32 %6, %7, !dbg !111
  br label %cond.end, !dbg !112

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %5, %cond.true ], [ %sub2, %cond.false ], !dbg !112
  store i32 %cond, ptr %chunk, align 4, !dbg !113
  %8 = load i32, ptr %chunk, align 4, !dbg !114
  %cmp3 = icmp eq i32 %8, 0, !dbg !116
  br i1 %cmp3, label %if.then, label %if.end, !dbg !116

if.then:                                          ; preds = %cond.end
  br label %do.end, !dbg !117

if.end:                                           ; preds = %cond.end
  %9 = load ptr, ptr %dst, align 8, !dbg !119
  %10 = load ptr, ptr %data.addr, align 8, !dbg !120
  %11 = load i32, ptr %total, align 4, !dbg !121
  %idxprom = zext i32 %11 to i64, !dbg !120
  %arrayidx = getelementptr inbounds nuw i8, ptr %10, i64 %idxprom, !dbg !120
  %12 = load i32, ptr %chunk, align 4, !dbg !122
  %conv5 = zext i32 %12 to i64, !dbg !122
  call void @llvm.memcpy.p0.p0.i64(ptr align 1 %9, ptr align 1 %arrayidx, i64 %conv5, i1 false), !dbg !123
  %13 = load i32, ptr %chunk, align 4, !dbg !124
  %14 = load i32, ptr %total, align 4, !dbg !125
  %add = add i32 %14, %13, !dbg !125
  store i32 %add, ptr %total, align 4, !dbg !125
  br label %do.cond, !dbg !126

do.cond:                                          ; preds = %if.end
  %15 = load i32, ptr %total, align 4, !dbg !127
  %16 = load i32, ptr %size.addr, align 4, !dbg !128
  %cmp6 = icmp ult i32 %15, %16, !dbg !129
  br i1 %cmp6, label %do.body, label %do.end, !dbg !126, !llvm.loop !130

do.end:                                           ; preds = %do.cond, %if.then
  %17 = load ptr, ptr %rb.addr, align 8, !dbg !133
  %18 = load i32, ptr %total, align 4, !dbg !134
  %conv8 = zext i32 %18 to i64, !dbg !134
  call void @ring_buf_commit(ptr noundef %17, i64 noundef %conv8), !dbg !135
  %19 = load i32, ptr %total, align 4, !dbg !136
  ret i32 %19, !dbg !137
}

; Function Attrs: noinline nounwind uwtable
define dso_local i32 @verify_ring_buf_get(i16 noundef zeroext %initial_read, i16 noundef zeroext %initial_write, i32 noundef %get_len) #0 !dbg !138 {
entry:
  %retval = alloca i32, align 4
  %initial_read.addr = alloca i16, align 2
  %initial_write.addr = alloca i16, align 2
  %get_len.addr = alloca i32, align 4
  %storage = alloca [64 x i8], align 16
  %output_payload = alloca [64 x i8], align 16
  %rb = alloca %struct.ring_buf, align 8
  store i16 %initial_read, ptr %initial_read.addr, align 2
    #dbg_declare(ptr %initial_read.addr, !139, !DIExpression(), !140)
  store i16 %initial_write, ptr %initial_write.addr, align 2
    #dbg_declare(ptr %initial_write.addr, !141, !DIExpression(), !142)
  store i32 %get_len, ptr %get_len.addr, align 4
    #dbg_declare(ptr %get_len.addr, !143, !DIExpression(), !144)
    #dbg_declare(ptr %storage, !145, !DIExpression(), !146)
    #dbg_declare(ptr %output_payload, !147, !DIExpression(), !148)
  %0 = load i16, ptr %initial_read.addr, align 2, !dbg !149
  %conv = zext i16 %0 to i32, !dbg !149
  %cmp = icmp sge i32 %conv, 128, !dbg !151
  br i1 %cmp, label %if.then, label %lor.lhs.false, !dbg !152

lor.lhs.false:                                    ; preds = %entry
  %1 = load i16, ptr %initial_write.addr, align 2, !dbg !153
  %conv2 = zext i16 %1 to i32, !dbg !153
  %cmp3 = icmp sge i32 %conv2, 128, !dbg !154
  br i1 %cmp3, label %if.then, label %if.end, !dbg !152

if.then:                                          ; preds = %lor.lhs.false, %entry
  store i32 0, ptr %retval, align 4, !dbg !155
  br label %return, !dbg !155

if.end:                                           ; preds = %lor.lhs.false
  %2 = load i32, ptr %get_len.addr, align 4, !dbg !157
  %cmp5 = icmp ugt i32 %2, 64, !dbg !159
  br i1 %cmp5, label %if.then7, label %if.end8, !dbg !159

if.then7:                                         ; preds = %if.end
  store i32 0, ptr %retval, align 4, !dbg !160
  br label %return, !dbg !160

if.end8:                                          ; preds = %if.end
    #dbg_declare(ptr %rb, !162, !DIExpression(), !163)
  %arraydecay = getelementptr inbounds [64 x i8], ptr %storage, i64 0, i64 0, !dbg !164
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 0, !dbg !165
  store ptr %arraydecay, ptr %buffer, align 8, !dbg !166
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 1, !dbg !167
  store i16 64, ptr %size, align 8, !dbg !168
  %3 = load i16, ptr %initial_read.addr, align 2, !dbg !169
  %read_idx = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 2, !dbg !170
  store i16 %3, ptr %read_idx, align 2, !dbg !171
  %4 = load i16, ptr %initial_write.addr, align 2, !dbg !172
  %write_idx = getelementptr inbounds nuw %struct.ring_buf, ptr %rb, i32 0, i32 3, !dbg !173
  store i16 %4, ptr %write_idx, align 4, !dbg !174
  %arraydecay9 = getelementptr inbounds [64 x i8], ptr %output_payload, i64 0, i64 0, !dbg !175
  %5 = load i32, ptr %get_len.addr, align 4, !dbg !176
  %call = call i32 @ring_buf_get(ptr noundef %rb, ptr noundef %arraydecay9, i32 noundef %5), !dbg !177
  store i32 %call, ptr %retval, align 4, !dbg !178
  br label %return, !dbg !178

return:                                           ; preds = %if.end8, %if.then7, %if.then
  %6 = load i32, ptr %retval, align 4, !dbg !179
  ret i32 %6, !dbg !179
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @ring_buf_get(ptr noundef %rb, ptr noundef %data, i32 noundef %size) #0 !dbg !180 {
entry:
  %rb.addr = alloca ptr, align 8
  %data.addr = alloca ptr, align 8
  %size.addr = alloca i32, align 4
  %src = alloca ptr, align 8
  %chunk = alloca i32, align 4
  %avail = alloca i32, align 4
  %total = alloca i32, align 4
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !183, !DIExpression(), !184)
  store ptr %data, ptr %data.addr, align 8
    #dbg_declare(ptr %data.addr, !185, !DIExpression(), !186)
  store i32 %size, ptr %size.addr, align 4
    #dbg_declare(ptr %size.addr, !187, !DIExpression(), !188)
    #dbg_declare(ptr %src, !189, !DIExpression(), !190)
    #dbg_declare(ptr %chunk, !191, !DIExpression(), !192)
    #dbg_declare(ptr %avail, !193, !DIExpression(), !194)
    #dbg_declare(ptr %total, !195, !DIExpression(), !196)
  store i32 0, ptr %total, align 4, !dbg !196
  br label %do.body, !dbg !197

do.body:                                          ; preds = %do.cond, %entry
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !198
  %1 = load i32, ptr %total, align 4, !dbg !200
  %conv = zext i32 %1 to i64, !dbg !200
  %call = call i32 @ring_buf_get_ptr(ptr noundef %0, ptr noundef %src, i64 noundef %conv), !dbg !201
  store i32 %call, ptr %avail, align 4, !dbg !202
  %2 = load i32, ptr %avail, align 4, !dbg !203
  %3 = load i32, ptr %size.addr, align 4, !dbg !204
  %4 = load i32, ptr %total, align 4, !dbg !205
  %sub = sub i32 %3, %4, !dbg !206
  %cmp = icmp ult i32 %2, %sub, !dbg !207
  br i1 %cmp, label %cond.true, label %cond.false, !dbg !207

cond.true:                                        ; preds = %do.body
  %5 = load i32, ptr %avail, align 4, !dbg !203
  br label %cond.end, !dbg !207

cond.false:                                       ; preds = %do.body
  %6 = load i32, ptr %size.addr, align 4, !dbg !204
  %7 = load i32, ptr %total, align 4, !dbg !205
  %sub2 = sub i32 %6, %7, !dbg !206
  br label %cond.end, !dbg !207

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %5, %cond.true ], [ %sub2, %cond.false ], !dbg !207
  store i32 %cond, ptr %chunk, align 4, !dbg !208
  %8 = load i32, ptr %chunk, align 4, !dbg !209
  %cmp3 = icmp eq i32 %8, 0, !dbg !211
  br i1 %cmp3, label %if.then, label %if.end, !dbg !211

if.then:                                          ; preds = %cond.end
  br label %do.end, !dbg !212

if.end:                                           ; preds = %cond.end
  %9 = load ptr, ptr %data.addr, align 8, !dbg !214
  %10 = load i32, ptr %total, align 4, !dbg !217
  %idxprom = zext i32 %10 to i64, !dbg !214
  %arrayidx = getelementptr inbounds nuw i8, ptr %9, i64 %idxprom, !dbg !214
  %11 = load ptr, ptr %src, align 8, !dbg !218
  %12 = load i32, ptr %chunk, align 4, !dbg !219
  %conv5 = zext i32 %12 to i64, !dbg !219
  call void @llvm.memcpy.p0.p0.i64(ptr align 1 %arrayidx, ptr align 1 %11, i64 %conv5, i1 false), !dbg !220
  %13 = load i32, ptr %chunk, align 4, !dbg !221
  %14 = load i32, ptr %total, align 4, !dbg !222
  %add = add i32 %14, %13, !dbg !222
  store i32 %add, ptr %total, align 4, !dbg !222
  br label %do.cond, !dbg !223

do.cond:                                          ; preds = %if.end
  %15 = load i32, ptr %total, align 4, !dbg !224
  %16 = load i32, ptr %size.addr, align 4, !dbg !225
  %cmp6 = icmp ult i32 %15, %16, !dbg !226
  br i1 %cmp6, label %do.body, label %do.end, !dbg !223, !llvm.loop !227

do.end:                                           ; preds = %do.cond, %if.then
  %17 = load ptr, ptr %rb.addr, align 8, !dbg !229
  %18 = load i32, ptr %total, align 4, !dbg !230
  %conv8 = zext i32 %18 to i64, !dbg !230
  call void @ring_buf_consume(ptr noundef %17, i64 noundef %conv8), !dbg !231
  %19 = load i32, ptr %total, align 4, !dbg !232
  ret i32 %19, !dbg !233
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @ring_buf_put_ptr(ptr noundef %rb, ptr noundef %data, i64 noundef %offset) #0 !dbg !234 {
entry:
  %value.addr.i = alloca i64, align 8
  %size.addr.i = alloca i16, align 2
  %lim.i = alloca i64, align 8
  %p.addr.i46 = alloca ptr, align 8
  %v.i = alloca i16, align 2
  %p.addr.i = alloca ptr, align 8
  %rb.addr = alloca ptr, align 8
  %data.addr = alloca ptr, align 8
  %offset.addr = alloca i64, align 8
  %write_idx = alloca i16, align 2
  %read_idx = alloca i16, align 2
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !238, !DIExpression(), !239)
  store ptr %data, ptr %data.addr, align 8
    #dbg_declare(ptr %data.addr, !240, !DIExpression(), !241)
  store i64 %offset, ptr %offset.addr, align 8
    #dbg_declare(ptr %offset.addr, !242, !DIExpression(), !243)
    #dbg_declare(ptr %write_idx, !244, !DIExpression(), !245)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !246
  %write_idx1 = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 3, !dbg !247
  store ptr %write_idx1, ptr %p.addr.i, align 8
    #dbg_declare(ptr %p.addr.i, !248, !DIExpression(), !254)
  %1 = load ptr, ptr %p.addr.i, align 8, !dbg !256
  %2 = load i16, ptr %1, align 2, !dbg !257
  store i16 %2, ptr %write_idx, align 2, !dbg !245
    #dbg_declare(ptr %read_idx, !258, !DIExpression(), !259)
  %3 = load ptr, ptr %rb.addr, align 8, !dbg !260
  %read_idx2 = getelementptr inbounds nuw %struct.ring_buf, ptr %3, i32 0, i32 2, !dbg !261
  store ptr %read_idx2, ptr %p.addr.i46, align 8
    #dbg_declare(ptr %p.addr.i46, !262, !DIExpression(), !264)
    #dbg_declare(ptr %v.i, !266, !DIExpression(), !267)
  %4 = load ptr, ptr %p.addr.i46, align 8, !dbg !268
  %5 = load i16, ptr %4, align 2, !dbg !269
  store i16 %5, ptr %v.i, align 2, !dbg !270
  call void asm sideeffect "", "~{memory},~{dirflag},~{fpsr},~{flags}"() #2, !dbg !271, !srcloc !273
  %6 = load i16, ptr %v.i, align 2, !dbg !274
  store i16 %6, ptr %read_idx, align 2, !dbg !259
    #dbg_declare(ptr %off, !275, !DIExpression(), !276)
    #dbg_declare(ptr %avail, !277, !DIExpression(), !278)
  %7 = load i64, ptr %offset.addr, align 8, !dbg !279
  %cmp = icmp ugt i64 %7, 0, !dbg !281
  br i1 %cmp, label %if.then, label %if.end, !dbg !281

if.then:                                          ; preds = %entry
  %8 = load i16, ptr %write_idx, align 2, !dbg !282
  %conv = zext i16 %8 to i64, !dbg !284
  %9 = load i64, ptr %offset.addr, align 8, !dbg !285
  %add = add i64 %conv, %9, !dbg !286
  %10 = load ptr, ptr %rb.addr, align 8, !dbg !287
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %10, i32 0, i32 1, !dbg !288
  %11 = load i16, ptr %size, align 8, !dbg !288
  store i64 %add, ptr %value.addr.i, align 8
    #dbg_declare(ptr %value.addr.i, !289, !DIExpression(), !293)
  store i16 %11, ptr %size.addr.i, align 2
    #dbg_declare(ptr %size.addr.i, !295, !DIExpression(), !296)
    #dbg_declare(ptr %lim.i, !297, !DIExpression(), !298)
  %12 = load i16, ptr %size.addr.i, align 2, !dbg !299
  %conv.i = zext i16 %12 to i32, !dbg !299
  %mul.i = mul i32 2, %conv.i, !dbg !300
  %conv1.i = zext i32 %mul.i to i64, !dbg !301
  store i64 %conv1.i, ptr %lim.i, align 8, !dbg !298
  %13 = load i64, ptr %value.addr.i, align 8, !dbg !302
  %14 = load i64, ptr %lim.i, align 8, !dbg !303
  %cmp.i = icmp uge i64 %13, %14, !dbg !304
  br i1 %cmp.i, label %cond.true.i, label %cond.false.i, !dbg !302

cond.true.i:                                      ; preds = %if.then
  %15 = load i64, ptr %value.addr.i, align 8, !dbg !305
  %16 = load i64, ptr %lim.i, align 8, !dbg !306
  %sub.i = sub i64 %15, %16, !dbg !307
  br label %rb_idx_advance.exit, !dbg !302

cond.false.i:                                     ; preds = %if.then
  %17 = load i64, ptr %value.addr.i, align 8, !dbg !308
  br label %rb_idx_advance.exit, !dbg !302

rb_idx_advance.exit:                              ; preds = %cond.true.i, %cond.false.i
  %cond.i = phi i64 [ %sub.i, %cond.true.i ], [ %17, %cond.false.i ], !dbg !302
  %conv3.i = trunc i64 %cond.i to i16, !dbg !309
  store i16 %conv3.i, ptr %write_idx, align 2, !dbg !310
  br label %if.end, !dbg !311

if.end:                                           ; preds = %rb_idx_advance.exit, %entry
  %18 = load i16, ptr %write_idx, align 2, !dbg !312
  %conv5 = zext i16 %18 to i32, !dbg !312
  %19 = load ptr, ptr %rb.addr, align 8, !dbg !314
  %size6 = getelementptr inbounds nuw %struct.ring_buf, ptr %19, i32 0, i32 1, !dbg !315
  %20 = load i16, ptr %size6, align 8, !dbg !315
  %conv7 = zext i16 %20 to i32, !dbg !314
  %cmp8 = icmp sge i32 %conv5, %conv7, !dbg !316
  br i1 %cmp8, label %if.then10, label %if.else, !dbg !316

if.then10:                                        ; preds = %if.end
  %21 = load i16, ptr %write_idx, align 2, !dbg !317
  %conv11 = zext i16 %21 to i32, !dbg !317
  %22 = load ptr, ptr %rb.addr, align 8, !dbg !319
  %size12 = getelementptr inbounds nuw %struct.ring_buf, ptr %22, i32 0, i32 1, !dbg !320
  %23 = load i16, ptr %size12, align 8, !dbg !320
  %conv13 = zext i16 %23 to i32, !dbg !319
  %sub = sub nsw i32 %conv11, %conv13, !dbg !321
  %conv14 = trunc i32 %sub to i16, !dbg !317
  store i16 %conv14, ptr %off, align 2, !dbg !322
  %24 = load i16, ptr %read_idx, align 2, !dbg !323
  %conv15 = zext i16 %24 to i32, !dbg !323
  %25 = load ptr, ptr %rb.addr, align 8, !dbg !324
  %size16 = getelementptr inbounds nuw %struct.ring_buf, ptr %25, i32 0, i32 1, !dbg !325
  %26 = load i16, ptr %size16, align 8, !dbg !325
  %conv17 = zext i16 %26 to i32, !dbg !324
  %cmp18 = icmp sge i32 %conv15, %conv17, !dbg !326
  br i1 %cmp18, label %cond.true, label %cond.false, !dbg !323

cond.true:                                        ; preds = %if.then10
  %27 = load ptr, ptr %rb.addr, align 8, !dbg !327
  %size20 = getelementptr inbounds nuw %struct.ring_buf, ptr %27, i32 0, i32 1, !dbg !328
  %28 = load i16, ptr %size20, align 8, !dbg !328
  %conv21 = zext i16 %28 to i32, !dbg !327
  br label %cond.end, !dbg !323

cond.false:                                       ; preds = %if.then10
  %29 = load i16, ptr %read_idx, align 2, !dbg !329
  %conv22 = zext i16 %29 to i32, !dbg !329
  br label %cond.end, !dbg !323

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv21, %cond.true ], [ %conv22, %cond.false ], !dbg !323
  %30 = load i16, ptr %off, align 2, !dbg !330
  %conv23 = zext i16 %30 to i32, !dbg !330
  %sub24 = sub nsw i32 %cond, %conv23, !dbg !331
  %conv25 = trunc i32 %sub24 to i16, !dbg !332
  store i16 %conv25, ptr %avail, align 2, !dbg !333
  br label %if.end44, !dbg !334

if.else:                                          ; preds = %if.end
  %31 = load i16, ptr %write_idx, align 2, !dbg !335
  store i16 %31, ptr %off, align 2, !dbg !337
  %32 = load i16, ptr %read_idx, align 2, !dbg !338
  %conv26 = zext i16 %32 to i32, !dbg !338
  %33 = load ptr, ptr %rb.addr, align 8, !dbg !339
  %size27 = getelementptr inbounds nuw %struct.ring_buf, ptr %33, i32 0, i32 1, !dbg !340
  %34 = load i16, ptr %size27, align 8, !dbg !340
  %conv28 = zext i16 %34 to i32, !dbg !339
  %cmp29 = icmp sge i32 %conv26, %conv28, !dbg !341
  br i1 %cmp29, label %cond.true31, label %cond.false36, !dbg !338

cond.true31:                                      ; preds = %if.else
  %35 = load i16, ptr %read_idx, align 2, !dbg !342
  %conv32 = zext i16 %35 to i32, !dbg !342
  %36 = load ptr, ptr %rb.addr, align 8, !dbg !343
  %size33 = getelementptr inbounds nuw %struct.ring_buf, ptr %36, i32 0, i32 1, !dbg !344
  %37 = load i16, ptr %size33, align 8, !dbg !344
  %conv34 = zext i16 %37 to i32, !dbg !343
  %sub35 = sub nsw i32 %conv32, %conv34, !dbg !345
  br label %cond.end39, !dbg !338

cond.false36:                                     ; preds = %if.else
  %38 = load ptr, ptr %rb.addr, align 8, !dbg !346
  %size37 = getelementptr inbounds nuw %struct.ring_buf, ptr %38, i32 0, i32 1, !dbg !347
  %39 = load i16, ptr %size37, align 8, !dbg !347
  %conv38 = zext i16 %39 to i32, !dbg !346
  br label %cond.end39, !dbg !338

cond.end39:                                       ; preds = %cond.false36, %cond.true31
  %cond40 = phi i32 [ %sub35, %cond.true31 ], [ %conv38, %cond.false36 ], !dbg !338
  %40 = load i16, ptr %off, align 2, !dbg !348
  %conv41 = zext i16 %40 to i32, !dbg !348
  %sub42 = sub nsw i32 %cond40, %conv41, !dbg !349
  %conv43 = trunc i32 %sub42 to i16, !dbg !350
  store i16 %conv43, ptr %avail, align 2, !dbg !351
  br label %if.end44

if.end44:                                         ; preds = %cond.end39, %cond.end
  %41 = load ptr, ptr %rb.addr, align 8, !dbg !352
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %41, i32 0, i32 0, !dbg !353
  %42 = load ptr, ptr %buffer, align 8, !dbg !353
  %43 = load i16, ptr %off, align 2, !dbg !354
  %idxprom = zext i16 %43 to i64, !dbg !352
  %arrayidx = getelementptr inbounds nuw i8, ptr %42, i64 %idxprom, !dbg !352
  %44 = load ptr, ptr %data.addr, align 8, !dbg !355
  store ptr %arrayidx, ptr %44, align 8, !dbg !356
  %45 = load i16, ptr %avail, align 2, !dbg !357
  %conv45 = zext i16 %45 to i32, !dbg !357
  ret i32 %conv45, !dbg !358
}

; Function Attrs: nocallback nofree nounwind willreturn memory(argmem: readwrite)
declare void @llvm.memcpy.p0.p0.i64(ptr noalias writeonly captures(none), ptr noalias readonly captures(none), i64, i1 immarg) #1

; Function Attrs: noinline nounwind uwtable
define internal void @ring_buf_commit(ptr noundef %rb, i64 noundef %size) #0 !dbg !359 {
entry:
  %p.addr.i5 = alloca ptr, align 8
  %v.addr.i = alloca i16, align 2
  %value.addr.i = alloca i64, align 8
  %size.addr.i = alloca i16, align 2
  %lim.i = alloca i64, align 8
  %p.addr.i = alloca ptr, align 8
  %rb.addr = alloca ptr, align 8
  %size.addr = alloca i64, align 8
  %write_idx = alloca i64, align 8
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !362, !DIExpression(), !363)
  store i64 %size, ptr %size.addr, align 8
    #dbg_declare(ptr %size.addr, !364, !DIExpression(), !365)
    #dbg_declare(ptr %write_idx, !366, !DIExpression(), !367)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !368
  %write_idx1 = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 3, !dbg !369
  store ptr %write_idx1, ptr %p.addr.i, align 8
    #dbg_declare(ptr %p.addr.i, !248, !DIExpression(), !370)
  %1 = load ptr, ptr %p.addr.i, align 8, !dbg !372
  %2 = load i16, ptr %1, align 2, !dbg !373
  %conv = zext i16 %2 to i64, !dbg !374
  store i64 %conv, ptr %write_idx, align 8, !dbg !367
  %3 = load ptr, ptr %rb.addr, align 8, !dbg !375
  %write_idx2 = getelementptr inbounds nuw %struct.ring_buf, ptr %3, i32 0, i32 3, !dbg !376
  %4 = load i64, ptr %write_idx, align 8, !dbg !377
  %5 = load i64, ptr %size.addr, align 8, !dbg !378
  %add = add i64 %4, %5, !dbg !379
  %6 = load ptr, ptr %rb.addr, align 8, !dbg !380
  %size3 = getelementptr inbounds nuw %struct.ring_buf, ptr %6, i32 0, i32 1, !dbg !381
  %7 = load i16, ptr %size3, align 8, !dbg !381
  store i64 %add, ptr %value.addr.i, align 8
    #dbg_declare(ptr %value.addr.i, !289, !DIExpression(), !382)
  store i16 %7, ptr %size.addr.i, align 2
    #dbg_declare(ptr %size.addr.i, !295, !DIExpression(), !384)
    #dbg_declare(ptr %lim.i, !297, !DIExpression(), !385)
  %8 = load i16, ptr %size.addr.i, align 2, !dbg !386
  %conv.i = zext i16 %8 to i32, !dbg !386
  %mul.i = mul i32 2, %conv.i, !dbg !387
  %conv1.i = zext i32 %mul.i to i64, !dbg !388
  store i64 %conv1.i, ptr %lim.i, align 8, !dbg !385
  %9 = load i64, ptr %value.addr.i, align 8, !dbg !389
  %10 = load i64, ptr %lim.i, align 8, !dbg !390
  %cmp.i = icmp uge i64 %9, %10, !dbg !391
  br i1 %cmp.i, label %cond.true.i, label %cond.false.i, !dbg !389

cond.true.i:                                      ; preds = %entry
  %11 = load i64, ptr %value.addr.i, align 8, !dbg !392
  %12 = load i64, ptr %lim.i, align 8, !dbg !393
  %sub.i = sub i64 %11, %12, !dbg !394
  br label %rb_idx_advance.exit, !dbg !389

cond.false.i:                                     ; preds = %entry
  %13 = load i64, ptr %value.addr.i, align 8, !dbg !395
  br label %rb_idx_advance.exit, !dbg !389

rb_idx_advance.exit:                              ; preds = %cond.true.i, %cond.false.i
  %cond.i = phi i64 [ %sub.i, %cond.true.i ], [ %13, %cond.false.i ], !dbg !389
  %conv3.i = trunc i64 %cond.i to i16, !dbg !396
  store ptr %write_idx2, ptr %p.addr.i5, align 8
    #dbg_declare(ptr %p.addr.i5, !397, !DIExpression(), !402)
  store i16 %conv3.i, ptr %v.addr.i, align 2
    #dbg_declare(ptr %v.addr.i, !404, !DIExpression(), !405)
  call void asm sideeffect "", "~{memory},~{dirflag},~{fpsr},~{flags}"() #2, !dbg !406, !srcloc !408
  %14 = load i16, ptr %v.addr.i, align 2, !dbg !409
  %15 = load ptr, ptr %p.addr.i5, align 8, !dbg !410
  store i16 %14, ptr %15, align 2, !dbg !411
  ret void, !dbg !412
}

; Function Attrs: noinline nounwind uwtable
define internal i32 @ring_buf_get_ptr(ptr noundef %rb, ptr noundef %data, i64 noundef %offset) #0 !dbg !413 {
entry:
  %value.addr.i = alloca i64, align 8
  %size.addr.i = alloca i16, align 2
  %lim.i = alloca i64, align 8
  %p.addr.i43 = alloca ptr, align 8
  %v.i = alloca i16, align 2
  %p.addr.i = alloca ptr, align 8
  %rb.addr = alloca ptr, align 8
  %data.addr = alloca ptr, align 8
  %offset.addr = alloca i64, align 8
  %read_idx = alloca i16, align 2
  %write_idx = alloca i16, align 2
  %off = alloca i16, align 2
  %avail = alloca i16, align 2
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !414, !DIExpression(), !415)
  store ptr %data, ptr %data.addr, align 8
    #dbg_declare(ptr %data.addr, !416, !DIExpression(), !417)
  store i64 %offset, ptr %offset.addr, align 8
    #dbg_declare(ptr %offset.addr, !418, !DIExpression(), !419)
    #dbg_declare(ptr %read_idx, !420, !DIExpression(), !421)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !422
  %read_idx1 = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 2, !dbg !423
  store ptr %read_idx1, ptr %p.addr.i, align 8
    #dbg_declare(ptr %p.addr.i, !248, !DIExpression(), !424)
  %1 = load ptr, ptr %p.addr.i, align 8, !dbg !426
  %2 = load i16, ptr %1, align 2, !dbg !427
  store i16 %2, ptr %read_idx, align 2, !dbg !421
    #dbg_declare(ptr %write_idx, !428, !DIExpression(), !429)
  %3 = load ptr, ptr %rb.addr, align 8, !dbg !430
  %write_idx2 = getelementptr inbounds nuw %struct.ring_buf, ptr %3, i32 0, i32 3, !dbg !431
  store ptr %write_idx2, ptr %p.addr.i43, align 8
    #dbg_declare(ptr %p.addr.i43, !262, !DIExpression(), !432)
    #dbg_declare(ptr %v.i, !266, !DIExpression(), !434)
  %4 = load ptr, ptr %p.addr.i43, align 8, !dbg !435
  %5 = load i16, ptr %4, align 2, !dbg !436
  store i16 %5, ptr %v.i, align 2, !dbg !437
  call void asm sideeffect "", "~{memory},~{dirflag},~{fpsr},~{flags}"() #2, !dbg !438, !srcloc !273
  %6 = load i16, ptr %v.i, align 2, !dbg !439
  store i16 %6, ptr %write_idx, align 2, !dbg !429
    #dbg_declare(ptr %off, !440, !DIExpression(), !441)
    #dbg_declare(ptr %avail, !442, !DIExpression(), !443)
  %7 = load i64, ptr %offset.addr, align 8, !dbg !444
  %cmp = icmp ugt i64 %7, 0, !dbg !446
  br i1 %cmp, label %if.then, label %if.end, !dbg !446

if.then:                                          ; preds = %entry
  %8 = load i16, ptr %read_idx, align 2, !dbg !447
  %conv = zext i16 %8 to i64, !dbg !449
  %9 = load i64, ptr %offset.addr, align 8, !dbg !450
  %add = add i64 %conv, %9, !dbg !451
  %10 = load ptr, ptr %rb.addr, align 8, !dbg !452
  %size = getelementptr inbounds nuw %struct.ring_buf, ptr %10, i32 0, i32 1, !dbg !453
  %11 = load i16, ptr %size, align 8, !dbg !453
  store i64 %add, ptr %value.addr.i, align 8
    #dbg_declare(ptr %value.addr.i, !289, !DIExpression(), !454)
  store i16 %11, ptr %size.addr.i, align 2
    #dbg_declare(ptr %size.addr.i, !295, !DIExpression(), !456)
    #dbg_declare(ptr %lim.i, !297, !DIExpression(), !457)
  %12 = load i16, ptr %size.addr.i, align 2, !dbg !458
  %conv.i = zext i16 %12 to i32, !dbg !458
  %mul.i = mul i32 2, %conv.i, !dbg !459
  %conv1.i = zext i32 %mul.i to i64, !dbg !460
  store i64 %conv1.i, ptr %lim.i, align 8, !dbg !457
  %13 = load i64, ptr %value.addr.i, align 8, !dbg !461
  %14 = load i64, ptr %lim.i, align 8, !dbg !462
  %cmp.i = icmp uge i64 %13, %14, !dbg !463
  br i1 %cmp.i, label %cond.true.i, label %cond.false.i, !dbg !461

cond.true.i:                                      ; preds = %if.then
  %15 = load i64, ptr %value.addr.i, align 8, !dbg !464
  %16 = load i64, ptr %lim.i, align 8, !dbg !465
  %sub.i = sub i64 %15, %16, !dbg !466
  br label %rb_idx_advance.exit, !dbg !461

cond.false.i:                                     ; preds = %if.then
  %17 = load i64, ptr %value.addr.i, align 8, !dbg !467
  br label %rb_idx_advance.exit, !dbg !461

rb_idx_advance.exit:                              ; preds = %cond.true.i, %cond.false.i
  %cond.i = phi i64 [ %sub.i, %cond.true.i ], [ %17, %cond.false.i ], !dbg !461
  %conv3.i = trunc i64 %cond.i to i16, !dbg !468
  store i16 %conv3.i, ptr %read_idx, align 2, !dbg !469
  br label %if.end, !dbg !470

if.end:                                           ; preds = %rb_idx_advance.exit, %entry
  %18 = load i16, ptr %read_idx, align 2, !dbg !471
  %conv5 = zext i16 %18 to i32, !dbg !471
  %19 = load ptr, ptr %rb.addr, align 8, !dbg !473
  %size6 = getelementptr inbounds nuw %struct.ring_buf, ptr %19, i32 0, i32 1, !dbg !474
  %20 = load i16, ptr %size6, align 8, !dbg !474
  %conv7 = zext i16 %20 to i32, !dbg !473
  %cmp8 = icmp sge i32 %conv5, %conv7, !dbg !475
  br i1 %cmp8, label %if.then10, label %if.else, !dbg !475

if.then10:                                        ; preds = %if.end
  %21 = load i16, ptr %read_idx, align 2, !dbg !476
  %conv11 = zext i16 %21 to i32, !dbg !476
  %22 = load ptr, ptr %rb.addr, align 8, !dbg !478
  %size12 = getelementptr inbounds nuw %struct.ring_buf, ptr %22, i32 0, i32 1, !dbg !479
  %23 = load i16, ptr %size12, align 8, !dbg !479
  %conv13 = zext i16 %23 to i32, !dbg !478
  %sub = sub nsw i32 %conv11, %conv13, !dbg !480
  %conv14 = trunc i32 %sub to i16, !dbg !476
  store i16 %conv14, ptr %off, align 2, !dbg !481
  %24 = load i16, ptr %write_idx, align 2, !dbg !482
  %conv15 = zext i16 %24 to i32, !dbg !482
  %25 = load ptr, ptr %rb.addr, align 8, !dbg !483
  %size16 = getelementptr inbounds nuw %struct.ring_buf, ptr %25, i32 0, i32 1, !dbg !484
  %26 = load i16, ptr %size16, align 8, !dbg !484
  %conv17 = zext i16 %26 to i32, !dbg !483
  %cmp18 = icmp sge i32 %conv15, %conv17, !dbg !485
  br i1 %cmp18, label %cond.true, label %cond.false, !dbg !482

cond.true:                                        ; preds = %if.then10
  %27 = load i16, ptr %write_idx, align 2, !dbg !486
  %conv20 = zext i16 %27 to i32, !dbg !486
  br label %cond.end, !dbg !482

cond.false:                                       ; preds = %if.then10
  %28 = load ptr, ptr %rb.addr, align 8, !dbg !487
  %size21 = getelementptr inbounds nuw %struct.ring_buf, ptr %28, i32 0, i32 1, !dbg !488
  %29 = load i16, ptr %size21, align 8, !dbg !488
  %conv22 = zext i16 %29 to i32, !dbg !487
  %mul = mul i32 2, %conv22, !dbg !489
  br label %cond.end, !dbg !482

cond.end:                                         ; preds = %cond.false, %cond.true
  %cond = phi i32 [ %conv20, %cond.true ], [ %mul, %cond.false ], !dbg !482
  %30 = load i16, ptr %read_idx, align 2, !dbg !490
  %conv23 = zext i16 %30 to i32, !dbg !490
  %sub24 = sub i32 %cond, %conv23, !dbg !491
  %conv25 = trunc i32 %sub24 to i16, !dbg !492
  store i16 %conv25, ptr %avail, align 2, !dbg !493
  br label %if.end41, !dbg !494

if.else:                                          ; preds = %if.end
  %31 = load i16, ptr %read_idx, align 2, !dbg !495
  store i16 %31, ptr %off, align 2, !dbg !497
  %32 = load i16, ptr %write_idx, align 2, !dbg !498
  %conv26 = zext i16 %32 to i32, !dbg !498
  %33 = load ptr, ptr %rb.addr, align 8, !dbg !499
  %size27 = getelementptr inbounds nuw %struct.ring_buf, ptr %33, i32 0, i32 1, !dbg !500
  %34 = load i16, ptr %size27, align 8, !dbg !500
  %conv28 = zext i16 %34 to i32, !dbg !499
  %cmp29 = icmp sge i32 %conv26, %conv28, !dbg !501
  br i1 %cmp29, label %cond.true31, label %cond.false34, !dbg !498

cond.true31:                                      ; preds = %if.else
  %35 = load ptr, ptr %rb.addr, align 8, !dbg !502
  %size32 = getelementptr inbounds nuw %struct.ring_buf, ptr %35, i32 0, i32 1, !dbg !503
  %36 = load i16, ptr %size32, align 8, !dbg !503
  %conv33 = zext i16 %36 to i32, !dbg !502
  br label %cond.end36, !dbg !498

cond.false34:                                     ; preds = %if.else
  %37 = load i16, ptr %write_idx, align 2, !dbg !504
  %conv35 = zext i16 %37 to i32, !dbg !504
  br label %cond.end36, !dbg !498

cond.end36:                                       ; preds = %cond.false34, %cond.true31
  %cond37 = phi i32 [ %conv33, %cond.true31 ], [ %conv35, %cond.false34 ], !dbg !498
  %38 = load i16, ptr %read_idx, align 2, !dbg !505
  %conv38 = zext i16 %38 to i32, !dbg !505
  %sub39 = sub nsw i32 %cond37, %conv38, !dbg !506
  %conv40 = trunc i32 %sub39 to i16, !dbg !507
  store i16 %conv40, ptr %avail, align 2, !dbg !508
  br label %if.end41

if.end41:                                         ; preds = %cond.end36, %cond.end
  %39 = load ptr, ptr %rb.addr, align 8, !dbg !509
  %buffer = getelementptr inbounds nuw %struct.ring_buf, ptr %39, i32 0, i32 0, !dbg !510
  %40 = load ptr, ptr %buffer, align 8, !dbg !510
  %41 = load i16, ptr %off, align 2, !dbg !511
  %idxprom = zext i16 %41 to i64, !dbg !509
  %arrayidx = getelementptr inbounds nuw i8, ptr %40, i64 %idxprom, !dbg !509
  %42 = load ptr, ptr %data.addr, align 8, !dbg !512
  store ptr %arrayidx, ptr %42, align 8, !dbg !513
  %43 = load i16, ptr %avail, align 2, !dbg !514
  %conv42 = zext i16 %43 to i32, !dbg !514
  ret i32 %conv42, !dbg !515
}

; Function Attrs: noinline nounwind uwtable
define internal void @ring_buf_consume(ptr noundef %rb, i64 noundef %size) #0 !dbg !516 {
entry:
  %p.addr.i5 = alloca ptr, align 8
  %v.addr.i = alloca i16, align 2
  %value.addr.i = alloca i64, align 8
  %size.addr.i = alloca i16, align 2
  %lim.i = alloca i64, align 8
  %p.addr.i = alloca ptr, align 8
  %rb.addr = alloca ptr, align 8
  %size.addr = alloca i64, align 8
  %read_idx = alloca i64, align 8
  store ptr %rb, ptr %rb.addr, align 8
    #dbg_declare(ptr %rb.addr, !517, !DIExpression(), !518)
  store i64 %size, ptr %size.addr, align 8
    #dbg_declare(ptr %size.addr, !519, !DIExpression(), !520)
    #dbg_declare(ptr %read_idx, !521, !DIExpression(), !522)
  %0 = load ptr, ptr %rb.addr, align 8, !dbg !523
  %read_idx1 = getelementptr inbounds nuw %struct.ring_buf, ptr %0, i32 0, i32 2, !dbg !524
  store ptr %read_idx1, ptr %p.addr.i, align 8
    #dbg_declare(ptr %p.addr.i, !248, !DIExpression(), !525)
  %1 = load ptr, ptr %p.addr.i, align 8, !dbg !527
  %2 = load i16, ptr %1, align 2, !dbg !528
  %conv = zext i16 %2 to i64, !dbg !529
  store i64 %conv, ptr %read_idx, align 8, !dbg !522
  %3 = load ptr, ptr %rb.addr, align 8, !dbg !530
  %read_idx2 = getelementptr inbounds nuw %struct.ring_buf, ptr %3, i32 0, i32 2, !dbg !531
  %4 = load i64, ptr %read_idx, align 8, !dbg !532
  %5 = load i64, ptr %size.addr, align 8, !dbg !533
  %add = add i64 %4, %5, !dbg !534
  %6 = load ptr, ptr %rb.addr, align 8, !dbg !535
  %size3 = getelementptr inbounds nuw %struct.ring_buf, ptr %6, i32 0, i32 1, !dbg !536
  %7 = load i16, ptr %size3, align 8, !dbg !536
  store i64 %add, ptr %value.addr.i, align 8
    #dbg_declare(ptr %value.addr.i, !289, !DIExpression(), !537)
  store i16 %7, ptr %size.addr.i, align 2
    #dbg_declare(ptr %size.addr.i, !295, !DIExpression(), !539)
    #dbg_declare(ptr %lim.i, !297, !DIExpression(), !540)
  %8 = load i16, ptr %size.addr.i, align 2, !dbg !541
  %conv.i = zext i16 %8 to i32, !dbg !541
  %mul.i = mul i32 2, %conv.i, !dbg !542
  %conv1.i = zext i32 %mul.i to i64, !dbg !543
  store i64 %conv1.i, ptr %lim.i, align 8, !dbg !540
  %9 = load i64, ptr %value.addr.i, align 8, !dbg !544
  %10 = load i64, ptr %lim.i, align 8, !dbg !545
  %cmp.i = icmp uge i64 %9, %10, !dbg !546
  br i1 %cmp.i, label %cond.true.i, label %cond.false.i, !dbg !544

cond.true.i:                                      ; preds = %entry
  %11 = load i64, ptr %value.addr.i, align 8, !dbg !547
  %12 = load i64, ptr %lim.i, align 8, !dbg !548
  %sub.i = sub i64 %11, %12, !dbg !549
  br label %rb_idx_advance.exit, !dbg !544

cond.false.i:                                     ; preds = %entry
  %13 = load i64, ptr %value.addr.i, align 8, !dbg !550
  br label %rb_idx_advance.exit, !dbg !544

rb_idx_advance.exit:                              ; preds = %cond.true.i, %cond.false.i
  %cond.i = phi i64 [ %sub.i, %cond.true.i ], [ %13, %cond.false.i ], !dbg !544
  %conv3.i = trunc i64 %cond.i to i16, !dbg !551
  store ptr %read_idx2, ptr %p.addr.i5, align 8
    #dbg_declare(ptr %p.addr.i5, !397, !DIExpression(), !552)
  store i16 %conv3.i, ptr %v.addr.i, align 2
    #dbg_declare(ptr %v.addr.i, !404, !DIExpression(), !554)
  call void asm sideeffect "", "~{memory},~{dirflag},~{fpsr},~{flags}"() #2, !dbg !555, !srcloc !408
  %14 = load i16, ptr %v.addr.i, align 2, !dbg !556
  %15 = load ptr, ptr %p.addr.i5, align 8, !dbg !557
  store i16 %14, ptr %15, align 2, !dbg !558
  ret void, !dbg !559
}

attributes #0 = { noinline nounwind uwtable "frame-pointer"="all" "min-legal-vector-width"="0" "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="x86-64" "target-features"="+cmov,+cx8,+fxsr,+mmx,+sse,+sse2,+x87" "tune-cpu"="generic" }
attributes #1 = { nocallback nofree nounwind willreturn memory(argmem: readwrite) }
attributes #2 = { nounwind }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!13, !14, !15, !16, !17}
!llvm.ident = !{!18}

!0 = distinct !DICompileUnit(language: DW_LANG_C11, file: !1, producer: "clang version 22.1.8 (Fedora 22.1.8-4.fc44)", isOptimized: false, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/charles/upstream_targets/zephyr/harnesses/ring_buffer_harness.c", directory: "/home/charles/Probare", checksumkind: CSK_MD5, checksum: "69eca0ff62149b9e192b90642ea778aa")
!2 = !{!3, !6}
!3 = !DIDerivedType(tag: DW_TAG_typedef, name: "size_t", file: !4, line: 18, baseType: !5)
!4 = !DIFile(filename: "/usr/bin/../lib/clang/22/include/__stddef_size_t.h", directory: "", checksumkind: CSK_MD5, checksum: "2c44e821a2b1951cde2eb0fb2e656867")
!5 = !DIBasicType(name: "unsigned long", size: 64, encoding: DW_ATE_unsigned)
!6 = !DIDerivedType(tag: DW_TAG_typedef, name: "ring_buf_idx_t", file: !7, line: 45, baseType: !8)
!7 = !DIFile(filename: "upstream_targets/zephyr/include/zephyr/sys/ring_buffer.h", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "46e981445dc222b32b854c6c6426f85a")
!8 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint16_t", file: !9, line: 25, baseType: !10)
!9 = !DIFile(filename: "/usr/include/bits/stdint-uintn.h", directory: "", checksumkind: CSK_MD5, checksum: "ec277c3090dac8ed1009245094b87678")
!10 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint16_t", file: !11, line: 40, baseType: !12)
!11 = !DIFile(filename: "/usr/include/bits/types.h", directory: "", checksumkind: CSK_MD5, checksum: "bcb6d4a34cad6d89d16a897638e8f5b7")
!12 = !DIBasicType(name: "unsigned short", size: 16, encoding: DW_ATE_unsigned)
!13 = !{i32 7, !"Dwarf Version", i32 5}
!14 = !{i32 2, !"Debug Info Version", i32 3}
!15 = !{i32 1, !"wchar_size", i32 4}
!16 = !{i32 7, !"uwtable", i32 2}
!17 = !{i32 7, !"frame-pointer", i32 2}
!18 = !{!"clang version 22.1.8 (Fedora 22.1.8-4.fc44)"}
!19 = distinct !DISubprogram(name: "verify_ring_buf_put", scope: !20, file: !20, line: 11, type: !21, scopeLine: 11, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !26)
!20 = !DIFile(filename: "upstream_targets/zephyr/harnesses/ring_buffer_harness.c", directory: "/home/charles", checksumkind: CSK_MD5, checksum: "69eca0ff62149b9e192b90642ea778aa")
!21 = !DISubroutineType(types: !22)
!22 = !{!23, !8, !8, !23}
!23 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !9, line: 26, baseType: !24)
!24 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint32_t", file: !11, line: 42, baseType: !25)
!25 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!26 = !{}
!27 = !DILocalVariable(name: "initial_read", arg: 1, scope: !19, file: !20, line: 11, type: !8)
!28 = !DILocation(line: 11, column: 39, scope: !19)
!29 = !DILocalVariable(name: "initial_write", arg: 2, scope: !19, file: !20, line: 11, type: !8)
!30 = !DILocation(line: 11, column: 62, scope: !19)
!31 = !DILocalVariable(name: "put_len", arg: 3, scope: !19, file: !20, line: 11, type: !23)
!32 = !DILocation(line: 11, column: 86, scope: !19)
!33 = !DILocalVariable(name: "storage", scope: !19, file: !20, line: 12, type: !34)
!34 = !DICompositeType(tag: DW_TAG_array_type, baseType: !35, size: 512, elements: !38)
!35 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint8_t", file: !9, line: 24, baseType: !36)
!36 = !DIDerivedType(tag: DW_TAG_typedef, name: "__uint8_t", file: !11, line: 38, baseType: !37)
!37 = !DIBasicType(name: "unsigned char", size: 8, encoding: DW_ATE_unsigned_char)
!38 = !{!39}
!39 = !DISubrange(count: 64)
!40 = !DILocation(line: 12, column: 13, scope: !19)
!41 = !DILocalVariable(name: "input_payload", scope: !19, file: !20, line: 13, type: !34)
!42 = !DILocation(line: 13, column: 13, scope: !19)
!43 = !DILocation(line: 17, column: 9, scope: !44)
!44 = distinct !DILexicalBlock(scope: !19, file: !20, line: 17, column: 9)
!45 = !DILocation(line: 17, column: 22, scope: !44)
!46 = !DILocation(line: 17, column: 46, scope: !44)
!47 = !DILocation(line: 17, column: 49, scope: !44)
!48 = !DILocation(line: 17, column: 63, scope: !44)
!49 = !DILocation(line: 18, column: 9, scope: !50)
!50 = distinct !DILexicalBlock(scope: !44, file: !20, line: 17, column: 88)
!51 = !DILocation(line: 20, column: 9, scope: !52)
!52 = distinct !DILexicalBlock(scope: !19, file: !20, line: 20, column: 9)
!53 = !DILocation(line: 20, column: 17, scope: !52)
!54 = !DILocation(line: 21, column: 9, scope: !55)
!55 = distinct !DILexicalBlock(scope: !52, file: !20, line: 20, column: 37)
!56 = !DILocalVariable(name: "rb", scope: !19, file: !20, line: 24, type: !57)
!57 = distinct !DICompositeType(tag: DW_TAG_structure_type, name: "ring_buf", file: !7, line: 62, size: 128, elements: !58)
!58 = !{!59, !61, !63, !64}
!59 = !DIDerivedType(tag: DW_TAG_member, name: "buffer", scope: !57, file: !7, line: 64, baseType: !60, size: 64)
!60 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !35, size: 64)
!61 = !DIDerivedType(tag: DW_TAG_member, name: "size", scope: !57, file: !7, line: 65, baseType: !62, size: 16, offset: 64)
!62 = !DIDerivedType(tag: DW_TAG_typedef, name: "ring_buf_size_t", file: !7, line: 46, baseType: !8)
!63 = !DIDerivedType(tag: DW_TAG_member, name: "read_idx", scope: !57, file: !7, line: 66, baseType: !6, size: 16, offset: 80)
!64 = !DIDerivedType(tag: DW_TAG_member, name: "write_idx", scope: !57, file: !7, line: 67, baseType: !6, size: 16, offset: 96)
!65 = !DILocation(line: 24, column: 21, scope: !19)
!66 = !DILocation(line: 25, column: 17, scope: !19)
!67 = !DILocation(line: 25, column: 8, scope: !19)
!68 = !DILocation(line: 25, column: 15, scope: !19)
!69 = !DILocation(line: 26, column: 8, scope: !19)
!70 = !DILocation(line: 26, column: 13, scope: !19)
!71 = !DILocation(line: 27, column: 19, scope: !19)
!72 = !DILocation(line: 27, column: 8, scope: !19)
!73 = !DILocation(line: 27, column: 17, scope: !19)
!74 = !DILocation(line: 28, column: 20, scope: !19)
!75 = !DILocation(line: 28, column: 8, scope: !19)
!76 = !DILocation(line: 28, column: 18, scope: !19)
!77 = !DILocation(line: 30, column: 30, scope: !19)
!78 = !DILocation(line: 30, column: 45, scope: !19)
!79 = !DILocation(line: 30, column: 12, scope: !19)
!80 = !DILocation(line: 30, column: 5, scope: !19)
!81 = !DILocation(line: 31, column: 1, scope: !19)
!82 = distinct !DISubprogram(name: "ring_buf_put", scope: !7, file: !7, line: 395, type: !83, scopeLine: 396, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!83 = !DISubroutineType(types: !84)
!84 = !{!23, !85, !86, !23}
!85 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !57, size: 64)
!86 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !87, size: 64)
!87 = !DIDerivedType(tag: DW_TAG_const_type, baseType: !35)
!88 = !DILocalVariable(name: "rb", arg: 1, scope: !82, file: !7, line: 395, type: !85)
!89 = !DILocation(line: 395, column: 54, scope: !82)
!90 = !DILocalVariable(name: "data", arg: 2, scope: !82, file: !7, line: 395, type: !86)
!91 = !DILocation(line: 395, column: 73, scope: !82)
!92 = !DILocalVariable(name: "size", arg: 3, scope: !82, file: !7, line: 395, type: !23)
!93 = !DILocation(line: 395, column: 88, scope: !82)
!94 = !DILocalVariable(name: "dst", scope: !82, file: !7, line: 397, type: !60)
!95 = !DILocation(line: 397, column: 11, scope: !82)
!96 = !DILocalVariable(name: "total", scope: !82, file: !7, line: 398, type: !23)
!97 = !DILocation(line: 398, column: 11, scope: !82)
!98 = !DILocalVariable(name: "chunk", scope: !82, file: !7, line: 399, type: !23)
!99 = !DILocation(line: 399, column: 11, scope: !82)
!100 = !DILocalVariable(name: "avail", scope: !82, file: !7, line: 400, type: !23)
!101 = !DILocation(line: 400, column: 11, scope: !82)
!102 = !DILocation(line: 402, column: 2, scope: !82)
!103 = !DILocation(line: 403, column: 28, scope: !104)
!104 = distinct !DILexicalBlock(scope: !82, file: !7, line: 402, column: 5)
!105 = !DILocation(line: 403, column: 38, scope: !104)
!106 = !DILocation(line: 403, column: 11, scope: !104)
!107 = !DILocation(line: 403, column: 9, scope: !104)
!108 = !DILocation(line: 404, column: 15, scope: !104)
!109 = !DILocation(line: 404, column: 22, scope: !104)
!110 = !DILocation(line: 404, column: 29, scope: !104)
!111 = !DILocation(line: 404, column: 27, scope: !104)
!112 = !DILocation(line: 404, column: 11, scope: !104)
!113 = !DILocation(line: 404, column: 9, scope: !104)
!114 = !DILocation(line: 405, column: 7, scope: !115)
!115 = distinct !DILexicalBlock(scope: !104, file: !7, line: 405, column: 7)
!116 = !DILocation(line: 405, column: 13, scope: !115)
!117 = !DILocation(line: 406, column: 4, scope: !118)
!118 = distinct !DILexicalBlock(scope: !115, file: !7, line: 405, column: 20)
!119 = !DILocation(line: 408, column: 10, scope: !104)
!120 = !DILocation(line: 408, column: 16, scope: !104)
!121 = !DILocation(line: 408, column: 21, scope: !104)
!122 = !DILocation(line: 408, column: 29, scope: !104)
!123 = !DILocation(line: 408, column: 3, scope: !104)
!124 = !DILocation(line: 409, column: 12, scope: !104)
!125 = !DILocation(line: 409, column: 9, scope: !104)
!126 = !DILocation(line: 410, column: 2, scope: !104)
!127 = !DILocation(line: 410, column: 11, scope: !82)
!128 = !DILocation(line: 410, column: 19, scope: !82)
!129 = !DILocation(line: 410, column: 17, scope: !82)
!130 = distinct !{!130, !102, !131, !132}
!131 = !DILocation(line: 410, column: 23, scope: !82)
!132 = !{!"llvm.loop.mustprogress"}
!133 = !DILocation(line: 411, column: 18, scope: !82)
!134 = !DILocation(line: 411, column: 22, scope: !82)
!135 = !DILocation(line: 411, column: 2, scope: !82)
!136 = !DILocation(line: 413, column: 9, scope: !82)
!137 = !DILocation(line: 413, column: 2, scope: !82)
!138 = distinct !DISubprogram(name: "verify_ring_buf_get", scope: !20, file: !20, line: 34, type: !21, scopeLine: 34, flags: DIFlagPrototyped, spFlags: DISPFlagDefinition, unit: !0, retainedNodes: !26)
!139 = !DILocalVariable(name: "initial_read", arg: 1, scope: !138, file: !20, line: 34, type: !8)
!140 = !DILocation(line: 34, column: 39, scope: !138)
!141 = !DILocalVariable(name: "initial_write", arg: 2, scope: !138, file: !20, line: 34, type: !8)
!142 = !DILocation(line: 34, column: 62, scope: !138)
!143 = !DILocalVariable(name: "get_len", arg: 3, scope: !138, file: !20, line: 34, type: !23)
!144 = !DILocation(line: 34, column: 86, scope: !138)
!145 = !DILocalVariable(name: "storage", scope: !138, file: !20, line: 35, type: !34)
!146 = !DILocation(line: 35, column: 13, scope: !138)
!147 = !DILocalVariable(name: "output_payload", scope: !138, file: !20, line: 36, type: !34)
!148 = !DILocation(line: 36, column: 13, scope: !138)
!149 = !DILocation(line: 38, column: 9, scope: !150)
!150 = distinct !DILexicalBlock(scope: !138, file: !20, line: 38, column: 9)
!151 = !DILocation(line: 38, column: 22, scope: !150)
!152 = !DILocation(line: 38, column: 46, scope: !150)
!153 = !DILocation(line: 38, column: 49, scope: !150)
!154 = !DILocation(line: 38, column: 63, scope: !150)
!155 = !DILocation(line: 39, column: 9, scope: !156)
!156 = distinct !DILexicalBlock(scope: !150, file: !20, line: 38, column: 88)
!157 = !DILocation(line: 41, column: 9, scope: !158)
!158 = distinct !DILexicalBlock(scope: !138, file: !20, line: 41, column: 9)
!159 = !DILocation(line: 41, column: 17, scope: !158)
!160 = !DILocation(line: 42, column: 9, scope: !161)
!161 = distinct !DILexicalBlock(scope: !158, file: !20, line: 41, column: 37)
!162 = !DILocalVariable(name: "rb", scope: !138, file: !20, line: 45, type: !57)
!163 = !DILocation(line: 45, column: 21, scope: !138)
!164 = !DILocation(line: 46, column: 17, scope: !138)
!165 = !DILocation(line: 46, column: 8, scope: !138)
!166 = !DILocation(line: 46, column: 15, scope: !138)
!167 = !DILocation(line: 47, column: 8, scope: !138)
!168 = !DILocation(line: 47, column: 13, scope: !138)
!169 = !DILocation(line: 48, column: 19, scope: !138)
!170 = !DILocation(line: 48, column: 8, scope: !138)
!171 = !DILocation(line: 48, column: 17, scope: !138)
!172 = !DILocation(line: 49, column: 20, scope: !138)
!173 = !DILocation(line: 49, column: 8, scope: !138)
!174 = !DILocation(line: 49, column: 18, scope: !138)
!175 = !DILocation(line: 51, column: 30, scope: !138)
!176 = !DILocation(line: 51, column: 46, scope: !138)
!177 = !DILocation(line: 51, column: 12, scope: !138)
!178 = !DILocation(line: 51, column: 5, scope: !138)
!179 = !DILocation(line: 52, column: 1, scope: !138)
!180 = distinct !DISubprogram(name: "ring_buf_get", scope: !7, file: !7, line: 425, type: !181, scopeLine: 426, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!181 = !DISubroutineType(types: !182)
!182 = !{!23, !85, !60, !23}
!183 = !DILocalVariable(name: "rb", arg: 1, scope: !180, file: !7, line: 425, type: !85)
!184 = !DILocation(line: 425, column: 54, scope: !180)
!185 = !DILocalVariable(name: "data", arg: 2, scope: !180, file: !7, line: 425, type: !60)
!186 = !DILocation(line: 425, column: 67, scope: !180)
!187 = !DILocalVariable(name: "size", arg: 3, scope: !180, file: !7, line: 425, type: !23)
!188 = !DILocation(line: 425, column: 82, scope: !180)
!189 = !DILocalVariable(name: "src", scope: !180, file: !7, line: 427, type: !60)
!190 = !DILocation(line: 427, column: 11, scope: !180)
!191 = !DILocalVariable(name: "chunk", scope: !180, file: !7, line: 428, type: !23)
!192 = !DILocation(line: 428, column: 11, scope: !180)
!193 = !DILocalVariable(name: "avail", scope: !180, file: !7, line: 429, type: !23)
!194 = !DILocation(line: 429, column: 11, scope: !180)
!195 = !DILocalVariable(name: "total", scope: !180, file: !7, line: 430, type: !23)
!196 = !DILocation(line: 430, column: 11, scope: !180)
!197 = !DILocation(line: 432, column: 2, scope: !180)
!198 = !DILocation(line: 433, column: 28, scope: !199)
!199 = distinct !DILexicalBlock(scope: !180, file: !7, line: 432, column: 5)
!200 = !DILocation(line: 433, column: 38, scope: !199)
!201 = !DILocation(line: 433, column: 11, scope: !199)
!202 = !DILocation(line: 433, column: 9, scope: !199)
!203 = !DILocation(line: 434, column: 15, scope: !199)
!204 = !DILocation(line: 434, column: 22, scope: !199)
!205 = !DILocation(line: 434, column: 29, scope: !199)
!206 = !DILocation(line: 434, column: 27, scope: !199)
!207 = !DILocation(line: 434, column: 11, scope: !199)
!208 = !DILocation(line: 434, column: 9, scope: !199)
!209 = !DILocation(line: 435, column: 7, scope: !210)
!210 = distinct !DILexicalBlock(scope: !199, file: !7, line: 435, column: 7)
!211 = !DILocation(line: 435, column: 13, scope: !210)
!212 = !DILocation(line: 436, column: 4, scope: !213)
!213 = distinct !DILexicalBlock(scope: !210, file: !7, line: 435, column: 20)
!214 = !DILocation(line: 439, column: 12, scope: !215)
!215 = distinct !DILexicalBlock(scope: !216, file: !7, line: 438, column: 56)
!216 = distinct !DILexicalBlock(scope: !199, file: !7, line: 438, column: 7)
!217 = !DILocation(line: 439, column: 17, scope: !215)
!218 = !DILocation(line: 439, column: 25, scope: !215)
!219 = !DILocation(line: 439, column: 30, scope: !215)
!220 = !DILocation(line: 439, column: 4, scope: !215)
!221 = !DILocation(line: 441, column: 12, scope: !199)
!222 = !DILocation(line: 441, column: 9, scope: !199)
!223 = !DILocation(line: 442, column: 2, scope: !199)
!224 = !DILocation(line: 442, column: 11, scope: !180)
!225 = !DILocation(line: 442, column: 19, scope: !180)
!226 = !DILocation(line: 442, column: 17, scope: !180)
!227 = distinct !{!227, !197, !228, !132}
!228 = !DILocation(line: 442, column: 23, scope: !180)
!229 = !DILocation(line: 443, column: 19, scope: !180)
!230 = !DILocation(line: 443, column: 23, scope: !180)
!231 = !DILocation(line: 443, column: 2, scope: !180)
!232 = !DILocation(line: 445, column: 9, scope: !180)
!233 = !DILocation(line: 445, column: 2, scope: !180)
!234 = distinct !DISubprogram(name: "ring_buf_put_ptr", scope: !7, file: !7, line: 291, type: !235, scopeLine: 292, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!235 = !DISubroutineType(types: !236)
!236 = !{!23, !85, !237, !3}
!237 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !60, size: 64)
!238 = !DILocalVariable(name: "rb", arg: 1, scope: !234, file: !7, line: 291, type: !85)
!239 = !DILocation(line: 291, column: 58, scope: !234)
!240 = !DILocalVariable(name: "data", arg: 2, scope: !234, file: !7, line: 291, type: !237)
!241 = !DILocation(line: 291, column: 72, scope: !234)
!242 = !DILocalVariable(name: "offset", arg: 3, scope: !234, file: !7, line: 291, type: !3)
!243 = !DILocation(line: 291, column: 85, scope: !234)
!244 = !DILocalVariable(name: "write_idx", scope: !234, file: !7, line: 293, type: !6)
!245 = !DILocation(line: 293, column: 17, scope: !234)
!246 = !DILocation(line: 293, column: 46, scope: !234)
!247 = !DILocation(line: 293, column: 50, scope: !234)
!248 = !DILocalVariable(name: "p", arg: 1, scope: !249, file: !7, line: 103, type: !252)
!249 = distinct !DISubprogram(name: "rb_load_relaxed", scope: !7, file: !7, line: 103, type: !250, scopeLine: 104, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!250 = !DISubroutineType(types: !251)
!251 = !{!6, !252}
!252 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !253, size: 64)
!253 = !DIDerivedType(tag: DW_TAG_const_type, baseType: !6)
!254 = !DILocation(line: 103, column: 75, scope: !249, inlinedAt: !255)
!255 = distinct !DILocation(line: 293, column: 29, scope: !234)
!256 = !DILocation(line: 108, column: 10, scope: !249, inlinedAt: !255)
!257 = !DILocation(line: 108, column: 9, scope: !249, inlinedAt: !255)
!258 = !DILocalVariable(name: "read_idx", scope: !234, file: !7, line: 294, type: !6)
!259 = !DILocation(line: 294, column: 17, scope: !234)
!260 = !DILocation(line: 294, column: 45, scope: !234)
!261 = !DILocation(line: 294, column: 49, scope: !234)
!262 = !DILocalVariable(name: "p", arg: 1, scope: !263, file: !7, line: 90, type: !252)
!263 = distinct !DISubprogram(name: "rb_load_acquire", scope: !7, file: !7, line: 90, type: !250, scopeLine: 91, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!264 = !DILocation(line: 90, column: 75, scope: !263, inlinedAt: !265)
!265 = distinct !DILocation(line: 294, column: 28, scope: !234)
!266 = !DILocalVariable(name: "v", scope: !263, file: !7, line: 92, type: !6)
!267 = !DILocation(line: 92, column: 17, scope: !263, inlinedAt: !265)
!268 = !DILocation(line: 97, column: 7, scope: !263, inlinedAt: !265)
!269 = !DILocation(line: 97, column: 6, scope: !263, inlinedAt: !265)
!270 = !DILocation(line: 97, column: 4, scope: !263, inlinedAt: !265)
!271 = !DILocation(line: 98, column: 2, scope: !272, inlinedAt: !265)
!272 = distinct !DILexicalBlock(scope: !263, file: !7, line: 98, column: 2)
!273 = !{i64 2149513660}
!274 = !DILocation(line: 100, column: 9, scope: !263, inlinedAt: !265)
!275 = !DILocalVariable(name: "off", scope: !234, file: !7, line: 295, type: !6)
!276 = !DILocation(line: 295, column: 17, scope: !234)
!277 = !DILocalVariable(name: "avail", scope: !234, file: !7, line: 295, type: !6)
!278 = !DILocation(line: 295, column: 22, scope: !234)
!279 = !DILocation(line: 298, column: 6, scope: !280)
!280 = distinct !DILexicalBlock(scope: !234, file: !7, line: 298, column: 6)
!281 = !DILocation(line: 298, column: 13, scope: !280)
!282 = !DILocation(line: 299, column: 38, scope: !283)
!283 = distinct !DILexicalBlock(scope: !280, file: !7, line: 298, column: 18)
!284 = !DILocation(line: 299, column: 30, scope: !283)
!285 = !DILocation(line: 299, column: 50, scope: !283)
!286 = !DILocation(line: 299, column: 48, scope: !283)
!287 = !DILocation(line: 299, column: 58, scope: !283)
!288 = !DILocation(line: 299, column: 62, scope: !283)
!289 = !DILocalVariable(name: "value", arg: 1, scope: !290, file: !7, line: 83, type: !3)
!290 = distinct !DISubprogram(name: "rb_idx_advance", scope: !7, file: !7, line: 83, type: !291, scopeLine: 84, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!291 = !DISubroutineType(types: !292)
!292 = !{!6, !3, !62}
!293 = !DILocation(line: 83, column: 59, scope: !290, inlinedAt: !294)
!294 = distinct !DILocation(line: 299, column: 15, scope: !283)
!295 = !DILocalVariable(name: "size", arg: 2, scope: !290, file: !7, line: 83, type: !62)
!296 = !DILocation(line: 83, column: 82, scope: !290, inlinedAt: !294)
!297 = !DILocalVariable(name: "lim", scope: !290, file: !7, line: 85, type: !3)
!298 = !DILocation(line: 85, column: 9, scope: !290, inlinedAt: !294)
!299 = !DILocation(line: 85, column: 20, scope: !290, inlinedAt: !294)
!300 = !DILocation(line: 85, column: 18, scope: !290, inlinedAt: !294)
!301 = !DILocation(line: 85, column: 15, scope: !290, inlinedAt: !294)
!302 = !DILocation(line: 87, column: 26, scope: !290, inlinedAt: !294)
!303 = !DILocation(line: 87, column: 35, scope: !290, inlinedAt: !294)
!304 = !DILocation(line: 87, column: 32, scope: !290, inlinedAt: !294)
!305 = !DILocation(line: 87, column: 41, scope: !290, inlinedAt: !294)
!306 = !DILocation(line: 87, column: 49, scope: !290, inlinedAt: !294)
!307 = !DILocation(line: 87, column: 47, scope: !290, inlinedAt: !294)
!308 = !DILocation(line: 87, column: 55, scope: !290, inlinedAt: !294)
!309 = !DILocation(line: 87, column: 9, scope: !290, inlinedAt: !294)
!310 = !DILocation(line: 299, column: 13, scope: !283)
!311 = !DILocation(line: 300, column: 2, scope: !283)
!312 = !DILocation(line: 302, column: 6, scope: !313)
!313 = distinct !DILexicalBlock(scope: !234, file: !7, line: 302, column: 6)
!314 = !DILocation(line: 302, column: 19, scope: !313)
!315 = !DILocation(line: 302, column: 23, scope: !313)
!316 = !DILocation(line: 302, column: 16, scope: !313)
!317 = !DILocation(line: 303, column: 9, scope: !318)
!318 = distinct !DILexicalBlock(scope: !313, file: !7, line: 302, column: 29)
!319 = !DILocation(line: 303, column: 21, scope: !318)
!320 = !DILocation(line: 303, column: 25, scope: !318)
!321 = !DILocation(line: 303, column: 19, scope: !318)
!322 = !DILocation(line: 303, column: 7, scope: !318)
!323 = !DILocation(line: 304, column: 12, scope: !318)
!324 = !DILocation(line: 304, column: 24, scope: !318)
!325 = !DILocation(line: 304, column: 28, scope: !318)
!326 = !DILocation(line: 304, column: 21, scope: !318)
!327 = !DILocation(line: 304, column: 35, scope: !318)
!328 = !DILocation(line: 304, column: 39, scope: !318)
!329 = !DILocation(line: 304, column: 46, scope: !318)
!330 = !DILocation(line: 304, column: 58, scope: !318)
!331 = !DILocation(line: 304, column: 56, scope: !318)
!332 = !DILocation(line: 304, column: 11, scope: !318)
!333 = !DILocation(line: 304, column: 9, scope: !318)
!334 = !DILocation(line: 305, column: 2, scope: !318)
!335 = !DILocation(line: 306, column: 9, scope: !336)
!336 = distinct !DILexicalBlock(scope: !313, file: !7, line: 305, column: 9)
!337 = !DILocation(line: 306, column: 7, scope: !336)
!338 = !DILocation(line: 307, column: 12, scope: !336)
!339 = !DILocation(line: 307, column: 24, scope: !336)
!340 = !DILocation(line: 307, column: 28, scope: !336)
!341 = !DILocation(line: 307, column: 21, scope: !336)
!342 = !DILocation(line: 307, column: 35, scope: !336)
!343 = !DILocation(line: 307, column: 46, scope: !336)
!344 = !DILocation(line: 307, column: 50, scope: !336)
!345 = !DILocation(line: 307, column: 44, scope: !336)
!346 = !DILocation(line: 307, column: 57, scope: !336)
!347 = !DILocation(line: 307, column: 61, scope: !336)
!348 = !DILocation(line: 307, column: 69, scope: !336)
!349 = !DILocation(line: 307, column: 67, scope: !336)
!350 = !DILocation(line: 307, column: 11, scope: !336)
!351 = !DILocation(line: 307, column: 9, scope: !336)
!352 = !DILocation(line: 309, column: 11, scope: !234)
!353 = !DILocation(line: 309, column: 15, scope: !234)
!354 = !DILocation(line: 309, column: 22, scope: !234)
!355 = !DILocation(line: 309, column: 3, scope: !234)
!356 = !DILocation(line: 309, column: 8, scope: !234)
!357 = !DILocation(line: 310, column: 9, scope: !234)
!358 = !DILocation(line: 310, column: 2, scope: !234)
!359 = distinct !DISubprogram(name: "ring_buf_commit", scope: !7, file: !7, line: 322, type: !360, scopeLine: 323, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!360 = !DISubroutineType(types: !361)
!361 = !{null, !85, !3}
!362 = !DILocalVariable(name: "rb", arg: 1, scope: !359, file: !7, line: 322, type: !85)
!363 = !DILocation(line: 322, column: 53, scope: !359)
!364 = !DILocalVariable(name: "size", arg: 2, scope: !359, file: !7, line: 322, type: !3)
!365 = !DILocation(line: 322, column: 64, scope: !359)
!366 = !DILocalVariable(name: "write_idx", scope: !359, file: !7, line: 324, type: !3)
!367 = !DILocation(line: 324, column: 9, scope: !359)
!368 = !DILocation(line: 324, column: 38, scope: !359)
!369 = !DILocation(line: 324, column: 42, scope: !359)
!370 = !DILocation(line: 103, column: 75, scope: !249, inlinedAt: !371)
!371 = distinct !DILocation(line: 324, column: 21, scope: !359)
!372 = !DILocation(line: 108, column: 10, scope: !249, inlinedAt: !371)
!373 = !DILocation(line: 108, column: 9, scope: !249, inlinedAt: !371)
!374 = !DILocation(line: 324, column: 21, scope: !359)
!375 = !DILocation(line: 327, column: 20, scope: !359)
!376 = !DILocation(line: 327, column: 24, scope: !359)
!377 = !DILocation(line: 327, column: 50, scope: !359)
!378 = !DILocation(line: 327, column: 62, scope: !359)
!379 = !DILocation(line: 327, column: 60, scope: !359)
!380 = !DILocation(line: 327, column: 68, scope: !359)
!381 = !DILocation(line: 327, column: 72, scope: !359)
!382 = !DILocation(line: 83, column: 59, scope: !290, inlinedAt: !383)
!383 = distinct !DILocation(line: 327, column: 35, scope: !359)
!384 = !DILocation(line: 83, column: 82, scope: !290, inlinedAt: !383)
!385 = !DILocation(line: 85, column: 9, scope: !290, inlinedAt: !383)
!386 = !DILocation(line: 85, column: 20, scope: !290, inlinedAt: !383)
!387 = !DILocation(line: 85, column: 18, scope: !290, inlinedAt: !383)
!388 = !DILocation(line: 85, column: 15, scope: !290, inlinedAt: !383)
!389 = !DILocation(line: 87, column: 26, scope: !290, inlinedAt: !383)
!390 = !DILocation(line: 87, column: 35, scope: !290, inlinedAt: !383)
!391 = !DILocation(line: 87, column: 32, scope: !290, inlinedAt: !383)
!392 = !DILocation(line: 87, column: 41, scope: !290, inlinedAt: !383)
!393 = !DILocation(line: 87, column: 49, scope: !290, inlinedAt: !383)
!394 = !DILocation(line: 87, column: 47, scope: !290, inlinedAt: !383)
!395 = !DILocation(line: 87, column: 55, scope: !290, inlinedAt: !383)
!396 = !DILocation(line: 87, column: 9, scope: !290, inlinedAt: !383)
!397 = !DILocalVariable(name: "p", arg: 1, scope: !398, file: !7, line: 112, type: !401)
!398 = distinct !DISubprogram(name: "rb_store_release", scope: !7, file: !7, line: 112, type: !399, scopeLine: 113, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!399 = !DISubroutineType(types: !400)
!400 = !{null, !401, !6}
!401 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !6, size: 64)
!402 = !DILocation(line: 112, column: 60, scope: !398, inlinedAt: !403)
!403 = distinct !DILocation(line: 327, column: 2, scope: !359)
!404 = !DILocalVariable(name: "v", arg: 2, scope: !398, file: !7, line: 112, type: !6)
!405 = !DILocation(line: 112, column: 78, scope: !398, inlinedAt: !403)
!406 = !DILocation(line: 117, column: 2, scope: !407, inlinedAt: !403)
!407 = distinct !DILexicalBlock(scope: !398, file: !7, line: 117, column: 2)
!408 = !{i64 2149514122}
!409 = !DILocation(line: 118, column: 7, scope: !398, inlinedAt: !403)
!410 = !DILocation(line: 118, column: 3, scope: !398, inlinedAt: !403)
!411 = !DILocation(line: 118, column: 5, scope: !398, inlinedAt: !403)
!412 = !DILocation(line: 328, column: 1, scope: !359)
!413 = distinct !DISubprogram(name: "ring_buf_get_ptr", scope: !7, file: !7, line: 347, type: !235, scopeLine: 348, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!414 = !DILocalVariable(name: "rb", arg: 1, scope: !413, file: !7, line: 347, type: !85)
!415 = !DILocation(line: 347, column: 58, scope: !413)
!416 = !DILocalVariable(name: "data", arg: 2, scope: !413, file: !7, line: 347, type: !237)
!417 = !DILocation(line: 347, column: 72, scope: !413)
!418 = !DILocalVariable(name: "offset", arg: 3, scope: !413, file: !7, line: 347, type: !3)
!419 = !DILocation(line: 347, column: 85, scope: !413)
!420 = !DILocalVariable(name: "read_idx", scope: !413, file: !7, line: 349, type: !6)
!421 = !DILocation(line: 349, column: 17, scope: !413)
!422 = !DILocation(line: 349, column: 45, scope: !413)
!423 = !DILocation(line: 349, column: 49, scope: !413)
!424 = !DILocation(line: 103, column: 75, scope: !249, inlinedAt: !425)
!425 = distinct !DILocation(line: 349, column: 28, scope: !413)
!426 = !DILocation(line: 108, column: 10, scope: !249, inlinedAt: !425)
!427 = !DILocation(line: 108, column: 9, scope: !249, inlinedAt: !425)
!428 = !DILocalVariable(name: "write_idx", scope: !413, file: !7, line: 350, type: !6)
!429 = !DILocation(line: 350, column: 17, scope: !413)
!430 = !DILocation(line: 350, column: 46, scope: !413)
!431 = !DILocation(line: 350, column: 50, scope: !413)
!432 = !DILocation(line: 90, column: 75, scope: !263, inlinedAt: !433)
!433 = distinct !DILocation(line: 350, column: 29, scope: !413)
!434 = !DILocation(line: 92, column: 17, scope: !263, inlinedAt: !433)
!435 = !DILocation(line: 97, column: 7, scope: !263, inlinedAt: !433)
!436 = !DILocation(line: 97, column: 6, scope: !263, inlinedAt: !433)
!437 = !DILocation(line: 97, column: 4, scope: !263, inlinedAt: !433)
!438 = !DILocation(line: 98, column: 2, scope: !272, inlinedAt: !433)
!439 = !DILocation(line: 100, column: 9, scope: !263, inlinedAt: !433)
!440 = !DILocalVariable(name: "off", scope: !413, file: !7, line: 351, type: !6)
!441 = !DILocation(line: 351, column: 17, scope: !413)
!442 = !DILocalVariable(name: "avail", scope: !413, file: !7, line: 351, type: !6)
!443 = !DILocation(line: 351, column: 22, scope: !413)
!444 = !DILocation(line: 354, column: 6, scope: !445)
!445 = distinct !DILexicalBlock(scope: !413, file: !7, line: 354, column: 6)
!446 = !DILocation(line: 354, column: 13, scope: !445)
!447 = !DILocation(line: 355, column: 37, scope: !448)
!448 = distinct !DILexicalBlock(scope: !445, file: !7, line: 354, column: 18)
!449 = !DILocation(line: 355, column: 29, scope: !448)
!450 = !DILocation(line: 355, column: 48, scope: !448)
!451 = !DILocation(line: 355, column: 46, scope: !448)
!452 = !DILocation(line: 355, column: 56, scope: !448)
!453 = !DILocation(line: 355, column: 60, scope: !448)
!454 = !DILocation(line: 83, column: 59, scope: !290, inlinedAt: !455)
!455 = distinct !DILocation(line: 355, column: 14, scope: !448)
!456 = !DILocation(line: 83, column: 82, scope: !290, inlinedAt: !455)
!457 = !DILocation(line: 85, column: 9, scope: !290, inlinedAt: !455)
!458 = !DILocation(line: 85, column: 20, scope: !290, inlinedAt: !455)
!459 = !DILocation(line: 85, column: 18, scope: !290, inlinedAt: !455)
!460 = !DILocation(line: 85, column: 15, scope: !290, inlinedAt: !455)
!461 = !DILocation(line: 87, column: 26, scope: !290, inlinedAt: !455)
!462 = !DILocation(line: 87, column: 35, scope: !290, inlinedAt: !455)
!463 = !DILocation(line: 87, column: 32, scope: !290, inlinedAt: !455)
!464 = !DILocation(line: 87, column: 41, scope: !290, inlinedAt: !455)
!465 = !DILocation(line: 87, column: 49, scope: !290, inlinedAt: !455)
!466 = !DILocation(line: 87, column: 47, scope: !290, inlinedAt: !455)
!467 = !DILocation(line: 87, column: 55, scope: !290, inlinedAt: !455)
!468 = !DILocation(line: 87, column: 9, scope: !290, inlinedAt: !455)
!469 = !DILocation(line: 355, column: 12, scope: !448)
!470 = !DILocation(line: 356, column: 2, scope: !448)
!471 = !DILocation(line: 358, column: 6, scope: !472)
!472 = distinct !DILexicalBlock(scope: !413, file: !7, line: 358, column: 6)
!473 = !DILocation(line: 358, column: 18, scope: !472)
!474 = !DILocation(line: 358, column: 22, scope: !472)
!475 = !DILocation(line: 358, column: 15, scope: !472)
!476 = !DILocation(line: 359, column: 9, scope: !477)
!477 = distinct !DILexicalBlock(scope: !472, file: !7, line: 358, column: 28)
!478 = !DILocation(line: 359, column: 20, scope: !477)
!479 = !DILocation(line: 359, column: 24, scope: !477)
!480 = !DILocation(line: 359, column: 18, scope: !477)
!481 = !DILocation(line: 359, column: 7, scope: !477)
!482 = !DILocation(line: 360, column: 12, scope: !477)
!483 = !DILocation(line: 360, column: 25, scope: !477)
!484 = !DILocation(line: 360, column: 29, scope: !477)
!485 = !DILocation(line: 360, column: 22, scope: !477)
!486 = !DILocation(line: 360, column: 36, scope: !477)
!487 = !DILocation(line: 360, column: 53, scope: !477)
!488 = !DILocation(line: 360, column: 57, scope: !477)
!489 = !DILocation(line: 360, column: 51, scope: !477)
!490 = !DILocation(line: 360, column: 65, scope: !477)
!491 = !DILocation(line: 360, column: 63, scope: !477)
!492 = !DILocation(line: 360, column: 11, scope: !477)
!493 = !DILocation(line: 360, column: 9, scope: !477)
!494 = !DILocation(line: 361, column: 2, scope: !477)
!495 = !DILocation(line: 362, column: 9, scope: !496)
!496 = distinct !DILexicalBlock(scope: !472, file: !7, line: 361, column: 9)
!497 = !DILocation(line: 362, column: 7, scope: !496)
!498 = !DILocation(line: 363, column: 12, scope: !496)
!499 = !DILocation(line: 363, column: 25, scope: !496)
!500 = !DILocation(line: 363, column: 29, scope: !496)
!501 = !DILocation(line: 363, column: 22, scope: !496)
!502 = !DILocation(line: 363, column: 36, scope: !496)
!503 = !DILocation(line: 363, column: 40, scope: !496)
!504 = !DILocation(line: 363, column: 47, scope: !496)
!505 = !DILocation(line: 363, column: 60, scope: !496)
!506 = !DILocation(line: 363, column: 58, scope: !496)
!507 = !DILocation(line: 363, column: 11, scope: !496)
!508 = !DILocation(line: 363, column: 9, scope: !496)
!509 = !DILocation(line: 365, column: 11, scope: !413)
!510 = !DILocation(line: 365, column: 15, scope: !413)
!511 = !DILocation(line: 365, column: 22, scope: !413)
!512 = !DILocation(line: 365, column: 3, scope: !413)
!513 = !DILocation(line: 365, column: 8, scope: !413)
!514 = !DILocation(line: 366, column: 9, scope: !413)
!515 = !DILocation(line: 366, column: 2, scope: !413)
!516 = distinct !DISubprogram(name: "ring_buf_consume", scope: !7, file: !7, line: 378, type: !360, scopeLine: 379, flags: DIFlagPrototyped, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition, unit: !0, retainedNodes: !26)
!517 = !DILocalVariable(name: "rb", arg: 1, scope: !516, file: !7, line: 378, type: !85)
!518 = !DILocation(line: 378, column: 54, scope: !516)
!519 = !DILocalVariable(name: "size", arg: 2, scope: !516, file: !7, line: 378, type: !3)
!520 = !DILocation(line: 378, column: 65, scope: !516)
!521 = !DILocalVariable(name: "read_idx", scope: !516, file: !7, line: 380, type: !3)
!522 = !DILocation(line: 380, column: 9, scope: !516)
!523 = !DILocation(line: 380, column: 37, scope: !516)
!524 = !DILocation(line: 380, column: 41, scope: !516)
!525 = !DILocation(line: 103, column: 75, scope: !249, inlinedAt: !526)
!526 = distinct !DILocation(line: 380, column: 20, scope: !516)
!527 = !DILocation(line: 108, column: 10, scope: !249, inlinedAt: !526)
!528 = !DILocation(line: 108, column: 9, scope: !249, inlinedAt: !526)
!529 = !DILocation(line: 380, column: 20, scope: !516)
!530 = !DILocation(line: 383, column: 20, scope: !516)
!531 = !DILocation(line: 383, column: 24, scope: !516)
!532 = !DILocation(line: 383, column: 49, scope: !516)
!533 = !DILocation(line: 383, column: 60, scope: !516)
!534 = !DILocation(line: 383, column: 58, scope: !516)
!535 = !DILocation(line: 383, column: 66, scope: !516)
!536 = !DILocation(line: 383, column: 70, scope: !516)
!537 = !DILocation(line: 83, column: 59, scope: !290, inlinedAt: !538)
!538 = distinct !DILocation(line: 383, column: 34, scope: !516)
!539 = !DILocation(line: 83, column: 82, scope: !290, inlinedAt: !538)
!540 = !DILocation(line: 85, column: 9, scope: !290, inlinedAt: !538)
!541 = !DILocation(line: 85, column: 20, scope: !290, inlinedAt: !538)
!542 = !DILocation(line: 85, column: 18, scope: !290, inlinedAt: !538)
!543 = !DILocation(line: 85, column: 15, scope: !290, inlinedAt: !538)
!544 = !DILocation(line: 87, column: 26, scope: !290, inlinedAt: !538)
!545 = !DILocation(line: 87, column: 35, scope: !290, inlinedAt: !538)
!546 = !DILocation(line: 87, column: 32, scope: !290, inlinedAt: !538)
!547 = !DILocation(line: 87, column: 41, scope: !290, inlinedAt: !538)
!548 = !DILocation(line: 87, column: 49, scope: !290, inlinedAt: !538)
!549 = !DILocation(line: 87, column: 47, scope: !290, inlinedAt: !538)
!550 = !DILocation(line: 87, column: 55, scope: !290, inlinedAt: !538)
!551 = !DILocation(line: 87, column: 9, scope: !290, inlinedAt: !538)
!552 = !DILocation(line: 112, column: 60, scope: !398, inlinedAt: !553)
!553 = distinct !DILocation(line: 383, column: 2, scope: !516)
!554 = !DILocation(line: 112, column: 78, scope: !398, inlinedAt: !553)
!555 = !DILocation(line: 117, column: 2, scope: !407, inlinedAt: !553)
!556 = !DILocation(line: 118, column: 7, scope: !398, inlinedAt: !553)
!557 = !DILocation(line: 118, column: 3, scope: !398, inlinedAt: !553)
!558 = !DILocation(line: 118, column: 5, scope: !398, inlinedAt: !553)
!559 = !DILocation(line: 384, column: 1, scope: !516)
