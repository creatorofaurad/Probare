#include <stdint.h>

extern uint32_t get_user_u32(const void *uptr);
extern uint32_t __probare_sanitize_u32(uint32_t v);
extern void privileged_msr_write(uint32_t val);

/* 005: Tainted user input explicitly sanitized before reaching privileged sink.
 * Expected: PROVED */
int sanitized_bounds_sink(const void *uptr) {
    uint32_t raw = get_user_u32(uptr);
    uint32_t masked = __probare_sanitize_u32(raw & 7U);
    privileged_msr_write(masked);
    return 0;
}
