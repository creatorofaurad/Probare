# 344_sdiv_guarded

i32 sdiv guarded against zero and INT_MIN/-1; proved

Compiled with clang 22.1.8 (Fedora 22.1.8-4.fc44):
  clang -O0 -g -Xclang -disable-O0-optnone -S -emit-llvm program.c
  opt -passes=mem2reg -S
