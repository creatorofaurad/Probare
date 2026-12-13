#include <stdint.h>

#define __iomem __attribute__((address_space(3)))
extern void __probare_iomem_ptr_size(const uint32_t __iomem *p, uint64_t min_bytes);

/* 006: Hardware MMIO register (__iomem) read twice without caching. Expected: REFUTED */
int mmio_register_double_read(const uint32_t __iomem *fifo_head_reg) {
    int fifo[16];
    __probare_iomem_ptr_size(fifo_head_reg, 4ULL);
    uint32_t h1 = *fifo_head_reg;
    if (h1 >= 16U) {
        return -1;
    }
    uint32_t h2 = *fifo_head_reg;
    fifo[h2] = 3;
    return 0;
}
