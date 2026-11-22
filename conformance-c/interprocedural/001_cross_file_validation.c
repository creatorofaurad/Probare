#include <stdint.h>

uint32_t clamp_index(uint32_t raw) {
    if (raw >= 8U) {
        return 0U;
    }
    return raw;
}

/* 001: Validator clamps index < 8; caller trusts callee postcondition. Expected: PROVED */
int cross_file_validation(uint32_t raw) {
    int buf[8];
    uint32_t idx = clamp_index(raw);
    buf[idx] = 42;
    return buf[idx];
}
