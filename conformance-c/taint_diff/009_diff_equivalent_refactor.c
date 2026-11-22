#include <stdint.h>

/* 009: Differential equivalence pair: bitwise mask vs modulo power-of-two refactor.
 * Standalone: PROVED; Differential(align_old, align_new): PROVED */
uint32_t align_old(uint32_t x) {
    return (x / 8U) * 8U;
}

uint32_t align_new(uint32_t x) {
    return x & ~7U;
}
