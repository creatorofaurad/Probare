#include <stdint.h>

extern void __probare_ptr_size(const void *p, uint64_t min_bytes);
extern int copy_from_user(void *to, const void *from, uint64_t n);

/* 008: Pointer lacks __user annotation, but copy_from_user marks source as User-class.
 * Subsequent direct re-reads of uptr are subject to hostile user mutation. Expected: REFUTED */
int implicit_user_cast(const uint32_t *uptr) {
    uint32_t tmp = 0U;
    int ktable[8];
    __probare_ptr_size(uptr, 4ULL);
    (void)copy_from_user(&tmp, uptr, 4ULL);
    uint32_t n1 = *uptr;
    if (n1 >= 8U) {
        return 0;
    }
    uint32_t n2 = *uptr;
    ktable[n2] = (int)tmp;
    return 1;
}
