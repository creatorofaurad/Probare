#include <stdint.h>

struct cb_holder {
    uint64_t fn_addr;
};

extern void __probare_set_fn_sig(void *holder, uint32_t actual_sig);
extern int __probare_indirect_call_check(const void *holder, uint32_t callsite_expected_sig);

/* 006: Function pointer of signature `void (*)(int, int)` (sig 2) cast to `void (*)(int)` (sig 1) and called.
 * Expected: REFUTED (CfiViolation) */
int fn_ptr_cast_violation(void) {
    struct cb_holder cb;
    cb.fn_addr = 1ULL;
    __probare_set_fn_sig(&cb, 2U);
    return __probare_indirect_call_check(&cb, 1U);
}
