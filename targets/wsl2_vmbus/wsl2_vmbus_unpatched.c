/*
 * Defensive Formal Verification Slice — WSL2 / Hyper-V VMBus (UNPATCHED)
 * Sources:
 *   - HV-02: drivers/hv/ring_buffer.c:74-80, 108-147, 275-370 (`hv_ringbuffer_write`
 *     shared-memory triple-fetch TOCTOU on `outring_info->ring_buffer->write_index`).
 *   - HV-04: drivers/hv/ring_buffer.c:134-147 (`hv_get_ringbuffer_availbytes` missing
 *     `< ring_datasize` check on shared `read_index` / `write_index`).
 *   - HV-01: drivers/hv/hv_util.c:580 + hv_kvp.c:759 + ring_buffer.c:463-512
 *     (`pkt_buffer_size = 16KB > ring_datasize = 12KB` -> OOB read past `2 * ring_datasize` vmap).
 *   - HV-05: drivers/hv/channel_mgmt.c:975 + channel.c:144 (`offer->monitorid / 32` -> 0..7
 *     indexing `trigger_group[4]`).
 *   - HV-09: drivers/hv/hv_balloon.c:1342-1358 (`balloon_down` unvalidated `req->range_count`
 *     OOB read past `recv_buffer`).
 */

#include <stdint.h>

#define RING_DATASIZE     4U
#define DOUBLE_MAP_BYTES  8U

struct hv_ring_header_shared {
    uint32_t write_index;
    uint32_t read_index;
    uint32_t interrupt_mask;
};

extern void *dma_alloc_coherent(uint64_t size);

/* HV-02: Shared-memory Double-Fetch TOCTOU in `hv_ringbuffer_write` */
uint8_t
verify_hv_ringbuffer_write_unpatched(
    uint32_t payload_len,
    uint8_t payload_byte
) {
    struct hv_ring_header_shared *shared_hdr =
        (struct hv_ring_header_shared *)dma_alloc_coherent(sizeof(struct hv_ring_header_shared));
    uint8_t double_mapped_ring[DOUBLE_MAP_BYTES];
    double_mapped_ring[0] = 0U; double_mapped_ring[1] = 0U;
    double_mapped_ring[2] = 0U; double_mapped_ring[3] = 0U;
    double_mapped_ring[4] = 0U; double_mapped_ring[5] = 0U;
    double_mapped_ring[6] = 0U; double_mapped_ring[7] = 0U;

    if (payload_len == 0U || payload_len > 2U) {
        return 0U;
    }
    uint32_t totalbytes_towrite = payload_len + 1U;

    /* Read #1 (ring_buffer.c:298 -> 141): hv_get_ringbuffer_availbytes */
    uint32_t read_loc = shared_hdr->read_index;
    uint32_t write_loc = shared_hdr->write_index;
    uint32_t dsize = RING_DATASIZE;

    if (read_loc >= dsize || write_loc >= dsize) {
        return 0U;
    }

    uint32_t bytes_avail_towrite = (write_loc >= read_loc)
        ? (dsize - (write_loc - read_loc))
        : (read_loc - write_loc);

    if (bytes_avail_towrite <= totalbytes_towrite) {
        return 0U;
    }

    /* Read #2 (ring_buffer.c:320 -> 77): hv_get_next_write_location re-fetches shared `write_index`! */
    uint32_t next_write_location = shared_hdr->write_index;

    double_mapped_ring[next_write_location] = payload_byte;
    double_mapped_ring[next_write_location + totalbytes_towrite - 1U] = payload_byte;
    return double_mapped_ring[0];
}

/* HV-04: Unvalidated shared `read_index` / `write_index` in `hv_get_ringbuffer_availbytes` */
uint32_t
verify_hv_availbytes_bounds_unpatched(
    uint32_t shared_read_index,
    uint32_t shared_write_index,
    uint32_t seed
) {
    uint32_t bound_guard[RING_DATASIZE + 1U];
    bound_guard[0] = seed;      bound_guard[1] = seed ^ 1U;
    bound_guard[2] = seed ^ 2U; bound_guard[3] = seed ^ 3U;
    bound_guard[4] = seed ^ 4U;

    uint32_t dsize = RING_DATASIZE;
    uint32_t write_avail = (shared_write_index >= shared_read_index)
        ? (dsize - (shared_write_index - shared_read_index))
        : (shared_read_index - shared_write_index);

    return bound_guard[write_avail];
}

/* HV-01: `hv_kvp.c` `pkt_buffer_size` (8x2KB = 16KB) > `ring_datasize` (6x2KB = 12KB) -> `vmap[12]` OOB read */
uint8_t
verify_hv_kvp_ring_iter_unpatched(
    uint32_t priv_read_index,
    uint32_t shared_write_index,
    uint16_t desc_len_units,
    uint8_t ring_seed
) {
    uint8_t vmap_ring[12]; /* 2 * ring_datasize (2KB units: 2 * 6 = 12 = 24KB) */
    vmap_ring[0] = ring_seed;       vmap_ring[1] = ring_seed ^ 1U;
    vmap_ring[2] = ring_seed ^ 2U;  vmap_ring[3] = ring_seed ^ 3U;
    vmap_ring[4] = ring_seed ^ 4U;  vmap_ring[5] = ring_seed ^ 5U;
    vmap_ring[6] = ring_seed ^ 6U;  vmap_ring[7] = ring_seed ^ 7U;
    vmap_ring[8] = ring_seed ^ 8U;  vmap_ring[9] = ring_seed ^ 9U;
    vmap_ring[10] = ring_seed ^ 10U; vmap_ring[11] = ring_seed ^ 11U;

    uint32_t ring_datasize = 6U;   /* 12 KB (3 * 4KB pages in 2KB units) */
    uint32_t pkt_buffer_size = 8U; /* 16 KB (4 * 4KB pages in 2KB units, hv_kvp.c:759) */

    if (priv_read_index >= ring_datasize) {
        return 0U;
    }
    uint32_t bytes_avail = (shared_write_index >= priv_read_index)
        ? (shared_write_index - priv_read_index)
        : ((ring_datasize - priv_read_index) + shared_write_index);
    if (bytes_avail < 1U) {
        return 0U;
    }
    if (bytes_avail > pkt_buffer_size) {
        bytes_avail = pkt_buffer_size;
    }
    uint32_t pkt_len = (uint32_t)desc_len_units;
    if (pkt_len < 1U || pkt_len > bytes_avail) {
        pkt_len = bytes_avail;
    }

    return vmap_ring[priv_read_index + pkt_len - 1U];
}

/* HV-05: `offer->monitorid / 32` (0..7) indexing `trigger_group[4]` */
uint64_t
verify_vmbus_monitor_grp_unpatched(uint8_t offer_monitorid, uint8_t monitor_allocated, uint64_t seed) {
    uint64_t trigger_group[4];
    trigger_group[0] = seed;        trigger_group[1] = seed ^ 1ULL;
    trigger_group[2] = seed ^ 2ULL; trigger_group[3] = seed ^ 3ULL;

    if (monitor_allocated == 0U) {
        return 0ULL;
    }
    uint8_t monitor_grp = offer_monitorid / 32U;
    return trigger_group[monitor_grp];
}

/* HV-09: `hv_balloon.c` `balloon_down` unchecked `req->range_count` past `recv_buffer` */
uint64_t
verify_hv_balloon_down_unpatched(uint32_t recvlen, uint32_t req_range_count, uint64_t pfn_seed) {
    uint64_t recv_range_array[4];
    recv_range_array[0] = pfn_seed;        recv_range_array[1] = pfn_seed + 1ULL;
    recv_range_array[2] = pfn_seed + 2ULL; recv_range_array[3] = pfn_seed + 3ULL;

    if (recvlen == 0U || recvlen > 48U || req_range_count == 0U || req_range_count > 8U) {
        return 0ULL;
    }
    return recv_range_array[req_range_count - 1U];
}
