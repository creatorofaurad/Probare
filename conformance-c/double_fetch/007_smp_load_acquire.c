#include <stdint.h>

extern void __probare_ptr_size(const void *p, uint64_t min_bytes);
extern uint32_t smp_load_acquire_u32(const uint32_t *p);

/* 007: Two independent smp_load_acquire reads of shared index -> TOCTOU OOB. Expected: REFUTED */
int smp_load_acquire_double_read(const uint32_t *shared_slot) {
    int ring[8];
    __probare_ptr_size(shared_slot, 4ULL);
    uint32_t s1 = smp_load_acquire_u32(shared_slot);
    if (s1 >= 8U) {
        return 0;
    }
    uint32_t s2 = smp_load_acquire_u32(shared_slot);
    ring[s2] = 11;
    return 1;
}
