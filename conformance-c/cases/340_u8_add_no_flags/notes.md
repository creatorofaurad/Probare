# 340_u8_add_no_flags

u8 (unsigned int) addition with no nsw/nuw flags; no obligations => unknown

Compiled with clang 22.1.8 (Fedora 22.1.8-4.fc44):
  clang -O0 -g -Xclang -disable-O0-optnone -S -emit-llvm program.c
  opt -passes=mem2reg -S
