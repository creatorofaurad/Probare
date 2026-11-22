# MSRC Portal Field-by-Field Submission Guide (Tickets #2 and #3)

Submit **Ticket #1 (`HV-05` — `hv_balloon.c`)** first using the exact fields in chat. Immediately after submitting Ticket #1, open `https://msrc.microsoft.com/create-report` again to file **Ticket #2 (`HV-01` + `HV-04` VMBus Core)** and **Ticket #3 (`MSQ-01` MsQuic)** separately so each bug receives an independent MSRC Case ID and Completeness assessment.

---

## Ticket #2: Hyper-V VMBus Core (`HV-01` Inbound `write_loc` + `hv_kvp` & `HV-04` `monitorid` OOB)

- **Title** (`186/200` chars):
  `[Azure SEV-SNP/TDX Confidential VM] Hyper-V VMBus Guest Kernel OOB Read/Write via Unclamped Inbound write_index (ring_buffer.c) and monitorid (channel_mgmt.c)`
- **Vulnerability description**:
  ```markdown
  ## Summary
  Under the Azure Confidential Computing (`AMD SEV-SNP` / `Intel TDX`) threat model, the Hyper-V host (`VTL0` / VMM) is outside the Linux guest Trusted Computing Base (TCB) and controls shared VMBus ring buffer headers (`struct hv_ring_buffer`) and VMBus channel offer messages.

  In upstream Linux `6.12.118` LTS and `7.4-rc3`, two unvalidated host-controlled inputs in `drivers/hv/` cause out-of-bounds memory accesses in the Confidential Linux guest kernel (`Ring 0`):

  1. **Unclamped Inbound `write_index` in `hv_pkt_iter_avail()` (`drivers/hv/ring_buffer.c:453-505`) + `hv_kvp_init()` Buffer Size Mismatch (`drivers/hv/hv_kvp.c:759`)**:
     - While Microsoft hardened the outbound path `hv_ringbuffer_write()` (`ring_buffer.c:292`) to reject `old_write >= outring_info->ring_datasize`, the inbound iterator `hv_pkt_iter_avail()` (`ring_buffer.c:453-459`) reads `write_loc = virt_load_acquire(&rbi->ring_buffer->write_index)` from host-shared memory with **no upper-bound check against `rbi->ring_datasize`**.
     - Furthermore, `hv_util_probe()` (`drivers/hv/hv_util.c:580`) allocates `srv->recv_buffer = kmalloc(PAGE_SIZE * 3, GFP_KERNEL)` (`12,288` bytes), whereas `hv_kvp_init()` (`drivers/hv/hv_kvp.c:759`) sets `kvp_transaction.recv_channel->max_pkt_size = HV_HYP_PAGE_SIZE * 4` (`16,384` bytes).

  2. **Out-of-Bounds Atomic Bit-Write via Unchecked `offer->monitorid` (`drivers/hv/channel_mgmt.c:975` -> `drivers/hv/connection.c:364`)**:
     - `vmbus_setup_channel_state()` (`channel_mgmt.c:975`) computes `channel->monitor_grp = (u8)offer->monitorid / 32`, yielding `0..7` for `monitorid in [128, 255]`.
     - However, `struct hv_monitor_page` (`include/linux/hyperv.h:1554`) defines `struct hv_monitor_trigger_group trigger_group[4]` (only 4 elements: `0..3`).
     - When `vmbus_set_event()` (`drivers/hv/connection.c:364`) signals the channel via `triggergroup = &monitor_pages[1]->trigger_group[channel->monitor_grp]; set_bit(channel->monitor_bit, (unsigned long *)&triggergroup->pending);`, any `monitorid >= 128` performs an out-of-bounds atomic bit-write up to `4 * sizeof(struct hv_monitor_trigger_group)` (`32` bytes) past `trigger_group[4]`.
  ```
- **Steps to reproduce**:
  ```markdown
  1. Inspect `drivers/hv/ring_buffer.c:453-459` in Linux `6.12.118` LTS:
     - Observe `write_loc = virt_load_acquire(&rbi->ring_buffer->write_index);` has no `write_loc >= rbi->ring_datasize` check (contrast with `ring_buffer.c:292` in `hv_ringbuffer_write()`).
     - Inspect `drivers/hv/hv_util.c:580` (`kmalloc(PAGE_SIZE * 3, ...)` = `12288` bytes) vs `drivers/hv/hv_kvp.c:759` (`max_pkt_size = HV_HYP_PAGE_SIZE * 4` = `16384` bytes).
  2. Inspect `drivers/hv/channel_mgmt.c:975` and `include/linux/hyperv.h:1554`:
     - For `offer->monitorid = 128` (`0x80`), `channel->monitor_grp = 128 / 32 = 4`.
     - At `drivers/hv/connection.c:364`, `&monitor_pages[1]->trigger_group[4]` indexes out-of-bounds past `trigger_group[4]` (`indices 0..3`) and executes `set_bit()`.
  3. Verify the attached SMT proof bundle (`wsl2_vmbus_unpatched_refuted.pch` / `wsl2_vmbus_patched_proved.pch`) and unified kernel patch `0001-hv-harden-shared-ring-balloon-and-monitor-bounds.patch`.
  ```
- **Callstack**:
  ```text
  Path A (HV-04 OOB atomic set_bit):
    vmbus_onoffer() [drivers/hv/channel_mgmt.c]
     -> vmbus_setup_channel_state() [drivers/hv/channel_mgmt.c:975] (monitor_grp = 4..7)
    ...
    vmbus_setevent() [drivers/hv/channel.c]
     -> vmbus_set_event() [drivers/hv/connection.c:364] (OOB write on monitor_pages[1]->trigger_group[4..7])

  Path B (HV-01 Inbound ring_buffer + hv_kvp):
    hv_kvp_onchannelcallback() [drivers/hv/hv_kvp.c]
     -> vmbus_recvpacket() [drivers/hv/channel.c]
      -> hv_pkt_iter_first() [drivers/hv/ring_buffer.c:474-505]
       -> hv_pkt_iter_avail() [drivers/hv/ring_buffer.c:453] (unclamped write_loc)
  ```
- **Attachments**: `0001-hv-harden-shared-ring-balloon-and-monitor-bounds.patch`, `wsl2_vmbus_unpatched_refuted.pch`, `wsl2_vmbus_patched_proved.pch`
- **CWEs**: `CWE-787`, `CWE-125`

---

## Ticket #3: Microsoft MsQuic (`MSQ-01` `+4 GB` OOB Read in `QuicConnParamSet`)

- **Title** (`138/200` chars):
  `MsQuic (msquic.sys / libmsquic): Unsigned Underflow (+4GB OOB Read) in QuicConnParamSet(QUIC_PARAM_CONN_CLOSE_REASON_PHRASE)`
- **Vulnerability description**:
  ```markdown
  In `microsoft/msquic` (`src/core/connection.c:6697-6710`), `QuicConnParamSet()` handles `QUIC_PARAM_CONN_CLOSE_REASON_PHRASE` by checking `if (BufferLength > QUIC_MAX_CONN_CLOSE_REASON_LENGTH)` (`512`) and then immediately evaluating:
  ```c
  if (Buffer && ((char*)Buffer)[BufferLength - 1] != 0) {
      Status = QUIC_STATUS_INVALID_PARAMETER;
      break;
  }
  ```
  Because `BufferLength` is an unsigned `uint32_t`, passing `Buffer != NULL` with `BufferLength == 0` passes the upper-bound check (`0 <= 512`) and underflows `BufferLength - 1` to `0xFFFFFFFF` (`4,294,967,295`), causing `msquic` (including kernel-mode `msquic.sys` if reachable via a caller forwarding an empty buffer slice) to dereference `((char*)Buffer)[0xFFFFFFFF]` (`+4 GB` out-of-bounds read, triggering an immediate access violation / bugcheck).
  ```
- **Steps to reproduce**:
  ```markdown
  1. Open `src/core/connection.c` at lines `6697-6710` in `microsoft/msquic` (`main` branch).
  2. Trace `QuicConnParamSet(Connection, QUIC_PARAM_CONN_CLOSE_REASON_PHRASE, 0, NonNullBuffer)`:
     - Line `6699`: `0 > QUIC_MAX_CONN_CLOSE_REASON_LENGTH` is `false`.
     - Line `6707`: `Buffer` is non-NULL; `(uint32_t)0 - 1` evaluates to `0xFFFFFFFFU`; `((char*)Buffer)[0xFFFFFFFFU]` reads `4,294,967,295` bytes past `Buffer`.
  3. Remediation: Change line `6707` to `if (Buffer && (BufferLength == 0 || ((char*)Buffer)[BufferLength - 1] != 0))` (or reject `BufferLength == 0 && Buffer != NULL`). Verified `UNSAT` in attached `msquic_patched_proved.pch`.
  ```
- **CWEs**: `CWE-191`, `CWE-125`
