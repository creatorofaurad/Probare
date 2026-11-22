#include <stdint.h>

extern uint32_t skb_pull_u32(const void *skb);
extern void __probare_taint_sink(uint64_t val);

/* 010: Unvalidated network RX taint combined with arithmetic flows into sink.
 * Expected: REFUTED (TaintSink) */
int net_taint_arith_sink(const void *skb) {
    uint32_t hdr_len = skb_pull_u32(skb);
    uint64_t copy_sz = ((uint64_t)hdr_len) + 4ULL;
    __probare_taint_sink(copy_sz);
    return 0;
}
