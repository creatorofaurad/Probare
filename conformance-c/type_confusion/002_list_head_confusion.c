#include <stddef.h>
#include <stdint.h>

struct list_head {
    uint64_t next;
    uint64_t prev;
};

struct sock_entry {
    uint64_t sk_cookie;
    struct list_head node; /* offset 8 */
};

struct file_entry {
    uint64_t f_flags;
    uint64_t f_mode;
    struct list_head node; /* offset 16 */
};

extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 002: list_head embedded at different offsets in two structs; wrong container downcast.
 * Expected: REFUTED (TypeConfusion) */
int list_head_confusion(void) {
    struct sock_entry sk;
    sk.sk_cookie = 42ULL;
    /* target_tid=3 (struct.file_entry), field_tid=1 (struct.list_head), offset=16 */
    struct file_entry *bad = (struct file_entry *)__probare_container_of(
        &sk.node, 3U, 1U, offsetof(struct file_entry, node));
    return (bad != NULL) ? 1 : 0;
}
