# Probare & Probare-Fuzz Verified Findings

Every vulnerability below was formally refuted and/or uncovered via SMT-directed hybrid fuzzing, confirmed by concrete replay (`probare-ir::eval` + AddressSanitizer/UndefinedBehaviorSanitizer), minimized to a deterministic witness, and sealed in a 256-byte Ed25519-signed `.pch` v2 certificate verifiable offline via `probare-verify --key test_key.pub`.

---

## Summary Table

| ID / Issue | Target | Version | Function | Bug Class | Source Line | Verdict | `.pch` Certificate |
|---|---|---|---|---|---:|---|---|
| **CVE-2026-13212** | Zephyr RTOS VirtIO (`virtio_common.c`) | `v4.4.1` | `virtio_isr` | `OOB_READ` / `STALE_CB` (`vq->recv_cbs[chain_head]` unchecked `chain_head >= vq->num`) | `39`, `55` | `REFUTED` (`v4.4.1`) / `PROVED` (`v4.4.2` entry check) | [pch_cve_2026_13212_v441.pch](targets/virtio/pch/pch_cve_2026_13212_v441.pch) |
| **Zephyr #122029** | Zephyr RTOS VirtIO (`virtio_common.c` + `virtqueue.c`) | `v4.4.1` & `v4.4.2` | `virtio_isr` -> `virtq_add_free_chain` | `DUP_FREE` (duplicate/unsubmitted `chain_head` pushed onto `free_desc_stack`) | `64`, `70` | `REFUTED` | [pch_zephyr_122029_dup_free.pch](targets/virtio/pch/pch_zephyr_122029_dup_free.pch) |
| **Zephyr #122559 (A)** | Zephyr RTOS VirtIO (`virtio_common.c`, big-endian) | `v4.4.1` & `v4.4.2` | `virtio_isr` | `OOB_READ` (`sys_cpu_to_le16` byte-swapped index `ring[idx_le]` / `desc[curr_le]`) | `28`, `68` | `REFUTED` | [pch_zephyr_122559_bswap_oob.pch](targets/virtio/pch/pch_zephyr_122559_bswap_oob.pch) |
| **Zephyr #122559 (B)** | Zephyr RTOS VirtIO (`virtio_common.c`chain walk) | `v4.4.2` | `virtio_isr` | `OOB_READ` (32-bit `ring[].id` -> `uint16_t` truncation + unvalidated `desc[curr].next >= vq->num`) | `26`, `69` | `REFUTED` | [pch_zephyr_virtio_chain_oob.pch](targets/virtio/pch/pch_zephyr_virtio_chain_oob.pch) |
| **DPDK (embargoed)** | DPDK | `—` | `—` | Withheld (embargoed) | `—` | `EMBARGOED` | Withheld pending disclosure |

*Technical details, CVSS scores, embargo dates, and certificates for embargoed entries are omitted here until coordinated disclosure completes.*

---

## Offline Verification

```bash
./target/release/probare-verify targets/virtio/pch/*.pch --key test_key.pub
```

All certificates carry the canonical 256-byte `LPCH` v2 header signed with Ed25519 (`test_key.pub`) and attach SHA-256-verified `target.ll`, `smt_trace.smt2`, `results.json`, and standalone `exploit.c` reproducers.
