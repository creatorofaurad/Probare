#include <stdint.h>

struct widget_ops {
    uint64_t fn_slot;
};

extern void __probare_set_fn_sig(void *slot_obj, uint32_t sig_id);
extern int __probare_indirect_call_check(const void *slot_obj, uint32_t expected_sig);

/* 004: Vtable slot corrupted to attacker-controlled signature (sig 999 != expected sig 1) before virtual call.
 * Expected: REFUTED (CfiViolation) */
int vtable_corruption(void) {
    struct widget_ops ops;
    ops.fn_slot = 0xdeadbeefULL;
    /* Corrupted vtable entry carries invalid signature 999 instead of expected signature 1 */
    __probare_set_fn_sig(&ops, 999U);
    return __probare_indirect_call_check(&ops, 1U);
}
