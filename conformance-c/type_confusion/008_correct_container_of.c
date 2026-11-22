#include <stddef.h>
#include <stdint.h>

struct common_hdr {
    uint64_t magic;
};

struct derived_dev {
    struct common_hdr hdr; /* embedded at offset 0 */
    uint64_t dev_id;
};

extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 008: Valid polymorphic container_of: derived_dev (tid 2) embeds common_hdr (tid 1) at offset 0.
 * Compatible check succeeds even though actual_type (2) != base_hdr (1). Expected: PROVED */
int correct_container_of(void) {
    struct derived_dev dev;
    dev.dev_id = 7ULL;
    /* target_tid=1 (struct.common_hdr), field_tid=1 (struct.common_hdr), offset=0 */
    struct common_hdr *h = (struct common_hdr *)__probare_container_of(&dev.hdr, 1U, 1U, 0ULL);
    return (h != NULL) ? 0 : -1;
}
