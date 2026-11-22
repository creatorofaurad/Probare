# Coordinated CVE Disclosure Package: DPDK `lib/vhost`, Zephyr RTOS (`usb_device_next` & `ipc_service`), and FreeRTOS Kernel

This folder contains the three ready-to-submit CVE disclosures and upstream unified patches for:
1. **DPDK (`v26.11-rc4`)** — `security@dpdk.org` (`targets/dpdk_vhost/certs/dpdk_unpatched_refuted.pch` & `dpdk_patched_proved.pch`)
2. **Zephyr RTOS (`v4.5.99`)** — `vulnerabilities@zephyrproject.org` or GitHub Security Advisory at `https://github.com/zephyrproject-rtos/zephyr/security/advisories/new` (`targets/zephyr_rtos/certs/zephyr_unpatched_refuted.pch` & `zephyr_patched_proved.pch`)
3. **FreeRTOS Kernel (`83a45bf`)** — `aws-security@amazon.com` or GitHub Security Advisory at `https://github.com/FreeRTOS/FreeRTOS-Kernel/security/advisories/new` (`targets/freertos_kernel/certs/freertos_unpatched_refuted.pch` & `freertos_patched_proved.pch`)

---

## Part 1: DPDK `lib/vhost` Advisory (`security@dpdk.org`)

### Summary of 4 Formally Verified Vulnerabilities in DPDK `v26.11-rc4`
1. **`DPDK-01` (`CWE-367` / `CWE-787` / `CWE-125`) — Unvalidated `last_inflight_io` & Double-Fetch TOCTOU on `inflight_split->desc[i].inflight` in `vhost_check_queue_inflights_split()` (`lib/vhost/vhost_user.c:2221-2265`)**:
   - `inflight_split` resides in guest-shared `mmap` memory.
   - Line `2221` reads `last_io = inflight_split->last_inflight_io` (`uint16_t`) from shared memory without checking `last_io < inflight_split->desc_num` and writes `inflight_split->desc[last_io].inflight = 0` at line `2224` (**out-of-bounds write up to `65535 * sizeof(rte_vhost_inflight_desc_split)`**).
   - Lines `2229-2232` count `resubmit_num` by reading `inflight_split->desc[i].inflight == 1`, allocate `resubmit->resubmit_list` for `resubmit_num` entries (line `2246`), and then lines `2257-2264` re-scan `inflight_split->desc[i].inflight == 1` in a second pass without clamping `num < resubmit_num`. If the guest concurrently flips additional `.inflight = 1` entries between Pass 1 and Pass 2, `resubmit->resubmit_list[num]` overflows the `rte_zmalloc_socket` heap buffer!
2. **`DPDK-02` (`CWE-190`) — 64-Bit Unsigned Addition Overflow (`iova + size`) in `vhost_user_iotlb_cache_remove()` (`lib/vhost/iotlb.c:330`)**:
   - Line `330` evaluates `if (unlikely(iova + size < node->iova)) break;`. When a guest sends a `VHOST_IOTLB_INVALIDATE` message where `iova + size` wraps modulo $2^{64}$ (e.g., `iova = 0xFFFFFFFFFFFFF000`, `size = 0x2000`), `iova + size` wraps to `0x1000 < node->iova`, causing the loop to `break` immediately on the first entry and leaving stale IOTLB translations active in the cache.
3. **`DPDK-03` (`CWE-191` / `CWE-787`) — Unsigned Underflow `lens[i] - buf_offset` in `vhost_reserve_avail_batch_packed()` (`lib/vhost/virtio_net.c:1131`)**:
   - Line `1131` checks `if (unlikely(pkts[i]->pkt_len > (lens[i] - buf_offset))) return -1;` without first checking `lens[i] < buf_offset`. Because `lens[i]` (`uint32_t`) is controlled by the guest packed ring descriptor (`descs[avail_idx + i].len`) and `buf_offset` is `sizeof(struct virtio_net_hdr_mrg_rxbuf)` (`12` bytes), a guest descriptor with `lens[i] < 12` (e.g., `lens[i] = 4`) causes `lens[i] - buf_offset` to underflow to `0xFFFFFFF8` (`4,294,967,288`). The check `pkt_len > 0xFFFFFFF8` evaluates to `false`, allowing the subsequent packet copy at `desc_addrs[i] + buf_offset` to write past the guest buffer boundary!
4. **`DPDK-04` (`CWE-787` / `CWE-835`) — Missing `return -1` on `nb_descs == 0` & Unbounded Error-Path Descriptor Walk in `vhost_crypto_process_one_req()` (`lib/vhost/vhost_crypto.c:1531-1552`)**:
   - At line `1532`, when `nb_descs > VHOST_CRYPTO_MAX_N_DESC`, the `while (inhdr_desc->flags & VRING_DESC_F_NEXT)` loop (`lines 1537-1541`) has no iteration counter, allowing a guest cycle in `inhdr_desc->next` to spin the PMD thread forever. Furthermore, when `nb_descs == 0` (`dlen < sizeof(struct vring_desc)`), the `if (nb_descs > 0)` branch is skipped and execution falls through without returning `-1`!

---

## Part 2: Zephyr RTOS Advisory (`vulnerabilities@zephyrproject.org` / GitHub GHSA)

### Summary of 3 Unclamped Vulnerabilities in Zephyr `v4.5.99`
1. **`ZEP-01` (`CWE-125`) — Out-of-Bounds Read via Unchecked `ndptr16->wLength` against USB Buffer `len` in `usbd_cdc_ncm.c` (`subsys/usb/device_next/class/usbd_cdc_ncm.c:398-467`)**:
   - `verify_nth16()` checks `wNdpIndex <= len - (sizeof(struct ndp16) + 2 * sizeof(struct ndp16_datagram))` and `ndphdr16->wLength >= sizeof(struct ndp16) + 2 * sizeof(struct ndp16_datagram)`, **but never checks `wNdpIndex + ndphdr16->wLength <= len`**!
   - In `check_frame()` (lines `454-464`), `max_ndx` is computed from the untrusted USB wire field `ndptr16->wLength` (up to `CDC_NCM_RECV_MAX_DATAGRAMS_PER_NTB + 1`), and line `463` reads `ndp_datagram[max_ndx - 1].wDatagramIndex` out-of-bounds past the actual `buf->len` of the received `net_buf`.
2. **`ZEP-02` (`CWE-191` / `CWE-787`) — Unsigned Underflow (`tmp_nif - 1`) & Unchecked `BIT(tmp_nif)` Shift in `usbd_init_configurations()` (`subsys/usb/device_next/usbd_init.c:135-141`)**:
   - If the first USB interface descriptor encountered has `ifd->bAlternateSetting != 0` while `tmp_nif == 0`, line `140` assigns `ifd->bInterfaceNumber = tmp_nif - 1` (`255`), and when `tmp_nif >= 32`, `c_nd->iface_bm |= BIT(tmp_nif)` (line `137`) invokes undefined 32-bit shift behavior.
3. **`ZEP-04` (`CWE-457` / `CWE-367`) — Shared-Memory AMP TOCTOU & Uninitialized `len` Passed to `cb->received(rx_buffer, len, ...)` in `icmsg.c` (`subsys/ipc/ipc_service/lib/icmsg.c:259-296`)**:
   - In `subsys/ipc/ipc_service/lib/icmsg.c`, `uint16_t len;` is declared uninitialized on the stack.
   - Line `262` executes `len = pbuf_read(dev_data->rx_pb, rx_buffer, sizeof(rx_buffer));` without checking if `pbuf_read()` returned `0` or an error when the remote AMP core concurrently mutates the shared-SRAM ring buffer indices after `data_available(dev_data)` (line `259`), passing a stale/mismatched `len` to `dev_data->cb->received(rx_buffer, len, dev_data->ctx)` (line `295`).

---

## Part 3: FreeRTOS Kernel Advisory (`aws-security@amazon.com` / GitHub GHSA)

### Summary of 2 SMP / Queue-Set Bounds Violations in FreeRTOS Kernel (`83a45bf`)
1. **`FRT-01` (`CWE-190` / `CWE-787`) — Unchecked Negative `xCoreID` (`tskTASK_IS_RUNNING`) Shift UB in `vTaskCoreAffinitySet()` (`tasks.c:3075-3085`)**:
   - In `vTaskCoreAffinitySet()`, `taskTASK_IS_RUNNING(pxTCB)` checks `pxTCB->xTaskRunState >= 0` or scheduler state, and line `3077` reads `xCoreID = (BaseType_t)pxTCB->xTaskRunState` and evaluates `(UBaseType_t)1U << (UBaseType_t)xCoreID` (line `3081`) without guarding `xCoreID >= 0 && xCoreID < configNUMBER_OF_CORES` if `xTaskRunState` transitions to a yielding/non-core state (`< 0`).
2. **`FRT-02` (`CWE-190` / `CWE-787`) — Integer Multiplication Overflow in `xQueueCreateSet()` (`queue.c:3181-3191`)**:
   - `xQueueCreateSet(uxEventQueueLength)` forwards `uxEventQueueLength` and `sizeof(Queue_t *)` to `xQueueGenericCreate()` without rejecting `uxEventQueueLength == 0` or validating `uxEventQueueLength <= (SIZE_MAX / sizeof(Queue_t *))` at the queue-set boundary.
