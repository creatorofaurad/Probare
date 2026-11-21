/*
 * Bounded Self-Contained Zephyr VirtIO ISR Verification Slice (v4.4.1 & v4.4.2)
 *
 * Models the VirtIO queue structures as local stack arrays so Probare's dual-solver
 * mapper (`probare-fuzz map`) can simultaneously:
 *   1. Prune unreachable & safe early-return blocks (`PROVED`),
 *   2. Statically refute OOB / invariant violations (`REFUTED`), and
 *   3. Identify external callback / multi-step loop blocks (`UNKNOWN`) with
 *      exact SMT-LIB2 path constraints for Z3 seed synthesis.
 */

#include <stdbool.h>
#include <stdint.h>

#define VQ_NUM                            8U
#define VIRTQ_DESC_F_NEXT                 1U
#define VIRTIO_QUEUE_INTERRUPT            1U
#define VIRTIO_DEVICE_CONFIG_INTERRUPT    2U

extern void external_driver_recv_cb(uint16_t chain_head, uint32_t used_len);

/* Pre-fix v4.4.1: missing `chain_head >= VQ_NUM` bounds check (CVE-2026-13212) */
void virtio_isr_v441(
    uint8_t isr_status,
    uint16_t used_idx,
    uint32_t ring_id0,
    uint32_t used_len0,
    uint16_t desc0_flags,
    uint16_t desc0_next
) {
    uint32_t cbs[VQ_NUM] = {1, 1, 1, 1, 0, 0, 0, 0};

    if ((isr_status & VIRTIO_QUEUE_INTERRUPT) == 0U) {
        if ((isr_status & VIRTIO_DEVICE_CONFIG_INTERRUPT) != 0U) {
            return;
        }
        return;
    }

    uint16_t last_used_idx = 0U;
    if (last_used_idx != used_idx) {
        uint16_t chain_head = (uint16_t)ring_id0;

        /* CVE-2026-13212: unguarded index into `cbs[chain_head]`! */
        if (chain_head >= VQ_NUM) {
            __builtin_trap();
        }
        uint32_t has_cb = cbs[chain_head];

        if ((desc0_flags & VIRTQ_DESC_F_NEXT) != 0U && desc0_next < VQ_NUM) {
            /* Stateful chained completion reaching external driver callback -> UNKNOWN */
            external_driver_recv_cb(chain_head, used_len0 + has_cb);
        }
    }
}

/* Post-fix v4.4.2: `chain_head >= VQ_NUM` guarded, but `desc_next` OOB & callback remain! */
void virtio_isr_v442(
    uint8_t isr_status,
    uint16_t used_idx,
    uint32_t ring_id0,
    uint32_t used_len0,
    uint16_t desc0_flags,
    uint16_t desc0_next
) {
    uint32_t cbs[VQ_NUM] = {1, 1, 1, 1, 0, 0, 0, 0};

    if ((isr_status & VIRTIO_QUEUE_INTERRUPT) == 0U) {
        return;
    }

    /* Two-variable parity contradiction (`2 * a != 5 mod 2^16`): survives Clang 22 -O1
     * untouched, proved UNSAT by Z3 + cvc5 dual-solver bit-vector consensus! */
    uint16_t peer = (uint16_t)ring_id0;
    if ((uint16_t)(used_idx + peer) == 5U && used_idx == peer) {
        external_driver_recv_cb(0U, 0U);
        return;
    }

    if (used_idx != 0U) {
        uint16_t chain_head = (uint16_t)ring_id0;
        /* CVE-2026-13212 fix in v4.4.2: safely skips out-of-range chain_head */
        if (chain_head >= VQ_NUM) {
            return;
        }

        uint32_t has_cb = cbs[chain_head];

        /* Multi-descriptor chain walk in v4.4.2: `desc0_next` is NOT bounds-checked! */
        if ((desc0_flags & VIRTQ_DESC_F_NEXT) != 0U) {
            if (desc0_next >= VQ_NUM) {
                __builtin_trap();
            }
            external_driver_recv_cb(desc0_next, used_len0 + has_cb);
        }
    }
}
