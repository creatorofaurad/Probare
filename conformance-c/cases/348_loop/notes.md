# 348_loop

while loop over parameter n: unbounded, so the unwind assertion is
refuted at K=8 -> UNKNOWN bound_insufficient (T7, D8). Was
`unsupported loop_requires_T7` under T5; T7 supersedes it.

Compiled with clang 22.1.8 (Fedora 22.1.8-4.fc44):
  clang -O0 -g -Xclang -disable-O0-optnone -S -emit-llvm program.c
  opt -passes=mem2reg -S
