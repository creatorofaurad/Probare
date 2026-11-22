#include <stdbool.h>
#include <stdint.h>

extern void __probare_requires(bool cond);

void write_slot_checked(uint32_t idx) {
    int slots[8];
    __probare_requires(idx < 8U);
    slots[idx] = 1;
}

/* 002: Caller passes idx up to 16, violating callee's __probare_requires(idx < 8). Expected: REFUTED */
int precondition_violation(uint32_t user_idx) {
    if (user_idx > 16U) {
        return 0;
    }
    write_slot_checked(user_idx);
    return 1;
}
