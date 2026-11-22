#include <stdint.h>

/* 010: uint8_t ring descriptor index wraps/reaches 255 and indexes ring[idx + 1] OOB.
 * Expected: REFUTED */
int wrap_and_oob(uint8_t head) {
    int ring[256];
    uint8_t cur = 0U;
    while (cur < head) {
        cur = (uint8_t)(cur + 1U);
    }
    ring[(uint32_t)cur + 1U] = 88;
    return 0;
}
