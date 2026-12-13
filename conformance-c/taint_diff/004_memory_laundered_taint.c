#include <stdint.h>

extern uint32_t get_user_u32(const void *uptr);
extern void privileged_msr_write(uint32_t val);

/* 004: User taint stored to stack memory and reloaded before privileged MSR write.
 * Expected: REFUTED (TaintSink) */
int memory_laundered_taint(const void *uptr) {
    uint32_t scratch[2];
    scratch[0] = get_user_u32(uptr);
    scratch[1] = 0U;
    uint32_t laundered = scratch[0] + 1U;
    privileged_msr_write(laundered);
    return 0;
}
