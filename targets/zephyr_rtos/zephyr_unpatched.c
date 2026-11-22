/*
 * Defensive Formal Verification Suite — Target 6: Zephyr RTOS v4.5.99 (UNPATCHED)
 * Covers 4 distinct vulnerabilities across `subsys/usb/device_next/` and `subsys/ipc/`:
 *   1. ZEPHYR-01 (`subsys/usb/device_next/class/usbd_cdc_ncm.c:398-413, 452-466`):
 *      `verify_nth16` validates `wNdpIndex` and `wLength` separately without checking
 *      `wNdpIndex + wLength <= len` -> OOB read past NTB buffer in `check_frame` (`CWE-125`).
 *   2. ZEPHYR-02 (`subsys/usb/device_next/usbd_init.c:135-141`):
 *      When a USB class descriptor starts with `bAlternateSetting != 0` (`tmp_nif == 0`),
 *      `tmp_nif - 1` underflows `uint8_t` to `255` (`0xFF`), indexing `if_num_alt` / `BIT(inum)` OOB!
 *   3. ZEPHYR-03 (`subsys/usb/device_next/class/usbd_cdc_acm.c:950-956`, `cdc_acm_fifo_read`):
 *      Accepts signed `int size` without `size <= 0` guard -> `MIN(size - offset, head->len)`
 *      evaluates negative `int`, sign-extending to `~4 GB` `size_t` in `memcpy` (`CWE-195`/`CWE-787`)!
 *   4. ZEPHYR-04 (`subsys/ipc/ipc_service/lib/icmsg.c:259-296`, `mbox_callback_process`):
 *      AMP shared-SRAM Double-Fetch TOCTOU (`data_available` vs `pbuf_read` returning `-ENOMEM`)
 *      assigned to `uint32_t len = 0xFFFFFFF4` and passed to `cb->received` (`CWE-367`/`CWE-195`).
 */

#include <stdint.h>

extern void *dma_alloc_coherent(uint64_t size);

struct zephyr_icmsg_shared {
    uint32_t pkt_len;
};

/* 1. ZEPHYR-01: `usbd_cdc_ncm.c:398-413` missing `wNdpIndex + wLength <= len` */
uint32_t
verify_zephyr_usb_ncm_oob_unpatched(uint16_t wNdpIndex, uint16_t ndp_wLength, uint32_t seed) {
    uint32_t ntb_frame[8];
    ntb_frame[0] = seed;      ntb_frame[1] = seed ^ 1U;
    ntb_frame[2] = seed ^ 2U; ntb_frame[3] = seed ^ 3U;
    ntb_frame[4] = seed ^ 4U; ntb_frame[5] = seed ^ 5U;
    ntb_frame[6] = seed ^ 6U; ntb_frame[7] = seed ^ 7U;

    uint32_t len = 8U;
    if (wNdpIndex < 2U || (uint32_t)wNdpIndex > (len - 2U) || ndp_wLength < 2U || ndp_wLength > 6U) {
        return 0U;
    }

    return ntb_frame[(uint32_t)wNdpIndex + (uint32_t)ndp_wLength - 1U];
}

/* 2. ZEPHYR-02: `usbd_init.c:135-141` `bAlternateSetting != 0` when `tmp_nif == 0` underflows `uint8_t` */
uint8_t
verify_zephyr_usb_init_alt_underflow_unpatched(uint8_t tmp_nif, uint8_t bAlternateSetting, uint8_t seed) {
    uint8_t if_num_alt[8];
    if_num_alt[0] = seed;      if_num_alt[1] = seed ^ 1U;
    if_num_alt[2] = seed ^ 2U; if_num_alt[3] = seed ^ 3U;
    if_num_alt[4] = seed ^ 4U; if_num_alt[5] = seed ^ 5U;
    if_num_alt[6] = seed ^ 6U; if_num_alt[7] = seed ^ 7U;

    if (tmp_nif >= 8U) {
        return 0U;
    }

    uint8_t bInterfaceNumber;
    if (bAlternateSetting == 0U) {
        bInterfaceNumber = tmp_nif;
    } else {
        /* usbd_init.c:140: `tmp_nif - 1` wraps to 255 when `tmp_nif == 0`! */
        bInterfaceNumber = (uint8_t)(tmp_nif - 1U);
    }

    return if_num_alt[bInterfaceNumber];
}

/* 3. ZEPHYR-03: `usbd_cdc_acm.c:950-956` signed `int size < 0` in `cdc_acm_fifo_read` */
uint8_t
verify_zephyr_usb_cdc_acm_neg_size_unpatched(int32_t size, uint16_t head_len, uint8_t payload) {
    uint8_t rx_data[8];
    rx_data[0] = 0U; rx_data[1] = 0U; rx_data[2] = 0U; rx_data[3] = 0U;
    rx_data[4] = 0U; rx_data[5] = 0U; rx_data[6] = 0U; rx_data[7] = 0U;

    if (size == 0 || size > 8 || head_len == 0U || head_len > 8U) {
        return 0U;
    }

    /* usbd_cdc_acm.c:954: `len = MIN(size - offset, head->len)` with signed `int size < 0`! */
    int32_t rem = size;
    int32_t hlen = (int32_t)head_len;
    int32_t min_signed = (rem < hlen) ? rem : hlen;
    uint64_t copy_len = (uint64_t)(int64_t)min_signed;

    rx_data[copy_len - 1ULL] = payload;
    return rx_data[0];
}

/* 4. ZEPHYR-04: `icmsg.c:259-296` AMP shared-SRAM Double-Fetch `-ENOMEM` -> `0xFFFFFFF4` */
uint8_t
verify_zephyr_ipc_icmsg_double_fetch_unpatched(uint8_t seed) {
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
    uint32_t len = (uint32_t)ret;
    if (len == 0U) {
        return 0U;
    }

    return rx_buffer[len - 1U];
}
