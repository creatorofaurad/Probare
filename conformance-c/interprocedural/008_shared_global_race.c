#include <stdint.h>

uint32_t g_shared_offset = 0U;

void writer_one(void) {
    g_shared_offset = 2U;
}

void writer_two(uint32_t bad) {
    g_shared_offset = bad;
}

/* 008: Two callees modify the same global; second write leaves g_shared_offset unbounded -> OOB REFUTED */
int shared_global_modification(uint32_t x) {
    int arr[8];
    writer_one();
    writer_two(x);
    arr[g_shared_offset] = 1;
    return 0;
}
