#include <stdint.h>

uint32_t recursive_walk(uint32_t depth) {
    if (depth == 0U) {
        return 0U;
    }
    return 1U + recursive_walk(depth - 1U);
}

/* 004: Recursive call graph cycle treated via conservative external_call_havoc -> unchecked index REFUTED */
int recursive_havoc(uint32_t d) {
    int arr[8];
    uint32_t r = recursive_walk(d);
    arr[r] = 7;
    return 0;
}
