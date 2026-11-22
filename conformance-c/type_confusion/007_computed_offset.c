#include <stdint.h>

struct dyn_node {
    uint64_t hdr;
    uint64_t data;
};

extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t dyn_offset);

/* 007: container_of with non-constant runtime-computed offset cannot statically resolve compatibility.
 * Expected: UNKNOWN */
int computed_offset_container_of(uint64_t runtime_off) {
    struct dyn_node node;
    node.hdr = 1ULL;
    node.data = 2ULL;
    void *p = __probare_container_of(&node, 1U, 1U, runtime_off);
    return (p != 0) ? 1 : 0;
}
