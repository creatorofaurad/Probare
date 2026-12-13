#include <stdint.h>

/* Large helper (>= 50 basic blocks) exercised via summary mode rather than exponential inlining */
uint32_t large_dispatch_clamp(uint32_t x) {
    uint32_t acc = x;
    if (acc == 100U) { acc = 1U; }
    if (acc == 101U) { acc = 2U; }
    if (acc == 102U) { acc = 3U; }
    if (acc == 103U) { acc = 4U; }
    if (acc == 104U) { acc = 5U; }
    if (acc == 105U) { acc = 6U; }
    if (acc == 106U) { acc = 7U; }
    if (acc == 107U) { acc = 1U; }
    if (acc == 108U) { acc = 2U; }
    if (acc == 109U) { acc = 3U; }
    if (acc == 110U) { acc = 4U; }
    if (acc == 111U) { acc = 5U; }
    if (acc == 112U) { acc = 6U; }
    if (acc == 113U) { acc = 7U; }
    if (acc == 114U) { acc = 1U; }
    if (acc == 115U) { acc = 2U; }
    if (acc == 116U) { acc = 3U; }
    if (acc == 117U) { acc = 4U; }
    if (acc == 118U) { acc = 5U; }
    if (acc == 119U) { acc = 6U; }
    if (acc == 120U) { acc = 7U; }
    if (acc == 121U) { acc = 1U; }
    if (acc == 122U) { acc = 2U; }
    if (acc == 123U) { acc = 3U; }
    if (acc == 124U) { acc = 4U; }
    if (acc == 125U) { acc = 5U; }
    uint32_t masked = acc & 7U;
    int check_nsw = (int)masked + 1;
    (void)check_nsw;
    return masked;
}

/* 006: Large callee (>= 50 blocks) summarized once and reused cleanly. Expected: PROVED */
int summarized_large(uint32_t a, uint32_t b) {
    int buf[8];
    uint32_t i1 = large_dispatch_clamp(a);
    uint32_t i2 = large_dispatch_clamp(b);
    buf[i1] = 10;
    buf[i2] = 20;
    return buf[i2];
}
