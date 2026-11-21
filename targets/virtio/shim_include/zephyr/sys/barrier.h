#ifndef ZEPHYR_SHIM_SYS_BARRIER_H_
#define ZEPHYR_SHIM_SYS_BARRIER_H_

static inline void barrier_dmem_fence_full(void) {
    __atomic_thread_fence(__ATOMIC_SEQ_CST);
}

#endif
