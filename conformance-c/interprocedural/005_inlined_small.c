#include <stdint.h>

uint32_t small_mask_helper(uint32_t x) {
    return x & 7U;
}

/* 005: Small callee (< 50 blocks) exact summary/inlining proves masked index < 8. Expected: PROVED */
int inlined_small(uint32_t x) {
    int arr[8];
    uint32_t idx = small_mask_helper(x);
    arr[idx] = 123;
    return arr[idx];
}
