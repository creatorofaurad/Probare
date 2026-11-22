#include <stdint.h>

/* 002: uint16_t ring index with step=2 reaches 50000 (25000 iterations, far beyond K=16).
 * Expected: REFUTED */
int uint16_wrap(uint16_t limit) {
    int ring[2];
    if (limit != 50000U) {
        return 0;
    }
    uint16_t idx = 0U;
    while (idx < limit) {
        idx = (uint16_t)(idx + 2U);
    }
    if (idx == 50000U) {
        ring[2] = 99;
    }
    ring[0] = 1;
    return ring[0];
}
