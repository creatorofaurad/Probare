#include <stdint.h>

/* 003: Decrementing induction variable (count--) up to 1000 iterations exits at count == 0.
 * Expected: PROVED */
int decrement_to_zero(uint32_t count) {
    int arr[4];
    if (count == 0U || count > 1000U) {
        return 0;
    }
    while (count > 0U) {
        count = count - 1U;
    }
    arr[count] = 10;
    return arr[count];
}
