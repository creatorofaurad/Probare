#include <stdint.h>

extern void __probare_ptr_size(const void *p, uint64_t min_bytes);
extern int32_t READ_ONCE_i32(const int32_t *p);

/* 003: READ_ONCE double-fetch triggering signed overflow on second fetch. Expected: REFUTED */
int32_t read_once_double_fetch(const int32_t *hdr_len) {
    __probare_ptr_size(hdr_len, 4ULL);
    int32_t first = READ_ONCE_i32(hdr_len);
    if (first < 0 || first > 1024) {
        return 0;
    }
    int32_t second = READ_ONCE_i32(hdr_len);
    return second + 2147480000;
}
