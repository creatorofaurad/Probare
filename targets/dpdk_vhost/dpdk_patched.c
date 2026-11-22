/*
 * Defensive Formal Verification Suite — Target 5: DPDK v26.11-rc4 (REMEDIATED)
 * Mathematically hardened fixes across DPDK-01, DPDK-02, DPDK-03, and DPDK-04.
 */

#include <stdint.h>

extern void *dma_alloc_coherent(uint64_t size);

struct dpdk_inflight_shared {
    uint8_t desc0_inflight;
    uint8_t desc1_inflight;
};

uint16_t
verify_dpdk_vhost_inflight_patched(uint16_t seed) {
    struct dpdk_inflight_shared *inflight =
        (struct dpdk_inflight_shared *)dma_alloc_coherent(sizeof(struct dpdk_inflight_shared));
    uint16_t resubmit_list[1];
    resubmit_list[0] = seed;

    uint8_t d0 = inflight->desc0_inflight;
    uint8_t d1 = inflight->desc1_inflight;
    uint16_t p1_count = (d0 == 1U ? 1U : 0U) + (d1 == 1U ? 1U : 0U);
    if (p1_count != 1U) {
        return 0U;
    }

    uint16_t num = 0U;
    if (d0 == 1U && num < p1_count) {
        resubmit_list[num] = 0U;
        num += 1U;
    }
    if (d1 == 1U && num < p1_count) {
        resubmit_list[num] = 1U;
        num += 1U;
    }
    return resubmit_list[0];
}

uint64_t
verify_dpdk_iotlb_remove_wrap_patched(uint64_t iova, uint64_t size, uint64_t node_iova, uint64_t seed) {
    uint64_t stale_iotlb_guard[2];
    stale_iotlb_guard[0] = seed;
    stale_iotlb_guard[1] = seed ^ 0x55ULL;

    if (size < 2ULL || node_iova != iova) {
        return 0ULL;
    }

    uint64_t last_iova = (iova > UINT64_MAX - (size - 1ULL)) ? UINT64_MAX : (iova + size - 1ULL);
    int broke_before_evict = (last_iova < node_iova) ? 1 : 0;
    uint64_t stale_survives = broke_before_evict ? 2ULL : 0ULL;
    return stale_iotlb_guard[stale_survives];
}

uint8_t
verify_dpdk_rx_batch_underflow_patched(uint64_t desc_len, uint64_t pkt_len, uint8_t payload_byte) {
    uint8_t guest_desc[16];
    guest_desc[0] = 0U;  guest_desc[1] = 0U;  guest_desc[2] = 0U;  guest_desc[3] = 0U;
    guest_desc[4] = 0U;  guest_desc[5] = 0U;  guest_desc[6] = 0U;  guest_desc[7] = 0U;
    guest_desc[8] = 0U;  guest_desc[9] = 0U;  guest_desc[10] = 0U; guest_desc[11] = 0U;
    guest_desc[12] = 0U; guest_desc[13] = 0U; guest_desc[14] = 0U; guest_desc[15] = 0U;

    uint64_t buf_offset = 12ULL;
    if (desc_len < buf_offset || desc_len > 16ULL || pkt_len == 0ULL || pkt_len > 8ULL) {
        return 0U;
    }

    uint64_t avail = desc_len - buf_offset;
    if (pkt_len > avail) {
        return 0U;
    }

    guest_desc[buf_offset + pkt_len - 1ULL] = payload_byte;
    return guest_desc[0];
}

uint64_t
verify_dpdk_vhost_crypto_zero_descs_patched(uint32_t dlen, uint64_t seed) {
    uint64_t local_descs[4];
    local_descs[0] = seed;        local_descs[1] = seed ^ 1ULL;
    local_descs[2] = seed ^ 2ULL; local_descs[3] = seed ^ 3ULL;

    if (dlen == 0U || dlen > 64U) {
        return 0ULL;
    }

    uint32_t nb_descs = dlen / 16U;
    uint32_t max_n_descs = nb_descs;

    /* Hardened fix: unconditionally abort (`return -1` / `0ULL`) when `nb_descs == 0 || nb_descs > MAX`! */
    if (nb_descs > 4U || nb_descs == 0U) {
        return 0ULL;
    }

    uint32_t last_idx = max_n_descs - 1U;
    return local_descs[last_idx];
}
