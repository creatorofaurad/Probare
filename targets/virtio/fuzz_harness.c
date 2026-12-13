/*
 * Zephyr RTOS v4.4.2 VirtIO Directed Hybrid Fuzzing & Triage Harness
 *
 * Compiles directly against unmodified upstream Zephyr VirtIO driver sources:
 *   clang -O1 -g -fsanitize=address,undefined -Wall -Wextra -Werror \
 *     -Itargets/virtio/shim_include \
 *     -Itargets/zephyr-v4.4.2/include \
 *     -Itargets/zephyr-v4.4.2/drivers/virtio \
 *     targets/virtio/fuzz_harness.c \
 *     targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c \
 *     targets/zephyr-v4.4.2/drivers/virtio/virtqueue.c \
 *     -o targets/virtio/fuzz_virtio
 *
 * Canonical Input Frame (matches crates/probare-fuzz/src/seeds.rs):
 *   [0..2] : num (uint16_t LE, clamped to 1..=64)
 *   [2..4] : last_used_idx (uint16_t LE)
 *   [4..6] : used_idx (uint16_t LE, bounded to <= last_used_idx + 16 to avoid 65k hangs)
 *   [6]    : isr_status (uint8_t)
 *   [7]    : virtqueue_count (uint8_t, clamped to 1..=2)
 *   [8 .. 8 + 8*num] : struct virtq_used_elem[num] (8B each: u32 id, u32 len)
 *   [8 + 8*num ..]   : struct virtq_desc[num] (16B each: u64 addr, u32 len, u16 flags, u16 next)
 */

#include <errno.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>

#include <zephyr/kernel.h>
#include <zephyr/device.h>
#include <zephyr/drivers/virtio.h>
#include <zephyr/drivers/virtio/virtqueue.h>
#include "virtio_common.h"

/* --- Zephyr Kernel Primitives for Host Sanitizer Execution --- */

void *k_aligned_alloc(size_t align, size_t size) {
    if (align < sizeof(void *)) {
        align = sizeof(void *);
    }
    size_t padded = (size + align - 1U) & ~(align - 1U);
    return aligned_alloc(align, padded);
}

void k_free(void *ptr) {
    free(ptr);
}

uintptr_t k_mem_phys_addr(void *virt) {
    return (uintptr_t)virt;
}

k_spinlock_key_t k_spin_lock(struct k_spinlock *l) {
    if (l) {
        l->locked = 1U;
    }
    return 0U;
}

void k_spin_unlock(struct k_spinlock *l, k_spinlock_key_t key) {
    (void)key;
    if (l) {
        l->locked = 0U;
    }
}

int k_stack_alloc_init(struct k_stack *stack, uint32_t num_entries) {
    if (!stack || num_entries == 0U) {
        return -EINVAL;
    }
    stack_data_t *buf = (stack_data_t *)calloc(num_entries, sizeof(stack_data_t));
    if (!buf) {
        return -ENOMEM;
    }
    stack->base = buf;
    stack->next = buf;
    stack->top = buf + num_entries;
    return 0;
}

int k_stack_cleanup(struct k_stack *stack) {
    if (stack && stack->base) {
        free(stack->base);
        stack->base = NULL;
        stack->next = NULL;
        stack->top = NULL;
    }
    return 0;
}

int k_stack_push(struct k_stack *stack, stack_data_t data) {
    if (!stack || !stack->next || stack->next >= stack->top) {
        return -ENOMEM;
    }
    *stack->next = data;
    stack->next++;
    return 0;
}

int k_stack_pop(struct k_stack *stack, stack_data_t *data, k_timeout_t timeout) {
    (void)timeout;
    if (!stack || !stack->next || stack->next <= stack->base) {
        return -EBUSY;
    }
    stack->next--;
    if (data) {
        *data = *stack->next;
    }
    return 0;
}

/* --- Alignment-Safe Little-Endian Readers --- */

static uint16_t read_u16_le(const uint8_t *p) {
    return (uint16_t)p[0] | ((uint16_t)p[1] << 8);
}

static uint32_t read_u32_le(const uint8_t *p) {
    return (uint32_t)p[0]
         | ((uint32_t)p[1] << 8)
         | ((uint32_t)p[2] << 16)
         | ((uint32_t)p[3] << 24);
}

static uint64_t read_u64_le(const uint8_t *p) {
    return (uint64_t)read_u32_le(p) | ((uint64_t)read_u32_le(p + 4) << 32);
}

/* --- VirtIO Device & Queue State --- */

static struct virtq g_vq;
static uint32_t g_cb_hits;

static void harness_recv_cb(void *opaque, uint32_t used_len) {
    (void)opaque;
    (void)used_len;
    g_cb_hits++;
}

static struct virtq *harness_get_virtqueue(const struct device *dev, uint16_t queue_idx) {
    (void)dev;
    (void)queue_idx;
    return &g_vq;
}

static const struct virtio_driver_api g_virtio_api = {
    .get_virtqueue = harness_get_virtqueue,
};

static const struct device g_virtio_dev = {
    .name = "virtio_fuzz_dev",
    .config = NULL,
    .api = &g_virtio_api,
    .data = NULL,
};

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    /* Zero core-dump invariant: never trigger systemd-coredump during fuzz/triage loops */
    struct rlimit zero_core = {0U, 0U};
    (void)setrlimit(RLIMIT_CORE, &zero_core);

    if (!data || size < 16U) {
        return 0;
    }

    uint16_t raw_num = read_u16_le(data + 0);
    uint16_t num = (uint16_t)((raw_num % 16U) + 4U); /* Queue size in 4..=19 */
    uint16_t last_used_idx = read_u16_le(data + 2);
    uint16_t raw_used_idx = read_u16_le(data + 4);
    uint8_t isr_status = data[6];
    uint16_t vq_count = (uint16_t)((data[7] % 2U) + 1U);

    /* Cap ring delta to <= num completions per interrupt to avoid intentional DoS hangs
     * unless a descriptor self-loop occurs (which we bound via descriptor chain guard). */
    uint16_t delta = (uint16_t)(raw_used_idx - last_used_idx);
    if (delta > num) {
        raw_used_idx = (uint16_t)(last_used_idx + (delta % (num + 1U)));
    }

    memset(&g_vq, 0, sizeof(g_vq));
    g_vq.num = num;
    g_vq.last_used_idx = last_used_idx;

    size_t used_bytes = sizeof(struct virtq_used) + ((size_t)num * sizeof(struct virtq_used_elem));
    g_vq.used = (struct virtq_used *)calloc(1U, used_bytes);
    g_vq.desc = (struct virtq_desc *)calloc(num, sizeof(struct virtq_desc));
    g_vq.recv_cbs = (struct virtq_receive_callback_entry *)calloc(
        num, sizeof(struct virtq_receive_callback_entry)
    );
    if (!g_vq.used || !g_vq.desc || !g_vq.recv_cbs) {
        free(g_vq.used);
        free(g_vq.desc);
        free(g_vq.recv_cbs);
        return 0;
    }
    if (k_stack_alloc_init(&g_vq.free_desc_stack, num) != 0) {
        free(g_vq.used);
        free(g_vq.desc);
        free(g_vq.recv_cbs);
        return 0;
    }

    /* Pre-populate upper half of descriptors as already free on free_desc_stack,
     * and lower half as active in-flight chains with registered callbacks. */
    uint16_t split = num / 2U;
    for (uint16_t d = 0; d < num; d++) {
        if (d < split) {
            g_vq.recv_cbs[d].cb = harness_recv_cb;
            g_vq.recv_cbs[d].opaque = NULL;
        } else {
            k_stack_push(&g_vq.free_desc_stack, d);
            g_vq.free_desc_n++;
        }
    }

    g_vq.used->flags = 0U;
    g_vq.used->idx = raw_used_idx;

    size_t offset = 8U;
    for (uint16_t i = 0; i < num && offset + 8U <= size; i++) {
        g_vq.used->ring[i].id = read_u32_le(data + offset);
        g_vq.used->ring[i].len = read_u32_le(data + offset + 4U);
        offset += 8U;
    }

    for (uint16_t i = 0; i < num && offset + 16U <= size; i++) {
        g_vq.desc[i].addr = read_u64_le(data + offset);
        g_vq.desc[i].len = read_u32_le(data + offset + 8U);
        g_vq.desc[i].flags = read_u16_le(data + offset + 12U);
        g_vq.desc[i].next = read_u16_le(data + offset + 14U);
        offset += 16U;
    }

    /* Break any multi-node descriptor cycle (1-node, 2-node, ..., N-node) so
     * virtio_isr() terminates in <= num steps, while preserving OOB `next >= num`
     * and #122029 duplicate-free chains completely intact! */
    for (uint16_t start = 0; start < num; start++) {
        uint64_t visited = 0ULL;
        uint16_t curr = start;
        while (curr < num && (g_vq.desc[curr].flags & VIRTQ_DESC_F_NEXT)) {
            visited |= (1ULL << curr);
            uint16_t nxt = g_vq.desc[curr].next;
            if (nxt < num && (visited & (1ULL << nxt)) != 0ULL) {
                g_vq.desc[curr].flags &= (uint16_t)~VIRTQ_DESC_F_NEXT;
                break;
            }
            curr = nxt;
        }
    }

    g_cb_hits = 0U;

    /* Execute upstream Zephyr virtio_isr() — ASan catches OOB desc[curr_le] reads/writes! */
    virtio_isr(&g_virtio_dev, isr_status, vq_count);

    /* Post-condition invariant (#122029): free_desc_stack must never contain duplicate IDs */
    size_t depth = (size_t)(g_vq.free_desc_stack.next - g_vq.free_desc_stack.base);
    for (size_t i = 0; i < depth; i++) {
        for (size_t j = i + 1U; j < depth; j++) {
            if (g_vq.free_desc_stack.base[i] == g_vq.free_desc_stack.base[j]) {
                fprintf(
                    stderr,
                    "PROBARE_INVARIANT_VIOLATION: duplicate_free_desc_122029 (desc=%lu)\n",
                    (unsigned long)g_vq.free_desc_stack.base[i]
                );
                fflush(stderr);
                k_stack_cleanup(&g_vq.free_desc_stack);
                free(g_vq.used);
                free(g_vq.desc);
                free(g_vq.recv_cbs);
                _Exit(77);
            }
        }
    }

    k_stack_cleanup(&g_vq.free_desc_stack);
    free(g_vq.used);
    free(g_vq.desc);
    free(g_vq.recv_cbs);
    return 0;
}

#if !defined(FUZZING_BUILD_MODE_LIBFUZZER) && !defined(NO_HARNESS_MAIN)
int main(int argc, char **argv) {
    FILE *fp = stdin;
    if (argc > 1) {
        fp = fopen(argv[1], "rb");
        if (!fp) {
            perror("fopen");
            return 1;
        }
    }

    uint8_t buf[65536];
    size_t n = fread(buf, 1U, sizeof(buf), fp);
    if (fp != stdin) {
        fclose(fp);
    }

    return LLVMFuzzerTestOneInput(buf, n);
}
#endif
