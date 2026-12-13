#include <stdint.h>

#define IKOT_THREAD_CONTROL 1U
#define IKOT_TASK_CONTROL   2U

struct ipc_port_sim {
    uint32_t ip_bits;
    uint32_t ip_kotype;
};

extern void __probare_set_type_id(void *port, uint32_t kotype);
extern void *__probare_container_of(const void *port, uint32_t expected_kotype, uint32_t field_tid, uint64_t offset);

/* 005: XNU Mach port allocated with kotype=IKOT_TASK_CONTROL dispatched as IKOT_THREAD_CONTROL.
 * Expected: REFUTED (TypeConfusion) */
int mach_port_kotype_mismatch(void) {
    struct ipc_port_sim port;
    port.ip_bits = 1U;
    port.ip_kotype = IKOT_TASK_CONTROL;
    __probare_set_type_id(&port, IKOT_TASK_CONTROL);
    void *thread_kobj = __probare_container_of(&port, IKOT_THREAD_CONTROL, 0U, 0ULL);
    return (thread_kobj != 0) ? 1 : 0;
}
