#include <stdint.h>

/* 008: Differential regression pair: v2 changes `< 64U` clamp to `<= 64U` (diverges at n == 64).
 * Standalone: PROVED; Differential(clamp_v1, clamp_v2_buggy): REFUTED */
uint32_t clamp_v1(uint32_t n) {
    if (n < 64U) {
        return n;
    }
    return 63U;
}

uint32_t clamp_v2_buggy(uint32_t n) {
    if (n <= 64U) {
        return n;
    }
    return 63U;
}
