/*
 * Defensive Formal Verification Suite — Target 7: FreeRTOS Kernel 83a45bf (REMEDIATED)
 * Mathematically hardened fixes across FREERTOS-01, FREERTOS-02, and FREERTOS-03.
 */

#include <stdint.h>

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

uint8_t
verify_freertos_queue_static_patched(uint32_t uxQueueLength, uint32_t uxItemSize, uint8_t item_byte) {
    uint8_t pucQueueStorage[16];
    pucQueueStorage[0] = 0U;  pucQueueStorage[1] = 0U;  pucQueueStorage[2] = 0U;  pucQueueStorage[3] = 0U;
    pucQueueStorage[4] = 0U;  pucQueueStorage[5] = 0U;  pucQueueStorage[6] = 0U;  pucQueueStorage[7] = 0U;
    pucQueueStorage[8] = 0U;  pucQueueStorage[9] = 0U;  pucQueueStorage[10] = 0U; pucQueueStorage[11] = 0U;
    pucQueueStorage[12] = 0U; pucQueueStorage[13] = 0U; pucQueueStorage[14] = 0U; pucQueueStorage[15] = 0U;

    /* Hardened fix: guard `(MAX_STORAGE / uxQueueLength) >= uxItemSize` before multiplication! */
    if (uxQueueLength < 2U || uxItemSize == 0U || uxItemSize > 8U || uxQueueLength > (16U / uxItemSize)) {
        return 0U;
    }

    if (uxQueueLength >= 3U) {
        uint64_t end_off = 2ULL * (uint64_t)uxItemSize + (uint64_t)uxItemSize - 1ULL;
        pucQueueStorage[end_off] = item_byte;
    }
    return pucQueueStorage[0];
}

uint8_t
verify_freertos_stream_msg_underflow_patched(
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

    /* Hardened fix: require `xBytesAvailable >= sbBYTES_TO_STORE_MESSAGE_LENGTH` (`4U`) before subtraction! */
    if (xBytesAvailable < 4U || xBytesAvailable > 8U ||
        xBufferLengthBytes == 0U || xBufferLengthBytes > 12U ||
        xNextMessageLength == 0U) {
        return 0U;
    }

    uint32_t rem_avail = xBytesAvailable - 4U;
    uint32_t msg_len = (xNextMessageLength > xBufferLengthBytes) ? 0U : xNextMessageLength;
    uint32_t xCount = (msg_len < rem_avail) ? msg_len : rem_avail;
    if (xCount == 0U) {
        return 0U;
    }

    return stream_ring[xCount - 1U];
}
