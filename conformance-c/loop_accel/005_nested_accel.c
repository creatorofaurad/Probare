#include <stdint.h>

/* 005: Nested loops: inner loop and outer uint8_t loop both accelerated, exposing OOB at outer=255.
 * Expected: REFUTED */
int nested_accel(uint8_t outer_lim) {
    int buf[256];
    uint8_t outer = 0U;
    while (outer < outer_lim) {
        uint8_t inner = 0U;
        while (inner < 4U) {
            inner = (uint8_t)(inner + 1U);
        }
        outer = (uint8_t)(outer + 1U);
    }
    buf[(uint32_t)outer + 1U] = 13;
    return 0;
}
