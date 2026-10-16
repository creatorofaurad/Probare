# 420_counted_loop

`for (i=0;i<4;i++) s+=i;` with the default unwind bound (8 > 4):
the 5th..8th loop copies are unreachable, so the unwinding assertion is
UNSAT and every nsw obligation holds => proved (T7, D8, spec test 1).

Hand derivation: s = 0+1+2+3 = 6, no i32 overflow, loop terminates after 4
iterations (<= 8).

Compiled with clang 22.1.8 (Fedora 22.1.8-4.fc44):
  clang -O0 -g -Xclang -disable-O0-optnone -S -emit-llvm program.c
  opt -passes=mem2reg -S
