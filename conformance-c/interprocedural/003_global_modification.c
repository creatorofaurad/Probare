#include <stdint.h>

uint32_t g_slot_idx = 0U;

void mutate_global(uint32_t v) {
    g_slot_idx = v;
}

/* 003: Callee modifies g_slot_idx; caller reads g_slot_idx after call -> OOB. Expected: REFUTED */
int global_modification(uint32_t attacker_val) {
    int table[8];
    g_slot_idx = 0U;
    mutate_global(attacker_val);
    table[g_slot_idx] = 99;
    return 0;
}
