/*
 * Defensive Formal Verification Suite — Apple XNU xnu-12377.1.9 (UNPATCHED)
 * Covers 5 distinct kernel vulnerabilities across Skywalk (`channel_ring.c`) and Mach IPC (`ipc_kmsg.c`):
 *   1. SKYWALK-0 / SKYWALK-2: `_KR_RXRING_VALIDATE` (channel_ring.c:956-973)
 *      - Omits `(_rh) >= _n` AND validates `head` against `ckr_khead` instead of `ckr_rhead`,
 *        allowing both out-of-bounds `ckr_rhead >= ckr_num_slots` and backward wrap across
 *        kernel-owned slots when `ckr_khead != ckr_rhead`.
 *   2. SKYWALK-1: `kr_internalize_metadata` (channel_ring.c:1697-1725) + `pbufpool.c:1637`
 *      - Shared-memory Double-Fetch TOCTOU on user-mapped `upkt->pkt_bufs_cnt` AND missing
 *        `bcnt == kpkt->pkt_bufs_cnt` check -> NULL `kbuf` dereference / OOB buflet walk.
 *   3. MACH-1: `ipc_kmsg_sign_descriptors` & `ipc_kmsg_strip_descriptors` (ipc_kmsg.c:596, 674)
 *      - Inner loop `for (j = 0; j < dsc->count; j++)` indexes `array[i]` / `ports[i]` using
 *        outer descriptor index `i` instead of `j` -> kernel heap OOB R/W when `i >= dsc->count`!
 *   4. MACH-2: `ipc_kmsg_trace_send` (ipc_kmsg.c:5520-5525)
 *      - Tests `if (src_port)` instead of `if (IPC_PORT_VALID(src_port))`, dereferencing
 *        `IP_DEAD` (`~0ULL`) when user sends `msgh_local_port = MACH_PORT_DEAD`.
 *   5. MACH-5: `ipc_kmsg_put_to_user` (ipc_kmsg.c:4810-4813)
 *      - Inverted unsigned subtraction `dctx_trailer_size -= recv_msg_size - usize` when
 *        `usize > recv_msg_size`, wrapping 32-bit unsigned arithmetic upward instead of shrinking!
 */

#include <stdint.h>

typedef uint32_t slot_idx_t;
#define NUM_SLOTS 8U

extern void *dma_alloc_coherent(uint64_t size);

/* 1. SKYWALK-0 & SKYWALK-2: `_KR_RXRING_VALIDATE` (`channel_ring.c:956-973`) */
uint32_t
verify_xnu_rxring_validate_unpatched(
    slot_idx_t ckr_khead,
    slot_idx_t ckr_ktail,
    slot_idx_t ckr_rhead_init,
    slot_idx_t ckr_rtail,
    slot_idx_t user_ring_head,
    slot_idx_t user_ring_tail,
    uint32_t slot_seed
) {
    uint32_t ckr_ksds[NUM_SLOTS];
    ckr_ksds[0] = slot_seed;      ckr_ksds[1] = slot_seed ^ 1U;
    ckr_ksds[2] = slot_seed ^ 2U; ckr_ksds[3] = slot_seed ^ 3U;
    ckr_ksds[4] = slot_seed ^ 4U; ckr_ksds[5] = slot_seed ^ 5U;
    ckr_ksds[6] = slot_seed ^ 6U; ckr_ksds[7] = slot_seed ^ 7U;

    if (ckr_khead >= NUM_SLOTS || ckr_ktail >= NUM_SLOTS ||
        ckr_rhead_init >= NUM_SLOTS || ckr_rtail >= NUM_SLOTS) {
        return 0U;
    }

    /* Verbatim `_KR_RXRING_VALIDATE` (channel_ring.c:956-973): omits `user_ring_head >= NUM_SLOTS`! */
    if (ckr_ktail >= ckr_khead) {
        if (user_ring_head < ckr_khead || user_ring_head > ckr_ktail) {
            return 0U;
        }
    } else {
        if (user_ring_head < ckr_khead && user_ring_head > ckr_ktail) {
            return 0U;
        }
    }
    if (user_ring_tail != ckr_rtail) {
        return 0U;
    }

    slot_idx_t ckr_rhead = user_ring_head;
    return ckr_ksds[ckr_rhead];
}

/* 2. SKYWALK-1: `kr_internalize_metadata` (`channel_ring.c:1697-1725`) Double-Fetch & missing `bcnt == kpkt_bufs_cnt` */
struct user_pkt_umd {
    uint16_t pkt_bufs_cnt;
    uint16_t pkt_bufs_max;
};

uint32_t
verify_xnu_kr_internalize_bufcnt_unpatched(uint16_t kpkt_bufs_max, uint16_t kpkt_bufs_cnt_init, uint32_t seed) {
    struct user_pkt_umd *upkt = (struct user_pkt_umd *)dma_alloc_coherent(sizeof(struct user_pkt_umd));
    uint32_t attached_buflets[4];
    attached_buflets[0] = seed;      attached_buflets[1] = seed ^ 1U;
    attached_buflets[2] = seed ^ 2U; attached_buflets[3] = seed ^ 3U;

    if (kpkt_bufs_max == 0U || kpkt_bufs_max > 4U ||
        kpkt_bufs_cnt_init == 0U || kpkt_bufs_cnt_init > 2U ||
        kpkt_bufs_cnt_init > kpkt_bufs_max) {
        return 0U;
    }

    /* Fetch #1 (pbufpool.c:1637): kernel attaches `nbfts` buflets (1..2) */
    uint16_t nbfts = upkt->pkt_bufs_cnt;
    if (nbfts == 0U || nbfts > 2U) {
        return 0U;
    }
    uint16_t kpkt_bufs_cnt = nbfts;

    /* Fetch #2 (channel_ring.c:1697-1701): re-reads `upkt->pkt_bufs_cnt` without checking `bcnt == kpkt_bufs_cnt`! */
    uint16_t bcnt = upkt->pkt_bufs_cnt;
    if (bcnt == 0U || bcnt > kpkt_bufs_max || upkt->pkt_bufs_max != kpkt_bufs_max) {
        return 0U;
    }

    /* Walks `bcnt` buflets, but only `kpkt_bufs_cnt` (`<= 2`) are non-NULL in the chain! */
    uint32_t null_deref_guard[2];
    null_deref_guard[0] = attached_buflets[0];
    null_deref_guard[1] = attached_buflets[1];
    uint32_t idx = (bcnt > kpkt_bufs_cnt) ? 2U : 0U;
    return null_deref_guard[idx];
}

/* 3. MACH-1: `ipc_kmsg_sign_descriptors` (`osfmk/ipc/ipc_kmsg.c:591-600`) outer-index `i` instead of `j` */
uint64_t
verify_xnu_ipc_kmsg_sign_desc_unpatched(uint32_t dsc_idx_i, uint32_t ool_port_count, uint64_t port_seed) {
    /* OOL port array allocated for `ool_port_count = 2` ports */
    uint64_t ool_port_array[2];
    ool_port_array[0] = port_seed;
    ool_port_array[1] = port_seed ^ 0xAAULL;

    if (ool_port_count == 0U || ool_port_count > 2U || dsc_idx_i >= 4U) {
        return 0ULL;
    }

    /* ipc_kmsg.c:596-598: `for (j = 0; j < dsc->count; j++) array[i].port = ports[i];`
     * Indexes `ool_port_array` with outer `dsc_idx_i` (0..3) instead of `j` (0..1)! */
    uint64_t last = 0ULL;
    if (ool_port_count >= 1U) {
        last = ool_port_array[dsc_idx_i];
    }
    return last;
}

/* 4. MACH-2: `ipc_kmsg_trace_send` (`osfmk/ipc/ipc_kmsg.c:5520-5525`) missing `IPC_PORT_VALID(src_port)` */
uint32_t
verify_xnu_ipc_kmsg_trace_send_unpatched(uint64_t msgh_local_port_raw, uint32_t qlimit_seed) {
    uint32_t valid_port_guard[2];
    valid_port_guard[0] = qlimit_seed;
    valid_port_guard[1] = qlimit_seed ^ 1U;

    /* `msgh_local_port_raw` after copyin can be `IP_NULL` (0), `IP_DEAD` (~0ULL), or valid kernel ptr */
    if (msgh_local_port_raw != 0ULL &&
        msgh_local_port_raw != ~0ULL &&
        msgh_local_port_raw != 0xFFFFFF8010002000ULL) {
        return 0U;
    }

    /* ipc_kmsg.c:5521: `if (src_port)` is TRUE for `IP_DEAD` (~0ULL), dereferencing ~0ULL! */
    if (msgh_local_port_raw != 0ULL) {
        uint32_t deref_dead = (msgh_local_port_raw == ~0ULL) ? 2U : 0U;
        return valid_port_guard[deref_dead];
    }
    return 0U;
}

/* 5. MACH-5: `ipc_kmsg_put_to_user` (`osfmk/ipc/ipc_kmsg.c:4810-4813`) inverted subtraction */
uint32_t
verify_xnu_ipc_kmsg_trailer_trunc_unpatched(
    uint32_t msg_body_size,
    uint32_t trailer_size,
    uint32_t recv_msg_size,
    uint32_t seed
) {
    uint32_t guard[2];
    guard[0] = seed;
    guard[1] = seed ^ 0x77U;

    if (msg_body_size > 1024U || trailer_size == 0U || trailer_size > 64U) {
        return 0U;
    }
    uint32_t usize = msg_body_size + trailer_size;
    if (recv_msg_size < msg_body_size || recv_msg_size >= usize) {
        return 0U;
    }

    uint32_t dctx_trailer_size = trailer_size;
    /* ipc_kmsg.c:4811: `dctx.dctx_trailer_size -= recv_bufs->recv_msg_size - usize;`
     * Since `usize > recv_msg_size`, `recv_msg_size - usize` wraps negative mod 2^32,
     * INCREASING `dctx_trailer_size` past `trailer_size` instead of shrinking it! */
    dctx_trailer_size -= (recv_msg_size - usize);

    uint32_t grew_oob = (dctx_trailer_size > trailer_size) ? 2U : 0U;
    return guard[grew_oob];
}
