/*
 * Defensive Formal Verification Suite — Credibility Stack: DPDK + Zephyr + FreeRTOS (REMEDIATED)
 * Mathematically hardened fixes across all 6 vulnerabilities in DPDK, Zephyr, and FreeRTOS.
 */

#include <stdint.h>

extern void *dma_alloc_coherent(uint64_t size);

struct dpdk_inflight_shared {
    uint8_t desc0_inflight;
    uint8_t desc1_inflight;
};

struct zephyr_icmsg_shared {
    uint32_t pkt_len;
};

/* 1. Hardened DPDK-01: Single-fetch snapshot of `MAP_SHARED` inflight state + strict `num < p1_count` cap */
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

/* 2. Hardened DPDK-02: Saturating closed-interval `last_iova` (`[iova, last_iova]`) check */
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

/* 3. Hardened DPDK-03: Enforce `desc_len >= buf_offset` BEFORE `desc_len - buf_offset` subtraction */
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

/* 4. Hardened ZEPHYR-01: Enforce `wNdpIndex + ndp_wLength <= len` in `verify_nth16` */
uint32_t
verify_zephyr_usb_ncm_oob_patched(uint16_t wNdpIndex, uint16_t ndp_wLength, uint32_t seed) {
    uint32_t ntb_frame[8];
    ntb_frame[0] = seed;      ntb_frame[1] = seed ^ 1U;
    ntb_frame[2] = seed ^ 2U; ntb_frame[3] = seed ^ 3U;
    ntb_frame[4] = seed ^ 4U; ntb_frame[5] = seed ^ 5U;
    ntb_frame[6] = seed ^ 6U; ntb_frame[7] = seed ^ 7U;

    uint32_t len = 8U;
    if (wNdpIndex < 2U || ndp_wLength < 2U || ((uint32_t)wNdpIndex + (uint32_t)ndp_wLength) > len) {
        return 0U;
    }

    return ntb_frame[(uint32_t)wNdpIndex + (uint32_t)ndp_wLength - 1U];
}

/* 5. Hardened ZEPHYR-04: Validate signed `int ret > 0` and bounded `ret <= CFG_RX_BUF_SIZE` before cast */
uint8_t
verify_zephyr_ipc_icmsg_double_fetch_patched(uint8_t seed) {
    struct zephyr_icmsg_shared *shm =
        (struct zephyr_icmsg_shared *)dma_alloc_coherent(sizeof(struct zephyr_icmsg_shared));
    uint8_t rx_buffer[4];
    rx_buffer[0] = seed;      rx_buffer[1] = seed ^ 1U;
    rx_buffer[2] = seed ^ 2U; rx_buffer[3] = seed ^ 3U;

    uint32_t avail_len = shm->pkt_len;
    if (avail_len == 0U || avail_len > 4U) {
        return 0U;
    }

    uint32_t read_len = shm->pkt_len;
    int ret = (read_len > 4U) ? -12 : (int)read_len;
    if (ret <= 0 || (uint32_t)ret > 4U) {
        return 0U;
    }

    uint32_t len = (uint32_t)ret;
    return rx_buffer[len - 1U];
}

/* 6. Hardened FREERTOS-02: Reject `uxStackDepth == 0` and guard `uxStackDepth > MAX_BYTES / sizeof(StackType_t)` */
uint32_t
verify_freertos_tasks_stack_patched(uint32_t uxStackDepth, uint32_t seed) {
    uint32_t pxStack[4];
    pxStack[0] = seed;      pxStack[1] = seed ^ 1U;
    pxStack[2] = seed ^ 2U; pxStack[3] = seed ^ 3U;

    if (uxStackDepth == 0U || uxStackDepth > (16U / 4U)) {
        return 0U;
    }

    return pxStack[uxStackDepth - 1U];
}
