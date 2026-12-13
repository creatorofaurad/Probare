#include <stdint.h>

/* 004: Two coupled induction variables (i++, j--) preserve i + j == n across 60 iterations.
 * Expected: PROVED */
int multi_induction(uint32_t n) {
    int arr[64];
    if (n == 0U || n > 60U) {
        return 0;
    }
    uint32_t i = 0U;
    uint32_t j = n;
    while (i < n) {
        i = i + 1U;
        j = j - 1U;
    }
    arr[i + j] = 77;
    return arr[i + j];
}
