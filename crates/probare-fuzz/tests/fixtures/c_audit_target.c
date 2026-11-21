#include <stdint.h>

int clamp_safe(int x) {
    if (x > 0 && x < 1000) {
        return (10000 / x) + x;
    }
    return 0;
}

int parse_packet(uint32_t magic, uint32_t idx) {
    volatile int slots[4];
    slots[0] = 1;
    slots[1] = 2;
    slots[2] = 3;
    slots[3] = 4;
    if (magic == 0x50524231U) {
        if (idx >= 4U && idx < 16U) {
            slots[idx] = 0x77;
            return slots[0];
        }
    }
    return slots[idx & 3U];
}
