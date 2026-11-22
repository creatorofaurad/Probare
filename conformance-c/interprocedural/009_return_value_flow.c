#include <stdint.h>

uint32_t compute_unchecked_offset(uint32_t base) {
    if (base > 100U) {
        return 16U;
    }
    return base + 16U;
}

/* 009: Callee return value (>= 16) flows directly into caller's 16-element buffer -> OOB REFUTED */
int return_value_flow(uint32_t b) {
    int buf[16];
    uint32_t off = compute_unchecked_offset(b);
    buf[off] = 7;
    return 0;
}
