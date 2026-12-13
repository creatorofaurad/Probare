# Probare Public Verified Findings

Every public finding below is backed by formal dual-solver analysis (`Z3` + `cvc5`), concrete counterexample confirmation, and a 256-byte Ed25519-signed `.pch` v2 certificate verifiable offline via `probare-verify --key test_key.pub`.

For coordinated disclosure status across all projects (including embargoed vendor reports), see [disclosures/ADVISORIES.md](disclosures/ADVISORIES.md).

---

## Public Zephyr RTOS VirtIO Harnesses (`targets/virtio/`)

| ID / Issue | Target | Version | Function | Bug Class | Source Line | Verdict | `.pch` Certificate |
| :--- | :--- | :--- | :--- | :--- | ---: | :--- | :--- |
| **CVE-2026-13212** | Zephyr RTOS VirtIO (`virtio_common.c`) | `v4.4.1` | `virtio_isr` | `OOB_READ` / `STALE_CB` (`vq->recv_cbs[chain_head]` unchecked `chain_head >= vq->num`) | `39`, `55` | `REFUTED` (`v4.4.1`) / `PROVED` (`v4.4.2` entry check) | [pch_cve_2026_13212_v441.pch](targets/virtio/pch/pch_cve_2026_13212_v441.pch) |
| **Zephyr #122029** | Zephyr RTOS VirtIO (`virtio_common.c` + `virtqueue.c`) | `v4.4.1` & `v4.4.2` | `virtio_isr` -> `virtq_add_free_chain` | `DUP_FREE` (duplicate/unsubmitted `chain_head` pushed onto `free_desc_stack`) | `64`, `70` | `REFUTED` | [pch_zephyr_122029_dup_free.pch](targets/virtio/pch/pch_zephyr_122029_dup_free.pch) |
| **Zephyr #122559 (A)** | Zephyr RTOS VirtIO (`virtio_common.c`, big-endian) | `v4.4.1` & `v4.4.2` | `virtio_isr` | `OOB_READ` (`sys_cpu_to_le16` byte-swapped index `ring[idx_le]` / `desc[curr_le]`) | `28`, `68` | `REFUTED` | [pch_zephyr_122559_bswap_oob.pch](targets/virtio/pch/pch_zephyr_122559_bswap_oob.pch) |
| **Zephyr #122559 (B)** | Zephyr RTOS VirtIO (`virtio_common.c` chain walk) | `v4.4.2` | `virtio_isr` | `OOB_READ` (32-bit `ring[].id` -> `uint16_t` truncation + unvalidated `desc[curr].next >= vq->num`) | `26`, `69` | `REFUTED` | [pch_zephyr_virtio_chain_oob.pch](targets/virtio/pch/pch_zephyr_virtio_chain_oob.pch) |

---

## Offline Verification

```bash
./target/release/probare-verify targets/virtio/pch/*.pch --key test_key.pub
```

Because all four committed certificates record confirmed `REFUTED` findings, `probare-verify` validates their Ed25519 signatures and attached SHA-256 digests (`target.ll`, `smt_trace.smt2`, `results.json`, `exploit.c`) and exits with code `10` (`REFUTED`). Any tampered byte or invalid signature exits with code `20` (`ERROR`).
