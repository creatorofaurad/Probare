#include <stdint.h>

extern int copy_from_user(void *to, const __attribute__((address_space(1))) void *from, uint64_t n);
extern void commit_creds_uid(uint32_t uid);

/* 001: Untrusted user payload flows into commit_creds_uid without authorization guard.
 * Expected: REFUTED (TaintSink) */
int user_taint_to_cred_sink(const __attribute__((address_space(1))) uint32_t *uptr) {
    uint32_t uid = 0U;
    copy_from_user(&uid, uptr, 4ULL);
    commit_creds_uid(uid);
    return 0;
}
