#include <stdint.h>

/* 006: Loop with early break condition at symbolic iteration > K=16 triggering post-loop OOB.
 * Expected: REFUTED */
int break_in_loop(uint32_t stop_at) {
    int buf[512];
    uint32_t i = 0U;
    while (i < 1000U) {
        if (i == stop_at) {
            break;
        }
        i = i + 1U;
    }
    buf[i] = 5;
    return 0;
}
