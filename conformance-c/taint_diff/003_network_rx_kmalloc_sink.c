#include <stdint.h>

extern uint32_t skb_pull_u32(const void *skb);
extern void __probare_taint_sink(uint64_t val);

/* 003: Network RX packet field (NetworkRx taint) flows unsanitized to sensitive sink.
 * Expected: REFUTED (TaintSink) */
int network_rx_sink(const void *skb) {
    uint32_t wire_len = skb_pull_u32(skb);
    __probare_taint_sink((uint64_t)wire_len);
    return 0;
}
