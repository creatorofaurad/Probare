#include <stdint.h>

/* 008: Non-constant data-dependent step falls back safely to bounded K-unrolling.
 * Expected: PROVED */
int non_constant_step(void) {
    uint8_t steps[4];
    steps[0] = 1U;
    steps[1] = 1U;
    steps[2] = 1U;
    steps[3] = 1U;
    uint8_t i = 0U;
    while (i < 4U) {
        i = (uint8_t)(i + steps[i]);
    }
    return (int)i;
}
