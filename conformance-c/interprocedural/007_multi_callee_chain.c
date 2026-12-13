#include <stdint.h>

uint32_t decoy_large_offset(void) {
    int g[1];
    g[0] = 100;
    return (uint32_t)g[0];
}

uint32_t leaf_const_two(void) {
    int g[1];
    g[0] = 2;
    return (uint32_t)g[0];
}

uint32_t mid_add_three(void) {
    int g[1];
    g[0] = 3;
    return leaf_const_two() + (uint32_t)g[0];
}

/* 007: 3-level call chain (top -> mid -> leaf = 5 < 8), with distinct per-function summaries.
 * Expected: PROVED */
int multi_callee_chain(void) {
    int slots[8];
    uint32_t idx = mid_add_three();
    slots[idx] = 55;
    return slots[idx];
}
