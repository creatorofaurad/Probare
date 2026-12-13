#include <stdint.h>

uint32_t external_helper_bad_idx(uint32_t seed) {
    if (seed > 4U) {
        return 12U;
    }
    return 9U;
}
