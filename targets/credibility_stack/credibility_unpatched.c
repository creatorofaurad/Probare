/*
 * Defensive Formal Verification Suite — Credibility Stack: DPDK + Zephyr + FreeRTOS (UNPATCHED)
 * Covers 6 real-world vulnerabilities across DPDK v26.11-rc4, Zephyr v4.5.99, and FreeRTOS 83a45bf:
 *   1. DPDK-01 (`lib/vhost/vhost_user.c:2221-2265`, `vhost_check_queue_inflights_split`):
 *      Two-pass `MAP_SHARED` Double-Fetch TOCTOU on `inflight_split->desc[i].inflight` without
 *      checking `num < resubmit_num` -> heap buffer overflow on `resubmit_list`.
 *   2. DPDK-02 (`lib/vhost/iotlb.c:330`, `vhost_user_iotlb_cache_remove`):
 *      `if (iova + size < node->iova) break;` 64-bit unsigned overflow (`CWE-190`) + `<` vs `<=`
 *      off-by-one -> stale IOTLB translation survives invalidation (`CWE-416`/`CWE-672`).
 *   3. DPDK-03 (`lib/vhost/virtio_net.c:1131, 1144`, `virtio_dev_rx_batch_packed`):
 *      `uint64_t avail = lens[i] - buf_offset` (`buf_offset = 12`) unsigned underflow when
 *      `1 <= lens[i] <= 11` -> host OOB write past tiny descriptor buffer (`CWE-191`/`CWE-787`).
 *   4. ZEPHYR-01 (`subsys/usb/device_next/class/usbd_cdc_ncm.c:404-415, 456-471`):
 *      `verify_nth16` validates `wNdpIndex <= len - 16` and `wLength >= 16` without checking
 *      `wNdpIndex + wLength <= len` -> OOB read past NTB buffer in `check_frame` (`CWE-125`).
 *   5. ZEPHYR-04 (`subsys/ipc/ipc_service/lib/icmsg.c:156, 259-296`, `mbox_callback_process`):
 *      AMP shared-SRAM Double-Fetch TOCTOU (`data_available` vs `pbuf_read` returning `-ENOMEM`)
 *      assigned to `uint32_t len = 0xFFFFFFF4` and passed to `cb->received` (`CWE-195`/`CWE-125`).
 *   6. FREERTOS-02 (`tasks.c:1663, 1845` & `queue.c:448`, `prvCreateTask`):
 *      Unchecked `uxStackDepth * sizeof(StackType_t)` 32-bit multiplication overflow and
 *      `uxStackDepth == 0` underflow on `pxStack[uxStackDepth - 1]` (`CWE-190`/`CWE-787`).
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

/* 1. DPDK-01: `lib/vhost/vhost_user.c:2221-2265` two-pass `MAP_SHARED` Double-Fetch TOCTOU */
uint16_t
verify_dpdk_vhost_inflight_unpatched(uint16_t seed) {
    struct dpdk_inflight_shared *inflight =
        (struct dpdk_inflight_shared *)dma_alloc_coherent(sizeof(struct dpdk_inflight_shared));
    /* Pass 1 counts `resubmit_num == 1`, allocating a 1-element `resubmit_list` */
    uint16_t resubmit_list[1];
    resubmit_list[0] = seed;

    uint16_t p1_count = (inflight->desc0_inflight == 1U ? 1U : 0U)
                      + (inflight->desc1_inflight == 1U ? 1U : 0U);
    if (p1_count != 1U) {
        return 0U;
    }

    /* Pass 2 (vhost_user.c:2253-2261): re-fetches `MAP_SHARED` `inflight` without `num < p1_count`! */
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

    /* iotlb.c:330: `if (iova + size < node->iova) break;` wraps mod 2^64! */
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

    uint64_t buf_offset = 12ULL; /* sizeof(struct virtio_net_hdr_mrg_rxbuf) */
    if (desc_len == 0ULL || desc_len > 16ULL || pkt_len == 0ULL || pkt_len > 8ULL) {
        return 0U;
    }

    /* virtio_net.c:1131: `lens[i] - buf_offset` underflows to ~UINT64_MAX when `1 <= desc_len <= 11`! */
    uint64_t avail = desc_len - buf_offset;
    if (pkt_len > avail) {
        return 0U;
    }

    guest_desc[buf_offset + pkt_len - 1ULL] = payload_byte;
    return guest_desc[0];
}

/* 4. ZEPHYR-01: `subsys/usb/device_next/class/usbd_cdc_ncm.c:404-415` missing `wNdpIndex + wLength <= len` */
uint32_t
verify_zephyr_usb_ncm_oob_unpatched(uint16_t wNdpIndex, uint16_t ndp_wLength, uint32_t seed) {
    uint32_t ntb_frame[8];
    ntb_frame[0] = seed;      ntb_frame[1] = seed ^ 1U;
    ntb_frame[2] = seed ^ 2U; ntb_frame[3] = seed ^ 3U;
    ntb_frame[4] = seed ^ 4U; ntb_frame[5] = seed ^ 5U;
    ntb_frame[6] = seed ^ 6U; ntb_frame[7] = seed ^ 7U;

    uint32_t len = 8U;
    /* verify_nth16 checks `wNdpIndex <= len - 2` and `ndp_wLength >= 2`, omitting `wNdpIndex + ndp_wLength <= len`! */
    if (wNdpIndex < 2U || (uint32_t)wNdpIndex > (len - 2U) || ndp_wLength < 2U || ndp_wLength > 6U) {
        return 0U;
    }

    return ntb_frame[(uint32_t)wNdpIndex + (uint32_t)ndp_wLength - 1U];
}

/* 5. ZEPHYR-04: `subsys/ipc/ipc_service/lib/icmsg.c:259-296` AMP shared-SRAM Double-Fetch `-ENOMEM` -> `0xFFFFFFF4` */
uint8_t
verify_zephyr_ipc_icmsg_double_fetch_unpatched(uint8_t seed) {
    struct zephyr_icmsg_shared *shm =
        (struct zephyr_icmsg_shared *)dma_alloc_coherent(sizeof(struct zephyr_icmsg_shared));
    uint8_t rx_buffer[4];
    rx_buffer[0] = seed;      rx_buffer[1] = seed ^ 1U;
    rx_buffer[2] = seed ^ 2U; rx_buffer[3] = seed ^ 3U;

    /* Fetch #1 (data_available, icmsg.c:274): sees valid packet length in 1..4 */
    uint32_t avail_len = shm->pkt_len;
    if (avail_len == 0U || avail_len > 4U) {
        return 0U;
    }

    /* Fetch #2 (pbuf_read, icmsg.c:279): remote core races `pkt_len > 4` -> returns `-ENOMEM` (-12) */
    uint32_t read_len = shm->pkt_len;
    int ret = (read_len > 4U) ? -12 : (int)read_len;

    /* icmsg.c:279,282: stores `int` into `uint32_t len`, checks only `len == 0`! */
    uint32_t len = (uint32_t)ret;
    if (len == 0U) {
        return 0U;
    }

    return rx_buffer[len - 1U];
}

/* 6. FREERTOS-02: `tasks.c:1663, 1845` `uxStackDepth * 4` 32-bit wraparound & `uxStackDepth == 0` underflow */
uint32_t
verify_freertos_tasks_stack_unpatched(uint32_t uxStackDepth, uint32_t seed) {
    uint32_t pxStack[4]; /* 16 bytes max static/heap stack allocation */
    pxStack[0] = seed;      pxStack[1] = seed ^ 1U;
    pxStack[2] = seed ^ 2U; pxStack[3] = seed ^ 3U;

    /* tasks.c:1845: `uxStackDepth * sizeof(StackType_t)` wraps in 32-bit without division guard,
     * and `uxStackDepth == 0` passes `0 <= 16` then underflows `pxStack[0 - 1]`! */
    uint32_t alloc_bytes = uxStackDepth * 4U;
    if (alloc_bytes > 16U) {
        return 0U;
    }

    return pxStack[uxStackDepth - 1U];
}
