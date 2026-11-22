/*
 * Defensive Formal Verification Suite — Linux Kernel 7.4.0-rc3 (UNPATCHED)
 * Covers 5 kernel vulnerabilities across `io_uring/` and `drivers/vhost/`:
 *   1. IO_URING-1 (`io_uring/kbuf.c:36-61, 211, 266`):
 *      Shared-memory Double-Fetch TOCTOU on user-mmap'd `io_uring_buf_ring`:
 *      `io_ring_buffer_select` reads `buf[0].len` (Fetch #1), then `io_kbuf_inc_commit`
 *      re-reads `buf[k].len` (Fetch #2) in a `while (len)` loop WITHOUT checking
 *      `bl->head != br->tail`, advancing `bl->head` past `br->tail` and wrapping
 *      `(__u16)(tail - head)` to `<= 65535` OOB ring slots!
 *   2. VHOST-1 (`drivers/vhost/vhost.c:3205-3220`, `vhost_add_used_n_in_order`):
 *      Single subtraction `if (next >= vq->num) next -= vq->num;` instead of
 *      `(start + nheads[i]) & (vq->num - 1)` when `nheads[i] > vq->num` -> OOB
 *      `vq->used->ring[log_start]` dirty-log write!
 *   3. VHOST-2 (`drivers/vhost/vhost.c:1709-1712`, `vhost_process_iotlb_msg`):
 *      `VHOST_IOTLB_INVALIDATE` computes `last = msg->iova + msg->size - 1` without
 *      checking 64-bit unsigned overflow (`last < msg->iova`), leaving stale IOTLB
 *      mappings active when `msg->iova + msg->size - 1` wraps!
 *   4. VRINGH-1 (`drivers/vhost/vringh.c:256-290`, `slow_copy`):
 *      `rcheck` updates `range->offset` when crossing into a second guest IOVA range,
 *      but `slow_copy` calls `copy(vrh, dst, src, part)` with stale `src` computed
 *      from the first range's offset -> OOB read past range 1's host mapping!
 *   5. IO_URING-2 (`io_uring/rsrc.c:1525-1538`, `io_clone_buffers`):
 *      Copies transient request-scoped `imu` (`imu->is_kbuf == 1`) into a destination
 *      ring without rejecting `is_kbuf`; when the originating request completes and
 *      frees the transient buffer (`kfree`), the destination ring's access triggers
 *      a kernel Use-After-Free (`CWE-416`)!
 */

#include <stdint.h>

extern void *dma_alloc_coherent(uint64_t size);
extern void *kmalloc(uint64_t size);
extern void kfree(void *ptr);

struct io_uring_buf_shared {
    uint32_t len0;
    uint32_t len1;
};

/* 1. IO_URING-1: `io_uring/kbuf.c:36-61, 211, 266` Shared-Memory Double-Fetch TOCTOU */
uint32_t
verify_io_uring_kbuf_inc_unpatched(uint16_t br_tail, uint32_t seed) {
    struct io_uring_buf_shared *br =
        (struct io_uring_buf_shared *)dma_alloc_coherent(sizeof(struct io_uring_buf_shared));
    /* Valid submitted ring buffers: only `br_tail = 1` slot (`slot 0`) was published by userspace */
    uint32_t submitted_slots[2];
    submitted_slots[0] = seed;
    submitted_slots[1] = seed ^ 1U;

    if (br_tail != 1U) {
        return 0U;
    }
    uint16_t bl_head = 0U;

    /* Fetch #1 (kbuf.c:211): io_ring_buffer_select reads `buf0_len = 2` */
    uint32_t peek_len = br->len0;
    if (peek_len != 2U) {
        return 0U;
    }

    /* Transfer consumes `consumed = 2` bytes; io_kbuf_inc_commit (kbuf.c:42-59) runs
     * WITHOUT checking `bl_head != br_tail`, re-fetching `br->len0` and `br->len1`! */
    uint32_t rem = 2U;

    /* Commit step 0: userspace raced `br->len0` down from 2 to 1! */
    uint32_t c_len0 = br->len0;
    if (c_len0 == 0U) {
        return 0U;
    }
    uint32_t take0 = (rem < c_len0) ? rem : c_len0;
    if (c_len0 - take0 == 0U) {
        bl_head += 1U;
        rem -= take0;
    } else {
        rem = 0U;
    }

    /* Commit step 1: `rem == 1`, `bl_head == 1 == br_tail`, yet unpatched loop continues! */
    if (rem > 0U) {
        uint32_t c_len1 = br->len1;
        if (c_len1 > 0U) {
            uint32_t take1 = (rem < c_len1) ? rem : c_len1;
            if (c_len1 - take1 == 0U) {
                bl_head += 1U; /* bl_head becomes 2 > br_tail (1)! */
            }
        }
    }

    /* Next io_ring_buffers_peek (kbuf.c:266): `(__u16)(br_tail - bl_head)` wraps mod 2^16! */
    uint16_t nr_avail = (uint16_t)(br_tail - bl_head);
    if (nr_avail > 4U) {
        nr_avail = 4U;
    }
    return submitted_slots[nr_avail];
}

/* 2. VHOST-1: `drivers/vhost/vhost.c:3205-3220` (`vhost_add_used_n_in_order`) */
uint32_t
verify_vhost_add_used_n_unpatched(uint16_t start_init, uint16_t nheads0, uint32_t seed) {
    /* vq->num = 4 (`vq->used->ring[0..3]`) */
    uint32_t used_ring_log[4];
    used_ring_log[0] = seed;      used_ring_log[1] = seed ^ 1U;
    used_ring_log[2] = seed ^ 2U; used_ring_log[3] = seed ^ 3U;

    uint16_t vq_num = 4U;
    /* Concurrent avail->idx advance in get_rx_bufs (`quota = 1024`) yields `nheads0` up to 8 */
    if (start_init >= vq_num || nheads0 == 0U || nheads0 > 8U) {
        return 0U;
    }

    /* vhost.c:3210-3212: single subtraction fails when `start_init + nheads0 >= 2 * vq_num`! */
    uint16_t next = start_init + nheads0;
    if (next >= vq_num) {
        next -= vq_num;
    }
    uint16_t log_start = next;
    return used_ring_log[log_start];
}

/* 3. VHOST-2: `drivers/vhost/vhost.c:1709-1712` (`VHOST_IOTLB_INVALIDATE` `u64` wraparound) */
uint64_t
verify_vhost_iotlb_invalidate_unpatched(uint64_t msg_iova, uint64_t msg_size, uint64_t node_iova, uint64_t seed) {
    uint64_t stale_iotlb_guard[2];
    stale_iotlb_guard[0] = seed;
    stale_iotlb_guard[1] = seed ^ 0xCCULL;

    if (msg_size == 0ULL || node_iova < msg_iova) {
        return 0ULL;
    }
    /* Node `node_iova` lies inside mathematical invalidation interval `[msg_iova, msg_iova + msg_size)` */
    /* vhost.c:1711: computes `last = msg_iova + msg_size - 1` without overflow check! */
    uint64_t last = msg_iova + msg_size - 1ULL;
    int evicted = (node_iova >= msg_iova && node_iova <= last) ? 1 : 0;

    /* Invariant: since `node_iova >= msg_iova` and `msg_size = UINT64_MAX`, `node_iova` MUST be evicted
     * or the invalidation message must be rejected with `-EFAULT`! */
    uint64_t missed = (msg_size == UINT64_MAX && msg_iova > 1ULL && !evicted) ? 2ULL : 0ULL;
    return stale_iotlb_guard[missed];
}

/* 4. VRINGH-1: `drivers/vhost/vringh.c:256-290` (`slow_copy` stale host pointer across range boundary) */
uint8_t
verify_vringh_slow_copy_unpatched(uint32_t range2_delta, uint8_t seed) {
    uint8_t host_range1_map[8];
    host_range1_map[0] = seed;      host_range1_map[1] = seed ^ 1U;
    host_range1_map[2] = seed ^ 2U; host_range1_map[3] = seed ^ 3U;
    host_range1_map[4] = seed ^ 4U; host_range1_map[5] = seed ^ 5U;
    host_range1_map[6] = seed ^ 6U; host_range1_map[7] = seed ^ 7U;

    if (range2_delta == 0U || range2_delta > 4U) {
        return 0U;
    }
    /* Descriptor of 16B starts at offset 4 of `host_range1_map[8]`:
     * Part 1 copies 4B (`[4..7]`), advancing `src_off` to `8` (into disjoint Range 2,
     * yet `slow_copy` never recomputes `src` from `addr + range2.offset`, reading `host_range1_map[8]` OOB!). */
    uint32_t src_off = 4U;
    uint8_t b0 = host_range1_map[src_off];
    src_off += 4U; /* crosses out of `host_range1_map[8]`! */
    uint8_t b1 = host_range1_map[src_off];
    return b0 ^ b1;
}

/* 5. IO_URING-2: `io_uring/rsrc.c:1525-1538` (`io_clone_buffers` transient `is_kbuf` Use-After-Free) */
uint32_t
verify_io_uring_clone_kbuf_unpatched(uint8_t imu_is_kbuf, uint32_t payload) {
    uint32_t *transient_kbuf = (uint32_t *)kmalloc(sizeof(uint32_t));
    *transient_kbuf = payload;

    /* io_clone_buffers (rsrc.c:1525) copies `imu` into dst_ctx WITHOUT rejecting `imu_is_kbuf != 0` */
    uint32_t *cloned_ref = transient_kbuf;

    /* Originating uring_cmd completes and frees its request-scoped transient kbuf */
    if (imu_is_kbuf != 0U) {
        kfree(transient_kbuf);
    }

    /* Destination ring subsequently accesses `cloned_ref` -> UseAfterFree! */
    return *cloned_ref;
}
