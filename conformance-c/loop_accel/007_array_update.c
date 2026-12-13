#include <stdint.h>

/* 007: Array recurrence loop (arr[i] = arr[i - 1] + 1) over 32 elements (> K=8) accelerated cleanly.
 * Expected: PROVED */
int array_update_loop(void) {
    int arr[32];
    arr[0] = 1;
    uint32_t i = 1U;
    while (i < 32U) {
        arr[i] = arr[i - 1U] + 1;
        i = i + 1U;
    }
    return arr[31];
}
