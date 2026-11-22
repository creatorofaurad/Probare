#include <stdint.h>

extern int copy_from_user(void *to, const __attribute__((address_space(1))) void *from, uint64_t n);
extern int capable(int cap);
extern void commit_creds_uid(uint32_t uid);

/* 002: User payload into commit_creds_uid dominated by capable(CAP_SYS_ADMIN=21) guard.
 * Expected: PROVED */
int capable_guarded_sink(const __attribute__((address_space(1))) uint32_t *uptr) {
    uint32_t uid = 0U;
    copy_from_user(&uid, uptr, 4ULL);
    if (!capable(21)) {
        return -1;
    }
    commit_creds_uid(uid);
    return 0;
}
