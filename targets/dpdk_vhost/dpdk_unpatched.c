/*
 * Defensive Formal Verification Suite — Target 5: DPDK v26.11-rc4 (UNPATCHED)
 * Covers 4 distinct vulnerabilities across `lib/vhost/`:
 *   1. DPDK-01 (`lib/vhost/vhost_user.c:2221-2265`, `vhost_check_queue_inflights_split`):
 *      Two-pass `MAP_SHARED` Double-Fetch TOCTOU on `inflight_split->desc[i].inflight` without
 *      checking `num < resubmit_num` -> heap buffer overflow on `resubmit_list`.
 *   2. DPDK-02 (`lib/vhost/iotlb.c:330`, `vhost_user_iotlb_cache_remove`):
 *      `if (iova + size < node->iova) break;` 64-bit unsigned overflow (`CWE-190`) + `<` vs `<=`
 *      off-by-one -> stale IOTLB translation survives invalidation (`CWE-672`).
 *   3. DPDK-03 (`lib/vhost/virtio_net.c:1131, 1144`, `virtio_dev_rx_batch_packed`):
 *      `uint64_t avail = lens[i] - buf_offset` (`buf_offset = 12`) unsigned underflow when
 *      `1 <= lens[i] <= 11` -> host OOB write past tiny descriptor buffer (`CWE-191`/`CWE-787`).
 *   4. DPDK-04 (`lib/vhost/vhost_crypto.c:1531-1552, 742`, `vhost_crypto_process_one_req` + `reach_inhdr`):
 *      When `0 < dlen < sizeof(struct vring_desc)`, `nb_descs == 0` logs `VC_LOG_ERR` WITHOUT
 *      `return -1;`, falling through to `reach_inhdr` which computes `head + (max_n_descs - 1)`
 *      (`0U - 1U = 0xFFFFFFFF`) -> +64 GB OOB read (`CWE-191`/`CWE-125`)!
 */

#include <stdint.h>

extern void *dma_alloc_coherent(uint64_t size);

struct dpdk_inflight_shared {
    uint8_t desc0_inflight;
    uint8_t desc1_inflight;
};

/* 1. DPDK-01: `lib/vhost/vhost_user.c:2221-2265` two-pass `MAP_SHARED` Double-Fetch TOCTOU */
uint16_t
verify_dpdk_vhost_inflight_unpatched(uint16_t seed) {
    struct dpdk_inflight_shared *inflight =
        (struct dpdk_inflight_shared *)dma_alloc_coherent(sizeof(struct dpdk_inflight_shared));
    uint16_t resubmit_list[1];
    resubmit_list[0] = seed;

    uint16_t p1_count = (inflight->desc0_inflight == 1U ? 1U : 0U)
                      + (inflight->desc1_inflight == 1U ? 1U : 0U);
    if (p1_count != 1U) {
        return 0U;
    }

    uint16_t num = 0U;
    if (inflight->desc0_inflight == 1U) {
        resubmit_list[num] = 0U;
        num += 1U;
    }
    if (inflight->desc1_inflight == 1U) {
        resubmit_list[num] = 1U;
        num += 1U;
    }
    return resubmit_list[0];
}

/* 2. DPDK-02: `lib/vhost/iotlb.c:330` `iova + size` `u64` wraparound in `vhost_user_iotlb_cache_remove` */
uint64_t
verify_dpdk_iotlb_remove_wrap_unpatched(uint64_t iova, uint64_t size, uint64_t node_iova, uint64_t seed) {
    uint64_t stale_iotlb_guard[2];
    stale_iotlb_guard[0] = seed;
    stale_iotlb_guard[1] = seed ^ 0x55ULL;

    if (size < 2ULL || node_iova != iova) {
        return 0ULL;
    }

    int broke_before_evict = ((iova + size) < node_iova) ? 1 : 0;
    uint64_t stale_survives = broke_before_evict ? 2ULL : 0ULL;
    return stale_iotlb_guard[stale_survives];
}

/* 3. DPDK-03: `lib/vhost/virtio_net.c:1131` `lens[i] - buf_offset` (`12`) `u64` underflow */
uint8_t
verify_dpdk_rx_batch_underflow_unpatched(uint64_t desc_len, uint64_t pkt_len, uint8_t payload_byte) {
    uint8_t guest_desc[16];
    guest_desc[0] = 0U;  guest_desc[1] = 0U;  guest_desc[2] = 0U;  guest_desc[3] = 0U;
    guest_desc[4] = 0U;  guest_desc[5] = 0U;  guest_desc[6] = 0U;  guest_desc[7] = 0U;
    guest_desc[8] = 0U;  guest_desc[9] = 0U;  guest_desc[10] = 0U; guest_desc[11] = 0U;
    guest_desc[12] = 0U; guest_desc[13] = 0U; guest_desc[14] = 0U; guest_desc[15] = 0U;

    uint64_t buf_offset = 12ULL;
    if (desc_len == 0ULL || desc_len > 16ULL || pkt_len == 0ULL || pkt_len > 8ULL) {
        return 0U;
    }

    uint64_t avail = desc_len - buf_offset;
    if (pkt_len > avail) {
        return 0U;
    }

    guest_desc[buf_offset + pkt_len - 1ULL] = payload_byte;
    return guest_desc[0];
}

/* 4. DPDK-04: `lib/vhost/vhost_crypto.c:1531-1552, 742` missing `return -1` when `nb_descs == 0` */
uint64_t
verify_dpdk_vhost_crypto_zero_descs_unpatched(uint32_t dlen, uint64_t seed) {
    uint64_t local_descs[4];
    local_descs[0] = seed;        local_descs[1] = seed ^ 1ULL;
    local_descs[2] = seed ^ 2ULL; local_descs[3] = seed ^ 3ULL;

    if (dlen == 0U || dlen > 64U) {
        return 0ULL;
    }

    uint32_t nb_descs = dlen / 16U; /* sizeof(struct vring_desc) == 16 */
    uint32_t max_n_descs = nb_descs;

    /* vhost_crypto.c:1532-1552: only returns -1 inside `if (nb_descs > 0)`! */
    if (nb_descs > 4U || nb_descs == 0U) {
        if (nb_descs > 0U) {
            return 0ULL;
        }
        /* BUG: falls through when `nb_descs == 0U`! */
    }

    /* vhost_crypto.c:742 (`reach_inhdr`): `last = head + (max_n_descs - 1)` -> `0U - 1U = 0xFFFFFFFF`! */
    uint32_t last_idx = max_n_descs - 1U;
    return local_descs[last_idx];
}
