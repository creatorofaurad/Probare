#include <stdint.h>

extern uint64_t dma_ring_read_u64(const void *ring);
extern void __probare_taint_sink(uint64_t val);

/* 006: Hostile DMA descriptor ring read flows directly into sensitive address sink.
 * Expected: REFUTED (TaintSink) */
int dma_taint_to_iommu_sink(const void *ring) {
    uint64_t iova = dma_ring_read_u64(ring);
    __probare_taint_sink(iova);
    return 0;
}
