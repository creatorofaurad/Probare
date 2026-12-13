#include <stdint.h>

/* 001: uint8_t counter reaches 255 (beyond K=16 horizon); arr[i + 1] = arr[256] OOB.
 * Expected: REFUTED */
int uint8_wrap(uint8_t limit) {
    int arr[256];
    uint8_t i = 0U;
    while (i < limit) {
        i = (uint8_t)(i + 1U);
    }
    arr[(uint32_t)i + 1U] = 42;
    return 0;
}
