#include <stdint.h>

extern uint32_t *dma_alloc_coherent_u32(uint64_t bytes);

/* 004: DMA-coherent ring head double-read (device mutates between reads). Expected: REFUTED */
int dma_ring_double_read(void) {
    int desc_table[8];
    uint32_t *ring_head = dma_alloc_coherent_u32(16ULL);
    uint32_t h1 = ring_head[0];
    if (h1 >= 8U) {
        return 0;
    }
    uint32_t h2 = ring_head[0];
    desc_table[h2] = 7;
    return 1;
}
