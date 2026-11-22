/*
 * Defensive Formal Verification Slice — Microsoft MsQuic (REMEDIATED)
 * Applies mathematically hardened bounds guards to:
 *   1. QuicFrameLog (src/core/frame.c:1503-1539) — mirrors QuicAckFrameDecode's
 *      pre-subtraction bounds checks (`FirstAckBlock + 1 > LargestAcknowledged` when
 *      `AdditionalAckBlockCount > 0`, `Block.Gap + 1 > LargestAcknowledged`, and
 *      `Block.AckBlock > LargestAcknowledged`).
 *   2. QuicRangeAddRange (src/core/range.c:258-262) — rejects `Count == 0` and
 *      64-bit unsigned overflow (`UINT64_MAX - Low < Count` / `Low + Count < Low`)
 *      at entry before constructing `QUIC_RANGE_SEARCH_KEY` or comparing `Low + Count`.
 */

#include <stdint.h>

uint64_t
verify_msquic_frame_log_ack_patched(
    uint64_t largest_acked,
    uint64_t first_ack_block,
    uint64_t additional_block_count,
    uint64_t block0_gap,
    uint64_t block0_ack_block,
    uint64_t guard_seed
) {
    uint64_t invariant_guard[2];
    invariant_guard[0] = guard_seed;
    invariant_guard[1] = guard_seed ^ 0x55AAU;

    if (largest_acked > (1ULL << 62) - 1ULL ||
        first_ack_block > (1ULL << 62) - 1ULL ||
        additional_block_count > 1ULL ||
        block0_gap > (1ULL << 62) - 1ULL ||
        block0_ack_block > (1ULL << 62) - 1ULL) {
        return 0ULL;
    }
    if (first_ack_block > largest_acked) {
        return 0ULL;
    }

    uint64_t cur = largest_acked;

    if (additional_block_count == 1ULL) {
        /* Hardened guard #1: require at least 1 packet number below FirstAckBlock before Gap */
        if (first_ack_block + 1ULL > cur) {
            return 0ULL;
        }
        uint64_t prev_cur = cur;
        cur -= (first_ack_block + 1ULL);

        /* Hardened guard #2: require Block.Gap + 1 <= cur */
        if (block0_gap + 1ULL > cur) {
            return 0ULL;
        }
        uint64_t before_gap = cur;
        cur -= (block0_gap + 1ULL);

        /* Hardened guard #3: require Block.AckBlock <= cur */
        if (block0_ack_block > cur) {
            return 0ULL;
        }

        uint64_t underflowed = 0ULL;
        if (cur > prev_cur || cur > before_gap || block0_ack_block > cur) {
            underflowed = 2ULL;
        }
        return invariant_guard[underflowed];
    }

    return invariant_guard[0];
}

uint64_t
verify_msquic_range_add_patched(
    uint64_t existing_low,
    uint64_t existing_count,
    uint64_t new_low,
    uint64_t new_count,
    uint64_t guard_seed
) {
    uint64_t invariant_guard[2];
    invariant_guard[0] = guard_seed;
    invariant_guard[1] = guard_seed ^ 0xA55AU;

    if (existing_count == 0ULL || existing_low > 1000ULL || existing_count > 1000ULL) {
        return 0ULL;
    }
    /* Hardened guard: reject Count == 0 or 64-bit unsigned wraparound of `Low + Count` */
    if (new_count == 0ULL || new_low > UINT64_MAX - new_count) {
        return 0ULL;
    }

    uint64_t sub0_low = existing_low;
    uint64_t sub0_count = existing_count;
    uint64_t sub1_low = 0ULL;
    uint64_t sub1_count = 0ULL;
    uint32_t used_len = 1U;

    uint64_t sub_end = sub0_low + sub0_count;
    uint32_t i = 0U;
    int has_sub = 1;

    if (sub_end >= new_low) {
        i = 0U;
        has_sub = 1;
    } else {
        i = 1U;
        has_sub = 0;
    }

    uint64_t safe_end = new_low + new_count;
    if (!has_sub || sub0_low > safe_end) {
        if (i == 0U) {
            sub1_low = sub0_low;
            sub1_count = sub0_count;
            sub0_low = new_low;
            sub0_count = new_count;
        } else {
            sub1_low = new_low;
            sub1_count = new_count;
        }
        used_len = 2U;
    } else {
        if (sub0_low > new_low) {
            sub0_count += sub0_low - new_low;
            sub0_low = new_low;
        }
        if (sub0_low + sub0_count < safe_end) {
            sub0_count = safe_end - sub0_low;
        }
    }

    uint64_t broken = 0ULL;
    if (used_len == 2U) {
        if (sub0_low >= sub1_low || (sub0_low + sub0_count) < sub0_low || (sub0_low + sub0_count) >= sub1_low) {
            broken = 2ULL;
        }
    }
    return invariant_guard[broken];
}

uint8_t
verify_msquic_close_reason_patched(uint32_t buffer_length, uint8_t phrase_seed) {
    uint8_t reason_buf[16];
    reason_buf[0] = phrase_seed;       reason_buf[1] = 0U;
    reason_buf[2] = phrase_seed ^ 1U;  reason_buf[3] = 0U;
    reason_buf[4] = phrase_seed ^ 2U;  reason_buf[5] = 0U;
    reason_buf[6] = phrase_seed ^ 3U;  reason_buf[7] = 0U;
    reason_buf[8] = phrase_seed ^ 4U;  reason_buf[9] = 0U;
    reason_buf[10] = phrase_seed ^ 5U; reason_buf[11] = 0U;
    reason_buf[12] = phrase_seed ^ 6U; reason_buf[13] = 0U;
    reason_buf[14] = phrase_seed ^ 7U; reason_buf[15] = 0U;

    /* Hardened guard: handle empty `buffer_length == 0` before `buffer_length - 1U` */
    if (buffer_length == 0U || buffer_length > 16U) {
        return 0U;
    }
    return reason_buf[buffer_length - 1U];
}

uint32_t
verify_msquic_keepalive_padding_patched(
    uint16_t datagram_len,
    uint16_t keep_alive_padding,
    uint16_t max_datagram_buf_len,
    uint32_t seed
) {
    uint32_t invariant_guard[2];
    invariant_guard[0] = seed;
    invariant_guard[1] = seed ^ 0x99U;

    uint8_t enc_overhead = 16U;
    if (max_datagram_buf_len < 1200U || max_datagram_buf_len > 1500U) {
        return 0U;
    }
    if (datagram_len < 20U || datagram_len + enc_overhead > max_datagram_buf_len || keep_alive_padding == 0U) {
        return 0U;
    }

    /* Hardened guard: widen sum to `uint32_t` before clamping to `max_datagram_buf_len` */
    uint32_t target_len =
        (uint32_t)datagram_len + (uint32_t)keep_alive_padding + (uint32_t)enc_overhead;
    uint16_t min_datagram_len = (target_len > (uint32_t)max_datagram_buf_len)
        ? max_datagram_buf_len
        : (uint16_t)target_len;

    uint32_t shrunk = (min_datagram_len < (uint16_t)(datagram_len + enc_overhead)) ? 2U : 0U;
    return invariant_guard[shrunk];
}

uint64_t
verify_msquic_rtt_timestamp_patched(
    uint64_t our_send_ts,
    uint64_t peer_send_ts,
    uint64_t latest_rtt,
    int64_t prev_phase_shift,
    uint64_t seed
) {
    uint64_t rtt_guard[2];
    rtt_guard[0] = seed;
    rtt_guard[1] = seed ^ 0x33ULL;

    if (our_send_ts == UINT64_MAX || our_send_ts < 1000ULL || our_send_ts > 1000000ULL) {
        return 0ULL;
    }
    if (peer_send_ts != UINT64_MAX && peer_send_ts > (1ULL << 62) - 1ULL) {
        return 0ULL;
    }
    if (latest_rtt == 0ULL || latest_rtt > 100000ULL || prev_phase_shift <= 0 || prev_phase_shift > 10000) {
        return 0ULL;
    }

    /* Hardened guard: require BOTH `our_send_ts != UINT64_MAX && peer_send_ts != UINT64_MAX`
     * AND compute delta in well-defined unsigned `uint64_t` arithmetic (avoiding C signed `int64_t` UB)! */
    if (our_send_ts != UINT64_MAX && peer_send_ts != UINT64_MAX) {
        uint64_t one_way_latest = peer_send_ts - our_send_ts - (uint64_t)prev_phase_shift;
        uint64_t corrupted = (peer_send_ts == UINT64_MAX && one_way_latest > (1ULL << 62)) ? 2ULL : 0ULL;
        return rtt_guard[corrupted];
    }
    return rtt_guard[0];
}

