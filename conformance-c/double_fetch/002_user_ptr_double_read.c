#include <stdint.h>

#define __user __attribute__((address_space(1)))
extern void __probare_user_ptr_size(const uint32_t __user *p, uint64_t min_bytes);

/* 002: __user pointer read twice across window (authme pattern -> OOB). Expected: REFUTED */
int user_ptr_double_read(const uint32_t __user *uptr) {
    int slots[8];
    __probare_user_ptr_size(uptr, 4ULL);
    uint32_t check_val = *uptr;
    if (check_val >= 8U) {
        return -1;
    }
    uint32_t use_val = *uptr;
    slots[use_val] = 99;
    return 0;
}
