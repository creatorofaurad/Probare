/*
 * Defensive Formal Verification Slice — WSL2 / Hyper-V VMBus (REMEDIATED)
 * Mathematically hardened fixes across HV-01, HV-02, HV-04, HV-05, HV-09.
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

uint8_t
verify_hv_ringbuffer_write_patched(
    uint32_t priv_write_index,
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

    if (payload_len == 0U || payload_len > 2U || priv_write_index >= RING_DATASIZE) {
        return 0U;
    }
    uint32_t totalbytes_towrite = payload_len + 1U;
    uint32_t dsize = RING_DATASIZE;

    uint32_t read_loc = shared_hdr->read_index;
    if (read_loc >= dsize) {
        return 0U;
    }

    uint32_t write_loc = priv_write_index;
    uint32_t bytes_avail_towrite = (write_loc >= read_loc)
        ? (dsize - (write_loc - read_loc))
        : (read_loc - write_loc);

    if (bytes_avail_towrite <= totalbytes_towrite) {
        return 0U;
    }

    uint32_t next_write_location = write_loc;
    double_mapped_ring[next_write_location] = payload_byte;
    double_mapped_ring[next_write_location + totalbytes_towrite - 1U] = payload_byte;

    uint32_t updated_write = next_write_location + totalbytes_towrite;
    if (updated_write >= dsize) {
        updated_write -= dsize;
    }
    shared_hdr->write_index = updated_write;
    return double_mapped_ring[0];
}

uint32_t
verify_hv_availbytes_bounds_patched(
    uint32_t shared_read_index,
    uint32_t shared_write_index,
    uint32_t seed
) {
    uint32_t bound_guard[RING_DATASIZE + 1U];
    bound_guard[0] = seed;      bound_guard[1] = seed ^ 1U;
    bound_guard[2] = seed ^ 2U; bound_guard[3] = seed ^ 3U;
    bound_guard[4] = seed ^ 4U;

    uint32_t dsize = RING_DATASIZE;
    if (shared_read_index >= dsize || shared_write_index >= dsize) {
        return 0U;
    }

    uint32_t write_avail = (shared_write_index >= shared_read_index)
        ? (dsize - (shared_write_index - shared_read_index))
        : (shared_read_index - shared_write_index);

    return bound_guard[write_avail];
}

uint8_t
verify_hv_kvp_ring_iter_patched(
    uint32_t priv_read_index,
    uint32_t shared_write_index,
    uint16_t desc_len_units,
    uint8_t ring_seed
) {
    uint8_t vmap_ring[12];
    vmap_ring[0] = ring_seed;       vmap_ring[1] = ring_seed ^ 1U;
    vmap_ring[2] = ring_seed ^ 2U;  vmap_ring[3] = ring_seed ^ 3U;
    vmap_ring[4] = ring_seed ^ 4U;  vmap_ring[5] = ring_seed ^ 5U;
    vmap_ring[6] = ring_seed ^ 6U;  vmap_ring[7] = ring_seed ^ 7U;
    vmap_ring[8] = ring_seed ^ 8U;  vmap_ring[9] = ring_seed ^ 9U;
    vmap_ring[10] = ring_seed ^ 10U; vmap_ring[11] = ring_seed ^ 11U;

    uint32_t ring_datasize = 6U;
    uint32_t pkt_buffer_size = 8U;

    if (priv_read_index >= ring_datasize || shared_write_index >= ring_datasize) {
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
    if (bytes_avail > ring_datasize) {
        bytes_avail = ring_datasize;
    }
    uint32_t pkt_len = (uint32_t)desc_len_units;
    if (pkt_len < 1U || pkt_len > bytes_avail) {
        pkt_len = bytes_avail;
    }

    return vmap_ring[priv_read_index + pkt_len - 1U];
}

uint64_t
verify_vmbus_monitor_grp_patched(uint8_t offer_monitorid, uint8_t monitor_allocated, uint64_t seed) {
    uint64_t trigger_group[4];
    trigger_group[0] = seed;        trigger_group[1] = seed ^ 1ULL;
    trigger_group[2] = seed ^ 2ULL; trigger_group[3] = seed ^ 3ULL;

    if (monitor_allocated == 0U || offer_monitorid >= 128U) {
        return 0ULL;
    }
    uint8_t monitor_grp = offer_monitorid / 32U;
    return trigger_group[monitor_grp];
}

uint64_t
verify_hv_balloon_down_patched(uint32_t recvlen, uint32_t req_range_count, uint64_t pfn_seed) {
    uint64_t recv_range_array[4];
    recv_range_array[0] = pfn_seed;        recv_range_array[1] = pfn_seed + 1ULL;
    recv_range_array[2] = pfn_seed + 2ULL; recv_range_array[3] = pfn_seed + 3ULL;

    if (recvlen < 16U || recvlen > 48U || req_range_count == 0U) {
        return 0ULL;
    }
    uint32_t max_ranges = (recvlen - 16U) / 8U;
    if (req_range_count > max_ranges) {
        return 0ULL;
    }
    return recv_range_array[req_range_count - 1U];
}
