#include <stdint.h>

extern void __probare_ptr_size(const volatile void *p, uint64_t min_bytes);

/* 010: Mixed shared + private pointers in same function: private local stays cached while
 * unlocked volatile pointer gets fresh symbols and triggers OOB. Expected: REFUTED */
int mixed_shared_private(const volatile uint32_t *shared_p) {
    int private_buf[8];
    __probare_ptr_size(shared_p, 4ULL);
    uint32_t safe_local = 3U;
    private_buf[safe_local] = 10;
    int acc = private_buf[safe_local];
    if (*shared_p < 8U) {
        uint32_t again = *shared_p;
        private_buf[again] = 20;
        acc += private_buf[again];
    }
    return acc;
}
