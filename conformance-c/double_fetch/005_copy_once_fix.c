#include <stdint.h>

extern void __probare_ptr_size(const volatile void *p, uint64_t min_bytes);

/* 005: Canonical single-fetch fix: copy volatile/shared value once to private stack local,
 * validate local, and index using local. Expected: PROVED */
int copy_once_fix(const volatile uint32_t *shared_idx) {
    int table[8];
    __probare_ptr_size(shared_idx, 4ULL);
    uint32_t local_idx = *shared_idx;
    if (local_idx >= 8U) {
        return 0;
    }
    table[local_idx] = 55;
    return table[local_idx];
}
