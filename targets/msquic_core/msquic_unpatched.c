/*
 * Defensive Formal Verification Slice — Microsoft MsQuic (UNPATCHED)
 * Sources:
 *   1. src/core/frame.c: QuicAckHeaderDecode (lines 83-99) & QuicFrameLog (lines 1462-1540)
 *      - QuicAckHeaderDecode permits FirstAckBlock == LargestAcknowledged (e.g. ACK of packet 0).
 *      - QuicFrameLog (invoked on decrypted RX packets in connection.c:4434) executes:
 *          Frame.LargestAcknowledged -= (Frame.FirstAckBlock + 1);          // line 1503: 64-bit underflow!
 *        and inside the AdditionalAckBlockCount loop omits all three bounds checks present in
 *        QuicAckFrameDecode (lines 383, 396, 404), executing unguarded 64-bit subtractions at
 *        lines 1517, 1534, and 1538.
 *   2. src/core/range.c: QuicRangeAddRange (lines 251-375)
 *      - Computes Key.High = Low + Count - 1 (line 260), then compares Sub->Low > Low + Count
 *        (line 319) and Sub->Low + Sub->Count < Low + Count (line 342) without guarding against
 *        64-bit unsigned wraparound of `Low + Count` (e.g. Low = UINT64_MAX, Count = 1, or
 *        Low + Count < Low) or `Count == 0`.
 */

#include <stdint.h>

/*
 * Models QuicAckHeaderDecode + QuicFrameLog (src/core/frame.c:83-99, 1462-1540).
 * Checks the documented QUIC RFC 9000 Section 19.3 ACK frame invariant:
 * every decoded ACK range [Smallest, Largest] logged/traversed must satisfy
 * Smallest <= Largest without unsigned 64-bit wraparound.
 */
uint64_t
verify_msquic_frame_log_ack_unpatched(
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

    /* QuicAckHeaderDecode (frame.c:91-98): only checks FirstAckBlock > LargestAcknowledged */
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

    /* frame.c:1503 — unguarded subtraction wraps to UINT64_MAX when first_ack_block == largest_acked! */
    uint64_t prev_cur = cur;
    cur -= (first_ack_block + 1ULL);

    if (additional_block_count == 1ULL) {
        /* If cur wrapped around (> prev_cur) or block0_gap + 1 > cur or block0_ack_block > cur,
         * QuicFrameLog corrupts packet-number range arithmetic instead of returning FALSE! */
        uint64_t underflowed = 0ULL;
        if (cur > prev_cur) {
            underflowed = 2ULL; /* OOB sentinel proving 64-bit wraparound occurred */
        }
        uint64_t before_gap = cur;
        cur -= (block0_gap + 1ULL); /* frame.c:1517 */
        if (cur > before_gap) {
            underflowed = 2ULL;
        }
        if (block0_ack_block > cur) {
            underflowed = 2ULL; /* frame.c:1534: cur - block0_ack_block wraps! */
        }
        return invariant_guard[underflowed];
    }

    return invariant_guard[0];
}

/*
 * Models QuicRangeAddRange (src/core/range.c:251-375) inserting `[Low, Low + Count - 1]`
 * into a 1-element QUIC_RANGE initially holding `[existing_low, existing_low + existing_count - 1]`.
 * Verifies the core QUIC_RANGE invariant (range.c:8-9):
 *   SubRanges[0].Low + SubRanges[0].Count <= SubRanges[1].Low  AND  Count > 0.
 */
uint64_t
verify_msquic_range_add_unpatched(
    uint64_t existing_low,
    uint64_t existing_count,
    uint64_t new_low,
    uint64_t new_count,
    uint64_t guard_seed
) {
    uint64_t invariant_guard[2];
    invariant_guard[0] = guard_seed;
    invariant_guard[1] = guard_seed ^ 0xA55AU;

    /* Valid existing subrange: [existing_low, existing_low + existing_count - 1] */
    if (existing_count == 0ULL || existing_low > 1000ULL || existing_count > 1000ULL) {
        return 0ULL;
    }
    /* Caller supplies non-empty Count, but Low + Count may hit 2^64 (e.g. Low = UINT64_MAX, Count = 1) */
    if (new_count == 0ULL) {
        return 0ULL;
    }

    uint64_t sub0_low = existing_low;
    uint64_t sub0_count = existing_count;
    uint64_t sub1_low = 0ULL;
    uint64_t sub1_count = 0ULL;
    uint32_t used_len = 1U;

    /* range.c:260: Key = { Low, Low + Count - 1 } */
    uint64_t sub_end = sub0_low + sub0_count;
    uint32_t i = 0U;
    int has_sub = 1;

    if (sub_end > new_low) {
        /* Overlap or before existing subrange */
        uint64_t key_high = new_low + new_count - 1ULL;
        if (key_high < sub0_low) {
            i = 0U;
            has_sub = 1;
        } else {
            i = 0U;
            has_sub = 1;
        }
    } else if (sub_end == new_low) {
        i = 0U;
        has_sub = 1;
    } else {
        i = 1U;
        has_sub = 0;
    }

    /* range.c:319: if (Sub == NULL || Sub->Low > Low + Count) — Low + Count wraps mod 2^64! */
    uint64_t wrapped_end = new_low + new_count;
    if (!has_sub || sub0_low > wrapped_end) {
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
        /* range.c:342: if (Sub->Low + Sub->Count < Low + Count) */
        if (sub0_low + sub0_count < wrapped_end) {
            sub0_count = wrapped_end - sub0_low;
        }
    }

    /* Check strict sorted non-overlapping QUIC_RANGE invariant when 2 subranges exist */
    uint64_t broken = 0ULL;
    if (used_len == 2U) {
        if (sub0_low >= sub1_low || (sub0_low + sub0_count) < sub0_low || (sub0_low + sub0_count) >= sub1_low) {
            broken = 2ULL; /* OOB sentinel: sorted QUIC_RANGE invariant violated! */
        }
    }
    return invariant_guard[broken];
}

/*
 * U-01: `src/core/connection.c:6697-6712` (`QuicConnParamSet` -> `QUIC_PARAM_CONN_CLOSE_REASON_PHRASE`).
 * Checks `BufferLength > 512`, omits `BufferLength == 0`, and evaluates `Buffer[BufferLength - 1]`
 * (`0u32 - 1u32 = 0xFFFFFFFF` -> +4 GB OOB read via public `MsQuicSetParam` API!).
 */
uint8_t
verify_msquic_close_reason_unpatched(uint32_t buffer_length, uint8_t phrase_seed) {
    uint8_t reason_buf[16];
    reason_buf[0] = phrase_seed;       reason_buf[1] = 0U;
    reason_buf[2] = phrase_seed ^ 1U;  reason_buf[3] = 0U;
    reason_buf[4] = phrase_seed ^ 2U;  reason_buf[5] = 0U;
    reason_buf[6] = phrase_seed ^ 3U;  reason_buf[7] = 0U;
    reason_buf[8] = phrase_seed ^ 4U;  reason_buf[9] = 0U;
    reason_buf[10] = phrase_seed ^ 5U; reason_buf[11] = 0U;
    reason_buf[12] = phrase_seed ^ 6U; reason_buf[13] = 0U;
    reason_buf[14] = phrase_seed ^ 7U; reason_buf[15] = 0U;

    if (buffer_length > 16U) {
        return 0U;
    }
    /* connection.c:6707 — when buffer_length == 0, `buffer_length - 1U` wraps to 0xFFFFFFFF! */
    return reason_buf[buffer_length - 1U];
}

/*
 * U-05: `src/core/send.c:1019-1025` (`QuicSendWriteFrames` -> `KeepAlivePadding`).
 * Sums `DatagramLength + KeepAlivePadding + EncryptionOverhead` into `uint16_t MinimumDatagramLength`
 * BEFORE clamping against `Datagram->Length`, wrapping modulo 65536 to `< DatagramLength`!
 */
uint32_t
verify_msquic_keepalive_padding_unpatched(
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

    /* send.c:1020-1024: truncates to uint16_t BEFORE comparing to max_datagram_buf_len! */
    uint16_t min_datagram_len =
        (uint16_t)(datagram_len + keep_alive_padding + enc_overhead);
    if (min_datagram_len > max_datagram_buf_len) {
        min_datagram_len = max_datagram_buf_len;
    }

    /* Invariant: padded datagram minimum must never shrink below unpadded `datagram_len + enc_overhead` */
    uint32_t shrunk = (min_datagram_len < (uint16_t)(datagram_len + enc_overhead)) ? 2U : 0U;
    return invariant_guard[shrunk];
}

/*
 * U-02: `src/core/connection.c:858-873` (`QuicConnUpdateRtt`).
 * Checks `OurSendTimestamp != UINT64_MAX` instead of `PeerSendTimestamp != UINT64_MAX`!
 * When peer omits QUIC TIMESTAMP extension (`PeerSendTimestamp == UINT64_MAX`), casts `UINT64_MAX`
 * to `(int64_t)-1` and wraps `OneWayDelayLatest` to near `UINT64_MAX`!
 */
uint64_t
verify_msquic_rtt_timestamp_unpatched(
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

    /* Peer omitted TIMESTAMP frame (`peer_send_ts == UINT64_MAX`), yet connection.c:858 enters! */
    if (our_send_ts != UINT64_MAX) {
        uint64_t one_way_latest = peer_send_ts - our_send_ts - (uint64_t)prev_phase_shift;
        uint64_t corrupted = (peer_send_ts == UINT64_MAX && one_way_latest > (1ULL << 62)) ? 2ULL : 0ULL;
        return rtt_guard[corrupted];
    }
    return rtt_guard[0];
}

