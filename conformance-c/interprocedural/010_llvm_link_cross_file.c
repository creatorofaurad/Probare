#include <stdint.h>

extern uint32_t external_helper_bad_idx(uint32_t seed);

/* 010: Cross-file caller linked with 010_llvm_link_helper.c via llvm-link -> OOB REFUTED */
int llvm_link_cross_file(uint32_t seed) {
    int packet[8];
    uint32_t idx = external_helper_bad_idx(seed);
    packet[idx] = 1;
    return 0;
}
