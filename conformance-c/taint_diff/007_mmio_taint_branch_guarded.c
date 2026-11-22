#include <stdint.h>

extern uint32_t mmio_read32(const __attribute__((address_space(3))) uint32_t *bar);
extern void __probare_ptr_size(const __attribute__((address_space(3))) void *p, uint64_t min_bytes);
extern int ns_capable(int cap);
extern void privileged_msr_write(uint32_t val);

/* 007: MMIO register read gated by ns_capable(21) authorization check.
 * Expected: PROVED */
int mmio_taint_branch_guarded(const __attribute__((address_space(3))) uint32_t *bar) {
    __probare_ptr_size(bar, 4ULL);
    uint32_t status = mmio_read32(bar);
    if (ns_capable(21) != 0) {
        privileged_msr_write(status);
    }
    return 0;
}
