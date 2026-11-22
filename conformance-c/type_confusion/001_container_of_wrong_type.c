#include <stddef.h>
#include <stdint.h>

struct list_head {
    uint64_t next;
    uint64_t prev;
};

struct type_a {
    uint32_t tag_a;
    uint32_t pad_a;
    struct list_head list;
};

struct type_b {
    uint64_t secret_b;
    uint64_t extra_b;
    struct list_head list;
};

extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 001: container_of(ptr, struct type_b, list) where ptr actually points inside struct type_a.
 * Expected: REFUTED (TypeConfusion) */
int container_of_wrong_type(void) {
    struct type_a obj_a;
    obj_a.tag_a = 1U;
    /* target_tid=3 (struct.type_b), field_tid=1 (struct.list_head), offset=16 */
    struct type_b *confused = (struct type_b *)__probare_container_of(
        &obj_a.list, 3U, 1U, offsetof(struct type_b, list));
    return (confused != NULL) ? 0 : -1;
}
