#include <stdint.h>

extern void __probare_ptr_size(const volatile void *p, uint64_t min_bytes);
extern void spin_lock(int *lock);
extern void spin_unlock(int *lock);

/* 009: Spinlock held across both reads of shared region prevents concurrent mutation.
 * Expected: PROVED */
int locked_shared_region(const volatile uint32_t *shared_idx, int *lock) {
    int slots[8];
    int out = 0;
    __probare_ptr_size(shared_idx, 4ULL);
    spin_lock(lock);
    uint32_t i1 = *shared_idx;
    if (i1 < 8U) {
        uint32_t i2 = *shared_idx;
        slots[i2] = 77;
        out = slots[i2];
    }
    spin_unlock(lock);
    return out;
}
