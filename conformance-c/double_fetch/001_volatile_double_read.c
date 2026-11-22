#include <stdint.h>

extern void __probare_ptr_size(const volatile void *p, uint64_t min_bytes);

/* 001: Volatile shared memory read twice (TOCTOU -> OOB). Expected: REFUTED */
int volatile_double_read(const volatile uint32_t *shared_len) {
    int buf[16];
    __probare_ptr_size(shared_len, 4ULL);
    uint32_t n1 = *shared_len;
    if (n1 >= 16U) {
        return 0;
    }
    uint32_t n2 = *shared_len;
    buf[n2] = 42;
    return 1;
}
