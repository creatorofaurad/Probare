#include <stddef.h>
#include <stdint.h>

struct list_head {
    uint64_t next;
    uint64_t prev;
};

struct inner_sub {
    uint64_t sub_id;
    struct list_head link; /* offset 8 */
};

struct outer_wrong {
    uint64_t pad0;
    uint64_t pad1;
    uint64_t pad2;
    struct list_head link; /* offset 24 */
};

extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 009: Nested container_of chain resolving inner sub-object cleanly, then downcasting to wrong outer container.
 * Expected: REFUTED (TypeConfusion) */
int nested_container_confusion(void) {
    struct inner_sub sub;
    sub.sub_id = 9ULL;
    /* Step 1: valid container_of(&sub.link, inner_sub [tid 2], list_head [tid 1], 8) */
    struct inner_sub *ok_inner = (struct inner_sub *)__probare_container_of(&sub.link, 2U, 1U, 8ULL);
    /* Step 2: invalid outer container_of(ok_inner, outer_wrong [tid 3], list_head [tid 1], 24) */
    struct outer_wrong *bad_outer = (struct outer_wrong *)__probare_container_of(ok_inner, 3U, 1U, 24ULL);
    return (bad_outer != NULL) ? 1 : 0;
}
