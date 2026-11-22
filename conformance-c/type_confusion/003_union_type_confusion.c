#include <stdint.h>

struct union_box {
    uint64_t raw_payload;
};

extern void __probare_set_type_id(void *obj, uint32_t type_id);
extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 003: Union written as integer member (type_id 10) and read/downcast as pointer member (type_id 20).
 * Expected: REFUTED (TypeConfusion) */
int union_type_confusion(void) {
    struct union_box u;
    u.raw_payload = 0x41414141ULL;
    __probare_set_type_id(&u, 10U);
    void *as_ptr_member = __probare_container_of(&u, 20U, 20U, 0ULL);
    return (as_ptr_member != 0) ? 1 : 0;
}
