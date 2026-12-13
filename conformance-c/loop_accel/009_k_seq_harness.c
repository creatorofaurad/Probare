#include <stdint.h>

extern void *kmalloc(uint64_t size, uint32_t flags);
extern void kfree(void *ptr);

/* 009: 4-step symbolic driver operation sequence (alloc -> free -> use) triggers UAF.
 * Expected: REFUTED */
int k_seq_driver_ops(uint8_t op0, uint8_t op1, uint8_t op2) {
    int *ctx = (int *)kmalloc(16ULL, 0U);
    ctx[0] = 1;
    if (op0 == 1U) {
        ctx[1] = 2;
    }
    if (op1 == 2U) {
        kfree(ctx);
    }
    if (op2 == 3U) {
        return ctx[0];
    }
    return 0;
}
