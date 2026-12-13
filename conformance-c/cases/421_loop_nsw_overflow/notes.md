# 421_loop_nsw_overflow

`for (i=0;i<3;i++) s += 1073741824;` overflows i32 on the second
iteration (2^30 + 2^30 = 2^31 > i32::MAX), so the `add nsw` obligation is
refuted inside the unwind bound (3 <= 8) => refuted (T7.R004, spec test 3).

Hand derivation: s_0=0, s_1=2^30, s_2=2^30+2^30=2^31, which is outside
i32's range, so the nsw flag is violated.

Compiled with clang 22.1.8 (Fedora 22.1.8-4.fc44):
  clang -O0 -g -Xclang -disable-O0-optnone -S -emit-llvm program.c
  opt -passes=mem2reg -S
