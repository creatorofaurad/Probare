/*
 * Defensive Formal Verification Suite — Target 7: FreeRTOS Kernel 83a45bf (UNPATCHED)
 * Covers 3 distinct kernel vulnerabilities across `tasks.c`, `queue.c`, and `stream_buffer.c`:
 *   1. FREERTOS-01 (`tasks.c:1663, 1845`, `prvCreateTask` / `xTaskCreate`):
 *      Unchecked `uxStackDepth * sizeof(StackType_t)` 32-bit multiplication wraparound and
 *      `uxStackDepth == 0` underflow on `pxStack[uxStackDepth - 1]` (`CWE-190`/`CWE-787`).
 *   2. FREERTOS-02 (`queue.c:428, 595-597`, `xQueueGenericCreateStatic` + `prvInitialiseNewQueue`):
 *      Unlike dynamic `xQueueGenericCreate` (which checks `(SIZE_MAX / uxQueueLength) >= uxItemSize`),
 *      `xQueueGenericCreateStatic` omits multiplication overflow checking AND discards `(void)xQueueGenericReset`,
 *      allowing `uxQueueLength * uxItemSize` wraparound to write items past `pucQueueStorage` (`CWE-190`/`CWE-787`)!
 *   3. FREERTOS-03 (`stream_buffer.c:1297-1330`, `prvReadMessageFromBuffer`):
 *      Subtracts `xBytesAvailable -= sbBYTES_TO_STORE_MESSAGE_LENGTH` (`4`) WITHOUT checking
 *      `xBytesAvailable >= 4` -> unsigned `size_t` underflow (`~SIZE_MAX`), bypassing `configMIN`
 *      and reading past the stream ring backing buffer (`CWE-191`/`CWE-125`)!
 */

#include <stdint.h>

/* 1. FREERTOS-01: `tasks.c:1663, 1845` `uxStackDepth * 4` wraparound & `uxStackDepth == 0` underflow */
uint32_t
verify_freertos_tasks_stack_unpatched(uint32_t uxStackDepth, uint32_t seed) {
    uint32_t pxStack[4];
    pxStack[0] = seed;      pxStack[1] = seed ^ 1U;
    pxStack[2] = seed ^ 2U; pxStack[3] = seed ^ 3U;

    uint32_t alloc_bytes = uxStackDepth * 4U;
    if (alloc_bytes > 16U) {
        return 0U;
    }

    return pxStack[uxStackDepth - 1U];
}

/* 2. FREERTOS-02: `queue.c:428, 595-597` `xQueueGenericCreateStatic` unguarded `uxQueueLength * uxItemSize` */
uint8_t
verify_freertos_queue_static_unpatched(uint32_t uxQueueLength, uint32_t uxItemSize, uint8_t item_byte) {
    uint8_t pucQueueStorage[16];
    pucQueueStorage[0] = 0U;  pucQueueStorage[1] = 0U;  pucQueueStorage[2] = 0U;  pucQueueStorage[3] = 0U;
    pucQueueStorage[4] = 0U;  pucQueueStorage[5] = 0U;  pucQueueStorage[6] = 0U;  pucQueueStorage[7] = 0U;
    pucQueueStorage[8] = 0U;  pucQueueStorage[9] = 0U;  pucQueueStorage[10] = 0U; pucQueueStorage[11] = 0U;
    pucQueueStorage[12] = 0U; pucQueueStorage[13] = 0U; pucQueueStorage[14] = 0U; pucQueueStorage[15] = 0U;

    if (uxQueueLength < 2U || uxItemSize == 0U || uxItemSize > 8U) {
        return 0U;
    }
    /* Caller verified wrapped 32-bit byte product `uxQueueLength * uxItemSize <= 16` */
    uint32_t wrapped_storage_size = uxQueueLength * uxItemSize;
    if (wrapped_storage_size > 16U) {
        return 0U;
    }

    /* Enqueue up to 3rd slot (`slot_idx = 2`) when `uxQueueLength >= 3`:
     * e.g., `uxQueueLength = 0x20000001U, uxItemSize = 8U` -> `wrapped_storage_size = 8U <= 16U`,
     * yet `slot 2` writes at offset `2 * 8 + 7 = 23 >= 16` OOB! */
    if (uxQueueLength >= 3U) {
        uint64_t end_off = 2ULL * (uint64_t)uxItemSize + (uint64_t)uxItemSize - 1ULL;
        pucQueueStorage[end_off] = item_byte;
    }
    return pucQueueStorage[0];
}

/* 3. FREERTOS-03: `stream_buffer.c:1297-1330` `prvReadMessageFromBuffer` `xBytesAvailable -= 4` underflow */
uint8_t
verify_freertos_stream_msg_underflow_unpatched(
    uint32_t xBytesAvailable,
    uint32_t xNextMessageLength,
    uint32_t xBufferLengthBytes,
    uint8_t seed
) {
    uint8_t stream_ring[8];
    stream_ring[0] = seed;      stream_ring[1] = seed ^ 1U;
    stream_ring[2] = seed ^ 2U; stream_ring[3] = seed ^ 3U;
    stream_ring[4] = seed ^ 4U; stream_ring[5] = seed ^ 5U;
    stream_ring[6] = seed ^ 6U; stream_ring[7] = seed ^ 7U;

    /* Valid 8-byte ring (`xBytesAvailable` in 1..3 corrupted/raced < 4-byte message header size),
     * caller passed `xBufferLengthBytes = 12`! */
    if (xBytesAvailable == 0U || xBytesAvailable > 8U ||
        xBufferLengthBytes == 0U || xBufferLengthBytes > 12U ||
        xNextMessageLength == 0U) {
        return 0U;
    }

    /* stream_buffer.c:1306: subtracts 4 WITHOUT checking `xBytesAvailable >= 4`! */
    uint32_t rem_avail = xBytesAvailable - 4U;
    uint32_t msg_len = (xNextMessageLength > xBufferLengthBytes) ? 0U : xNextMessageLength;

    /* stream_buffer.c:1328: `xCount = configMIN(xNextMessageLength, xBytesAvailable)` */
    uint32_t xCount = (msg_len < rem_avail) ? msg_len : rem_avail;
    if (xCount == 0U) {
        return 0U;
    }

    return stream_ring[xCount - 1U];
}
