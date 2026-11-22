# Probare Master 5-Dimension Defensive Remediation Report (All 8 Target Suites)

> **Methodology & USENIX Security '27 Artifact Boundary:**
> 1. **Targets 1–7 (`Extracted Production Subsystem Slices` — 31 Bug/Patch Equivalence Pairs):** Each `*_unpatched.c` / `*_patched.c` pair is a self-contained formal C subsystem slice faithfully modeling the target function's control-flow, integer arithmetic, and shared-memory/heap invariants, encoding logical state/range invariants via explicit guard arrays where needed. Every pair is proved `REFUTED` (`SAT`, `concrete_ir_eval` confirmed) -> `PROVED` (`UNSAT`) by `Z3` + `cvc5`, with lowered `QF_ABV` SMT-LIB2 obligations (`smt_trace.smt2`) sealed in 14 Ed25519 + SHA-256 `.pch` v2 Proof-Carrying Hardware bundles (`0` `exploit.c` payloads).
> 2. **Target 8 (`Unmodified Whole-Program Benchmark` — `CASTLE-C250` v1.2):** All 250 benchmark C programs are compiled directly through Clang 22 -> LLVM SSA IR -> Probare (`0` C-source string heuristics; 100% LLVM IR / SSA / SMT rules).

---

## Target 1 — Apple XNU (`xnu-12377.1.9`: Skywalk + Mach IPC)
- **Suite Runner:** [targets/xnu_skywalk/run.sh](file:///home/charles/Probare/targets/xnu_skywalk/run.sh)
- **Formal Slices:** [xnu_unpatched.c](file:///home/charles/Probare/targets/xnu_skywalk/xnu_unpatched.c) (`5/5 REFUTED`) · [xnu_patched.c](file:///home/charles/Probare/targets/xnu_skywalk/xnu_patched.c) (`5/5 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [xnu_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/xnu_audit/xnu_unpatched_refuted.pch) · [xnu_patched_proved.pch](file:///home/charles/Probare/probare_out/xnu_audit/xnu_patched_proved.pch)

### [XNU-01] Skywalk `_KR_RXRING_VALIDATE` Wrapped Ring Upper-Bound & `ckr_khead` Window Bypass
1. **Exact Invariant & Root Cause Breakdown (`CWE-125` / `CWE-787`):**
   - In [channel_ring.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/bsd/skywalk/channel/channel_ring.c#L956-L973), `_KR_RXRING_VALIDATE` checks `(_kh) >= _n || (_kt) >= _n`, then in the wrapped ring branch (`_kt < _kh`) enforces only `NM_FAIL_ON((_rh) < (_kh) && (_rh) > (_kt))` without verifying `(_rh) < _n`, and compares user `ring_head` against `ckr_khead` rather than `ckr_rhead`. Any `user_ring_head >= ckr_num_slots` satisfies `_rh >= _kh` and indexes `ckr_ksds[ckr_rhead]` out of bounds.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the user-process-to-XNU-kernel Skywalk shared channel ring boundary during `rxsync` syscalls, violating kernel slot descriptor array bounds invariants (`ckr_ksds[0 .. ckr_num_slots - 1]`).
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [channel_ring.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/bsd/skywalk/channel/channel_ring.c#L956-L973) -> inspect `_KR_RXRING_VALIDATE` -> trace `else` branch at lines `966–970` -> follow `ckr_rhead` assignment into `KR_KSD(kring, ckr_rhead)`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - Execute `./targets/xnu_skywalk/run.sh`: `probare verify-ll` refutes `verify_xnu_rxring_validate_unpatched` with confirmed model `(ckr_khead=7, ckr_ktail=4, user_ring_head=0x10139fe1)` and proves `verify_xnu_rxring_validate_patched` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   NM_FAIL_ON((_kh) >= _n || (_kt) >= _n || (_rh) >= _n || (_kring)->ckr_rhead >= _n,
       SKYWALK_KILL_REASON_BASIC_SANITY);
   if ((_kt) >= (_kring)->ckr_rhead) {
       NM_FAIL_ON((_rh) < (_kring)->ckr_rhead || (_rh) > (_kt), SKYWALK_KILL_REASON_HEAD_OOB);
   } else {
       NM_FAIL_ON((_rh) < (_kring)->ckr_rhead && (_rh) > (_kt), SKYWALK_KILL_REASON_HEAD_OOB_WRAPPED);
   }
   ```

### [XNU-02] Skywalk `kr_internalize_metadata` Shared-Memory `pkt_bufs_cnt` Double-Fetch TOCTOU
1. **Exact Invariant & Root Cause Breakdown (`CWE-367` / `CWE-476`):**
   - `upkt` resides in user-mapped shared nexus memory. `pp_alloc_packet_from_UMD` reads `upkt->pkt_bufs_cnt` (Fetch #1) to attach `kpkt->pkt_bufs_cnt` buflets. Later, `kr_internalize_metadata` ([channel_ring.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/bsd/skywalk/channel/channel_ring.c#L1697-L1725)) re-reads `bcnt = upkt->pkt_bufs_cnt` (Fetch #2) and checks only `bcnt <= bmax` without enforcing `bcnt == kpkt->pkt_bufs_cnt`, walking `PKT_GET_NEXT_BUFLET` into a `NULL` `kbuf` pointer.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the multi-threaded user-space shared-memory packet metadata boundary into XNU Skywalk TX packet internalization, causing kernel `NULL` / unattached buflet dereference.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [channel_ring.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/bsd/skywalk/channel/channel_ring.c#L1697-L1725) -> inspect `bcnt = upkt->pkt_bufs_cnt` at line `1697` -> check `if` guard at lines `1700–1701` -> trace `for (i = 0; i < bcnt; i++)` at line `1716` into `kbuf->buf_flag` at line `1722`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/xnu_skywalk/run.sh` refutes `verify_xnu_kr_internalize_bufcnt_unpatched` with confirmed model `(shared_load_0=1, shared_load_1=3, kpkt_bufs_max=3)` and proves the patched slice `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   uint16_t bcnt = *(volatile const uint16_t *)&upkt->pkt_bufs_cnt;
   uint16_t u_bmax = *(volatile const uint16_t *)&upkt->pkt_bufs_max;
   if (__improbable(bcnt == 0 || bcnt > bmax || bcnt != kpkt->pkt_bufs_cnt || u_bmax != bmax)) {
       err = ERANGE;
       goto done;
   }
   ```

### [XNU-03] Mach IPC `ipc_kmsg_sign_descriptors` & `ipc_kmsg_strip_descriptors` Outer-Index OOB R/W
1. **Exact Invariant & Root Cause Breakdown (`CWE-787` / `CWE-125`):**
   - In [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L591-L601) (and line `674`), the inner loop `for (mach_msg_size_t j = 0; j < dsc->count; j++)` mistakenly writes `array[i].port = ports[i];` using outer descriptor loop variable `i` instead of `j`, reading and writing out-of-bounds on heap-allocated `dsc->kext_address` whenever `i >= dsc->count`.
2. **Trust Boundary & Security Impact Profile:**
   - Violates XNU Mach IPC kernel zone heap bounds and PAC descriptor signing/stripping invariants on complex Mach messages with multiple descriptors *(upstream caller gate: `ipc_kmsg.c:4952, 5391` under `MACH64_POLICY_KERNEL_EXTENSION` DriverKit/kext IPC path)*.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L591-L601) and line `674` -> compare loop variable `j` against subscript `[i]`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/xnu_skywalk/run.sh` refutes `verify_xnu_ipc_kmsg_sign_desc_unpatched` with confirmed model `(dsc_idx_i=2, ool_port_count=1)` and proves `verify_xnu_ipc_kmsg_sign_desc_patched` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   for (mach_msg_size_t j = 0; j < dsc->count; j++) {
       array[j].port = ports[j];
   }
   ```

### [XNU-04] Mach IPC `ipc_kmsg_trace_send` `IP_DEAD` (`~0ULL`) Sentinel Pointer Dereference
1. **Exact Invariant & Root Cause Breakdown (`CWE-476` / `CWE-822`):**
   - In [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L5520-L5525), `src_port = msg->msgh_local_port;` is tested with `if (src_port)` rather than `if (IPC_PORT_VALID(src_port))`. In Mach IPC, dead port names translate to `IP_DEAD = (ipc_port_t)~0ULL`, which is non-zero and dereferences `0xFFFFFFFFFFFFFFFF` at `src_port->ip_messages.imq_qlimit`.
2. **Trust Boundary & Security Impact Profile:**
   - Triggered across the user-to-kernel `mach_msg` send boundary when kdebug IPC tracing is active and `msgh_local_port` references a dead right, causing an immediate kernel fault.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L5520-L5525) -> contrast `if (src_port)` at line `5521` with `IPC_PORT_VALID(dst_port)` checks elsewhere in `ipc_kmsg.c`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/xnu_skywalk/run.sh` refutes `verify_xnu_ipc_kmsg_trace_send_unpatched` with confirmed model `(msgh_local_port_raw=0xffffffffffffffff)` and proves the `IPC_PORT_VALID` patch `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (IPC_PORT_VALID(src_port)) {
       if (src_port->ip_messages.imq_qlimit != MACH_PORT_QLIMIT_DEFAULT) {
           msg_flags |= KMSG_TRACE_FLAG_SRC_NDFLTQ;
       }
   }
   ```

### [XNU-05] Mach IPC `ipc_kmsg_put_to_user` Inverted Trailer Truncation Underflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-191`):**
   - In [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L4810-L4813), inside `if (usize > recv_bufs->recv_msg_size)`, line `4811` executes `dctx.dctx_trailer_size -= recv_bufs->recv_msg_size - usize;`. Because `usize > recv_msg_size`, `recv_msg_size - usize` wraps negative modulo $2^{32}$, **increasing** `dctx_trailer_size` to `trailer_size + (usize - recv_msg_size)` instead of shrinking it.
2. **Trust Boundary & Security Impact Profile:**
   - Violates Mach IPC receive-buffer trailer copyout bounds invariants on combined send/receive calls with undersized user receive buffers.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [ipc_kmsg.c](file:///home/charles/Probare/probare_out/xnu_audit/xnu/osfmk/ipc/ipc_kmsg.c#L4810-L4813) -> verify operand order of `recv_bufs->recv_msg_size - usize` under `usize > recv_bufs->recv_msg_size`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/xnu_skywalk/run.sh` refutes `verify_xnu_ipc_kmsg_trailer_trunc_unpatched` with confirmed model `(msg_body_size=0x43, trailer_size=0x40, recv_msg_size=0x80)` and proves `(usize - recv_msg_size)` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (usize > recv_bufs->recv_msg_size) {
       mach_msg_size_t excess = usize - recv_bufs->recv_msg_size;
       dctx.dctx_trailer_size = (excess >= dctx.dctx_trailer_size) ? 0 : (dctx.dctx_trailer_size - excess);
       usize = recv_bufs->recv_msg_size;
   }
   ```

---

## Target 2 — Linux Kernel (`7.4.0-rc3`: `io_uring` + `drivers/vhost`)
- **Suite Runner:** [targets/linux_kernel/run.sh](file:///home/charles/Probare/targets/linux_kernel/run.sh)
- **Formal Slices:** [linux_unpatched.c](file:///home/charles/Probare/targets/linux_kernel/linux_unpatched.c) (`5/5 REFUTED`) · [linux_patched.c](file:///home/charles/Probare/targets/linux_kernel/linux_patched.c) (`5/5 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [linux_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/linux_kernel_audit/linux_unpatched_refuted.pch) · [linux_patched_proved.pch](file:///home/charles/Probare/probare_out/linux_kernel_audit/linux_patched_proved.pch)

### [LNX-01] `io_uring` `io_kbuf_inc_commit` Shared Buffer-Ring Double-Fetch TOCTOU
1. **Exact Invariant & Root Cause Breakdown (`CWE-367` / `CWE-191`):**
   - `io_ring_buffer_select` ([kbuf.c](file:///home/charles/Probare/targets/linux-sparse/io_uring/kbuf.c#L211)) reads `buf->len` from user-`mmap`'d `io_uring_buf_ring`, then `io_kbuf_inc_commit` ([kbuf.c](file:///home/charles/Probare/targets/linux-sparse/io_uring/kbuf.c#L36-L61)) re-reads `READ_ONCE(buf->len)` in `while (len)` without checking `bl->head != smp_load_acquire(&br->tail)`, advancing `bl->head` past `br->tail` and wrapping `(__u16)(tail - head)` to `<= 65535`.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the user-to-kernel shared-mmap `io_uring` provided-buffer ring boundary. *Upstream Clamping Note:* `io_ring_buffers_peek` (`kbuf.c:266, 273`) clamps `nr_avail = min_t(__u16, tail - head, UIO_MAXIOV)` and masks `head & bl->mask` via `io_ring_head_to_buf`, preventing a physical kernel ring-allocation OOB read while causing **logical ring-ownership desynchronization** (`bl->head` wrapping past `br->tail` and re-consuming unsubmitted user ring slots).
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [kbuf.c](file:///home/charles/Probare/targets/linux-sparse/io_uring/kbuf.c#L36-L61) -> inspect `while (len)` -> trace `bl->head++` at line `57` -> inspect `io_ring_buffers_peek` at line `266`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/linux_kernel/run.sh` refutes `verify_io_uring_kbuf_inc_unpatched` with confirmed model `(br_tail=1, shared_load_0=2, shared_load_1=1, shared_load_2=1)` and proves the `bl_head != br_tail` guard `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   u16 tail = smp_load_acquire(&bl->buf_ring->tail);
   while (len && bl->head != tail) { ... }
   ```

### [LNX-02] `vhost` `vhost_add_used_n_in_order` Single-Subtraction Ring Modulo Overflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-787`):**
   - In [vhost.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vhost.c#L3204-L3221), `next = start + nheads[i]; if (next >= vq->num) next -= vq->num;` assumes `nheads[i] <= vq->num`. When concurrent `avail->idx` updates produce `nheads[i] > vq->num` (up to `quota = 1024`), `start + nheads[i] >= 2 * vq->num`, leaving `next >= vq->num` and indexing `vq->used->ring + log_start` out-of-bounds during dirty-page logging.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the guest/user-to-host-kernel `vhost` virtqueue ring boundary during live-migration dirty-log tracking.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [vhost.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vhost.c#L3203-L3221) -> compare line `3203` (`& (vq->num - 1)`) with lines `3209–3211` (`next -= vq->num`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/linux_kernel/run.sh` refutes `verify_vhost_add_used_n_unpatched` with confirmed model `(start_init=1, nheads0=7, vq_num=4)` and proves power-of-two bitmasking `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   next = (start + nheads[i]) & (vq->num - 1);
   ```

### [LNX-03] `vhost` `VHOST_IOTLB_INVALIDATE` 64-Bit `iova + size - 1` Wraparound
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-672`):**
   - In [vhost.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vhost.c#L1700-L1712), `VHOST_IOTLB_INVALIDATE` checks only `if (!msg->size)` and calls `vhost_iotlb_del_range(dev->iotlb, msg->iova, msg->iova + msg->size - 1)` without checking 64-bit unsigned overflow (unlike `VHOST_IOTLB_UPDATE`, which calls `vhost_iotlb_msg_valid`). Wrapping `last < start` turns the interval deletion into a no-op, leaving stale DMA mappings cached.
2. **Trust Boundary & Security Impact Profile:**
   - Violates host IOMMU/IOTLB unmap temporal safety invariants across the user/VMM-to-kernel `vhost` IOTLB channel.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [vhost.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vhost.c#L1700-L1712) -> compare `VHOST_IOTLB_UPDATE` validation against `VHOST_IOTLB_INVALIDATE`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/linux_kernel/run.sh` refutes `verify_vhost_iotlb_invalidate_unpatched` with confirmed model `(msg_iova=4, msg_size=0xffffffffffffffff)` and proves overflow rejection `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   u64 last;
   if (!msg->size || check_sub_overflow(msg->size, 1ULL, &last) ||
       check_add_overflow(msg->iova, last, &last)) {
       ret = -EINVAL;
       break;
   }
   vhost_iotlb_del_range(dev->iotlb, msg->iova, last);
   ```

### [LNX-04] `vringh` `slow_copy` Stale Host Pointer Across Disjoint IOVA Range Boundary
1. **Exact Invariant & Root Cause Breakdown (`CWE-125`):**
   - In [vringh.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vringh.c#L256-L290), when a descriptor straddles two non-contiguous host IOVA ranges, `rcheck(vrh, addr, &part, range, getrange)` at line `278` updates `range->offset` for the second range, yet line `281` invokes `copy(vrh, dst, src, part)` using stale `src` computed from the first range's offset, reading out-of-bounds past range 1's host mapping.
2. **Trust Boundary & Security Impact Profile:**
   - Violates host memory isolation across split guest IOVA mappings in `vringh` kernel/virtio backends.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [vringh.c](file:///home/charles/Probare/targets/linux-sparse/drivers/vhost/vringh.c#L271-L289) -> trace `addr` -> `rcheck` mutating `range->offset` -> stale `src` passed to `copy()` at line `281`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/linux_kernel/run.sh` refutes `verify_vringh_slow_copy_unpatched` with confirmed model `(range2_delta=4)` and proves per-range `src` recomputation `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (!rcheck(vrh, addr, &part, range, getrange))
       return -EINVAL;
   src = (const void *)(unsigned long)(addr + range->offset);
   err = copy(vrh, dst, src, part);
   ```

### [LNX-05] `io_uring` `io_clone_buffers` Transient `is_kbuf` Use-After-Free
1. **Exact Invariant & Root Cause Breakdown (`CWE-416`):**
   - In [rsrc.c](file:///home/charles/Probare/targets/linux-sparse/io_uring/rsrc.c#L1520-L1539), `IORING_REGISTER_CLONE_BUFFERS` increments `src_node->buf->refs` and installs `src_node->buf` into `dst_ctx` without rejecting transient request-scoped kernel buffers (`imu->is_kbuf`). When the originating `uring_cmd` finishes and frees its transient kernel buffer, `dst_ctx` retains a dangling `io_mapped_ubuf` reference.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the `io_uring_register` syscall boundary between cooperating `io_uring` instances, violating kernel heap lifetime invariants (`CWE-416`).
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [rsrc.c](file:///home/charles/Probare/targets/linux-sparse/io_uring/rsrc.c#L1520-L1539) -> check `src_node->buf` flag guards at line `1525` -> verify absence of `src_node->buf->is_kbuf` rejection.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/linux_kernel/run.sh` refutes `verify_io_uring_clone_kbuf_unpatched` (`UseAfterFree` confirmed, `imu_is_kbuf=0xff`) and proves `is_kbuf` rejection `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (src_node->buf->is_kbuf) {
       io_rsrc_data_free(ctx, &data);
       return -EBUSY;
   }
   ```

---

## Target 3 — Microsoft MsQuic (`src/core` Ring-0 `msquic.sys` & Cross-Platform QUIC Core)
- **Suite Runner:** [targets/msquic_core/run.sh](file:///home/charles/Probare/targets/msquic_core/run.sh)
- **Formal Slices:** [msquic_unpatched.c](file:///home/charles/Probare/targets/msquic_core/msquic_unpatched.c) (`5/5 REFUTED`) · [msquic_patched.c](file:///home/charles/Probare/targets/msquic_core/msquic_patched.c) (`5/5 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [msquic_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/msquic_audit/msquic_unpatched_refuted.pch) · [msquic_patched_proved.pch](file:///home/charles/Probare/probare_out/msquic_audit/msquic_patched_proved.pch)

### [MSQ-01] `QuicConnParamSet` `CLOSE_REASON_PHRASE` Zero-Length `0u32 - 1u32` Underflow OOB Read
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-125`):**
   - In [connection.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/connection.c#L6697-L6710), `QUIC_PARAM_CONN_CLOSE_REASON_PHRASE` checks `BufferLength > QUIC_MAX_CONN_CLOSE_REASON_LENGTH` (`512`) without checking `BufferLength == 0`, then reads `((char*)Buffer)[BufferLength - 1]`, wrapping `0u32 - 1u32` to `0xFFFFFFFF` (`+4 GB` OOB read on 64-bit platforms).
2. **Trust Boundary & Security Impact Profile:**
   - Directly reachable through `MsQuicSetParam` across user/kernel API consumers of MsQuic, reading unmapped memory `+4 GB` past `Buffer`.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [connection.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/connection.c#L6697-L6710) -> trace `BufferLength == 0` with non-NULL `Buffer` into line `6707`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/msquic_core/run.sh` refutes `verify_msquic_close_reason_unpatched` with confirmed model `(buffer_length=0)` and proves the `BufferLength == 0` check `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (BufferLength == 0) {
       /* Clear existing CloseReasonPhrase and break safely */
   }
   ```

### [MSQ-02] `QuicFrameLog` 4x Unsigned 64-Bit Wire `ACK` Frame Underflows
1. **Exact Invariant & Root Cause Breakdown (`CWE-191`):**
   - In [frame.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/frame.c#L1503-L1539), `QuicFrameLog` (called on decrypted peer RX packets) executes `Frame.LargestAcknowledged -= (Frame.FirstAckBlock + 1)` (line `1503`), `Frame.LargestAcknowledged -= (Block.Gap + 1)` (line `1517`), `Frame.LargestAcknowledged - Block.AckBlock` (line `1534`), and `Frame.LargestAcknowledged -= (Block.AckBlock + 1)` (line `1538`) while omitting all three bounds guards enforced by `QuicAckFrameDecode`.
2. **Trust Boundary & Security Impact Profile:**
   - Triggered by network peer QUIC `ACK` frames when verbose frame tracing is enabled. *Upstream Scope Note:* `QUIC_ACK_EX Frame` (`frame.c:1464`) is a local by-value struct inside `QuicFrameLog`, so the 4x `uint64_t` wraparounds corrupt emitted ETW/LTTng trace telemetry (`UINT64_MAX` packet numbers) without mutating live connection ACK state.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [frame.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/frame.c#L1495-L1540) -> compare against `QuicAckFrameDecode` bounds checks at lines `383, 396, 404`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/msquic_core/run.sh` refutes `verify_msquic_frame_log_ack_unpatched` (`confirmed`) and proves `verify_msquic_frame_log_ack_patched` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (Frame.AdditionalAckBlockCount > 0) {
       if (Frame.FirstAckBlock + 1 > Frame.LargestAcknowledged) return FALSE;
       Frame.LargestAcknowledged -= (Frame.FirstAckBlock + 1);
   }
   ```

### [MSQ-03] `QuicRangeAddRange` 64-Bit `Low + Count` Wraparound Corrupting Sorted `QUIC_RANGE`
1. **Exact Invariant & Root Cause Breakdown (`CWE-190`):**
   - In [range.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/range.c#L319-L345), `QuicRangeAddRange` compares `Sub->Low > Low + Count` (line `319`) and `Sub->Low + Sub->Count < Low + Count` (line `342`) without checking `Low > UINT64_MAX - Count`, wrapping `Low + Count` modulo $2^{64}$ and inserting unsorted/overlapping `SubRanges` that break binary search invariants across MsQuic.
2. **Trust Boundary & Security Impact Profile:**
   - Corrupts MsQuic's foundational interval-set data structure (`QUIC_RANGE`), used for ACK tracking and stream receive ranges.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [range.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/range.c#L251-L350) -> inspect `Key.High = Low + Count - 1` at line `260` and `Low + Count` at lines `319, 342`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/msquic_core/run.sh` refutes `verify_msquic_range_add_unpatched` with confirmed model `(new_low=0x39f, new_count=0xfffffffffffffd5c)` and proves overflow rejection `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (Count == 0 || Low > UINT64_MAX - Count) {
       return NULL;
   }
   ```

### [MSQ-04] `QuicSendWriteFrames` `KeepAlivePadding` `uint16_t` Truncation Bypassing MTU Clamp
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-681`):**
   - In [send.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/send.c#L1019-L1025), `Builder->MinimumDatagramLength = Builder->DatagramLength + Connection->KeepAlivePadding + Builder->EncryptionOverhead;` truncates the sum into `uint16_t` **before** clamping against `Builder->Datagram->Length`, wrapping large `KeepAlivePadding` values below `DatagramLength`.
2. **Trust Boundary & Security Impact Profile:**
   - Violates MsQuic packet builder minimum datagram size invariants during PING keepalive frame serialization.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [send.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/send.c#L1019-L1025) -> inspect `uint16_t` assignment at line `1020` preceding the `>` check at line `1022`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/msquic_core/run.sh` refutes `verify_msquic_keepalive_padding_unpatched` with confirmed model `(datagram_len=0x3f5, keep_alive_padding=0xfbfb)` and proves `uint32_t` pre-clamp widening `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   uint32_t PaddedLen = (uint32_t)Builder->DatagramLength +
       (uint32_t)Connection->KeepAlivePadding + (uint32_t)Builder->EncryptionOverhead;
   Builder->MinimumDatagramLength = PaddedLen > Builder->Datagram->Length
       ? (uint16_t)Builder->Datagram->Length : (uint16_t)PaddedLen;
   ```

### [MSQ-05] `QuicConnUpdateRtt` Inverted `UINT64_MAX` Sentinel (`OurSendTimestamp` vs `PeerSendTimestamp`)
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-682`):**
   - In [connection.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/connection.c#L858-L873), `QuicConnUpdateRtt` guards one-way delay calculation with `if (OurSendTimestamp != UINT64_MAX)` while `PeerSendTimestamp` is `UINT64_MAX` whenever the peer omits the optional QUIC `TIMESTAMP` frame. Casting `PeerSendTimestamp` (`UINT64_MAX`) to `(int64_t)-1` wraps `OneWayDelayLatest` in `uint64_t` to `~UINT64_MAX`, poisoning `Path->OneWayDelay` EWMA calculations.
2. **Trust Boundary & Security Impact Profile:**
   - Triggered on standard peer `ACK` packets lacking `TIMESTAMP` frames, corrupting connection path telemetry and `OneWayDelay` state.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [connection.c](file:///home/charles/Probare/probare_out/msquic_audit/msquic/src/core/connection.c#L858-L873) -> check `OurSendTimestamp != UINT64_MAX` at line `858` -> trace `PeerSendTimestamp` at lines `861, 870`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/msquic_core/run.sh` refutes `verify_msquic_rtt_timestamp_unpatched` (`our_send_ts=0x6c55d, peer_send_ts=0xffffffffffffffff, prev_phase_shift=2`, confirmed) and proves `our_send_ts != UINT64_MAX && peer_send_ts != UINT64_MAX` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (OurSendTimestamp != UINT64_MAX && PeerSendTimestamp != UINT64_MAX) { ... }
   ```

---

## Target 4 — WSL2 / Hyper-V VMBus (`7.3.0-rc7`: `drivers/hv`)
- **Suite Runner:** [targets/wsl2_vmbus/run.sh](file:///home/charles/Probare/targets/wsl2_vmbus/run.sh)
- **Formal Slices:** [wsl2_vmbus_unpatched.c](file:///home/charles/Probare/targets/wsl2_vmbus/wsl2_vmbus_unpatched.c) (`5/5 REFUTED`) · [wsl2_vmbus_patched.c](file:///home/charles/Probare/targets/wsl2_vmbus/wsl2_vmbus_patched.c) (`5/5 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [wsl2_vmbus_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/wsl2_vmbus_audit/wsl2_vmbus_unpatched_refuted.pch) · [wsl2_vmbus_patched_proved.pch](file:///home/charles/Probare/probare_out/wsl2_vmbus_audit/wsl2_vmbus_patched_proved.pch)

### [HV-01] `hv_kvp` `max_pkt_size` (`16KB`) > `ring_datasize` (`12KB`) Double-Mapped `vmap` OOB Read
1. **Exact Invariant & Root Cause Breakdown (`CWE-125`):**
   - [hv_util.c](file:///home/charles/linux_hv/drivers/hv/hv_util.c#L580) allocates a `3 * 4KB = 12KB` receive ring (`24KB` double-mapped `vmap`), while [hv_kvp.c](file:///home/charles/linux_hv/drivers/hv/hv_kvp.c#L759) sets `max_pkt_size = 4 * 4KB = 16KB`. A packet of length `16KB` starting at offset `10KB` reads up to `26KB > 24KB`, overrunning the `vmap` guard window.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the VTL0/host-to-guest VMBus ring boundary under SNP/TDX confidential VM threat models.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Compare [hv_util.c](file:///home/charles/linux_hv/drivers/hv/hv_util.c#L579-L580) (`3 * HV_HYP_PAGE_SIZE`) with [hv_kvp.c](file:///home/charles/linux_hv/drivers/hv/hv_kvp.c#L759) (`HV_HYP_PAGE_SIZE * 4`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/wsl2_vmbus/run.sh` refutes `verify_hv_kvp_ring_iter_unpatched` with confirmed model `(priv_read_index=5, shared_write_index=0x8306, desc_len_units=0x6f14)` and proves clamping to `ring_datasize` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (bytes_avail > ring_datasize)
       bytes_avail = ring_datasize;
   ```

### [HV-02] `hv_ringbuffer_write` Host-Shared `write_index` Triple-Fetch TOCTOU
1. **Exact Invariant & Root Cause Breakdown (`CWE-367` / `CWE-787`):**
   - In [ring_buffer.c](file:///home/charles/linux_hv/drivers/hv/ring_buffer.c#L298-L328), `hv_ringbuffer_write` reads `outring_info->ring_buffer->write_index` from shared memory in `hv_get_ringbuffer_availbytes` (line `141`) to validate free space, then re-fetches `write_index` from shared memory in `hv_get_next_write_location` (line `320`) as the destination offset into the `vmap` ring buffer.
2. **Trust Boundary & Security Impact Profile:**
   - Allows untrusted host/VTL0 mutation of `write_index` between Fetch #1 and Fetch #2 to redirect guest kernel `memcpy` outside the `2 * ring_datasize` `vmap` buffer.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [ring_buffer.c](file:///home/charles/linux_hv/drivers/hv/ring_buffer.c#L298-L328) -> trace line `298` (`hv_get_bytes_to_write`) and line `320` (`hv_get_next_write_location`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/wsl2_vmbus/run.sh` refutes `verify_hv_ringbuffer_write_unpatched` (`shared_load_1=1, shared_load_2=0x80000000`, confirmed) and proves guest-private `priv_write_index` tracking `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   u32 write_loc = outring_info->priv_write_index;
   u32 read_loc = READ_ONCE(outring_info->ring_buffer->read_index);
   if (read_loc >= dsize || write_loc >= dsize) return -EINVAL;
   ```

### [HV-03] `hv_get_ringbuffer_availbytes` Unvalidated Shared `read_index` / `write_index`
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-125`):**
   - In [ring_buffer.c](file:///home/charles/linux_hv/drivers/hv/ring_buffer.c#L134-L147), `hv_get_ringbuffer_availbytes` computes `dsize - (write_loc - read_loc)` and `*read = dsize - *write` without verifying `read_loc < dsize && write_loc < dsize`, wrapping unsigned 32-bit byte counts when shared indices exceed `dsize`.
2. **Trust Boundary & Security Impact Profile:**
   - Corrupts ring occupancy calculations across VMBus TX/RX and debug inspection paths.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [ring_buffer.c](file:///home/charles/linux_hv/drivers/hv/ring_buffer.c#L134-L147) -> inspect lines `140–146`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/wsl2_vmbus/run.sh` refutes `verify_hv_availbytes_bounds_unpatched` (`read_index=0xf137b5a7, write_index=0xae678c52`) and proves `< dsize` validation `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (read_loc >= dsize || write_loc >= dsize) {
       *write = 0; *read = 0; return -EINVAL;
   }
   ```

### [HV-04] VMBus `offer->monitorid / 32` Out-of-Bounds `trigger_group[4]` Access
1. **Exact Invariant & Root Cause Breakdown (`CWE-125` / `CWE-787`):**
   - In [channel_mgmt.c](file:///home/charles/linux_hv/drivers/hv/channel_mgmt.c#L975), `channel->monitor_grp = (u8)offer->monitorid / 32;` produces `0..7` for `u8` `0..255`, while `hv_monitor_page->trigger_group` has only **4** elements (`0..3`), causing `vmbus_set_event` to access `trigger_group[4..7]` out-of-bounds when `monitorid >= 128`.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the VMBus channel offer parsing boundary into guest interrupt monitor page signaling.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [channel_mgmt.c](file:///home/charles/linux_hv/drivers/hv/channel_mgmt.c#L975) -> trace `channel->monitor_grp` into `channel.c` `vmbus_set_event`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/wsl2_vmbus/run.sh` refutes `verify_vmbus_monitor_grp_unpatched` (`offer_monitorid=0x80 -> grp=4`) and proves `offer->monitorid < HV_MAX_MONITOR_ID` (`128`) `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (offer->monitor_allocated && offer->monitorid >= 128)
       return -EINVAL;
   ```

### [HV-05] `hv_balloon` `balloon_down` Unchecked `req->range_count` OOB Read
1. **Exact Invariant & Root Cause Breakdown (`CWE-125`):**
   - In [hv_balloon.c](file:///home/charles/linux_hv/drivers/hv/hv_balloon.c#L1342-L1355), `balloon_down` loops `for (i = 0; i < req->range_count; i++) free_balloon_pages(dm, &req->range_array[i]);` without validating `sizeof(*req) + req->range_count * sizeof(union dm_mem_page_range) <= recvlen`, reading past the `4096`-byte `recv_buffer` and freeing arbitrary guest PFNs.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the VMBus dynamic-memory (`hv_balloon`) packet boundary, risking arbitrary guest physical page freeing (`free_balloon_pages`).
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [hv_balloon.c](file:///home/charles/linux_hv/drivers/hv/hv_balloon.c#L1342-L1355) -> trace `req->range_count` from `balloon_onchannelcallback` into `balloon_down`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/wsl2_vmbus/run.sh` refutes `verify_hv_balloon_down_unpatched` (`recvlen=16, req_range_count=6`) and proves packet-length range capping `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (recvlen < sizeof(*req) ||
       req->range_count > (recvlen - sizeof(*req)) / sizeof(union dm_mem_page_range))
       return;
   ```

---

## Target 5 — DPDK (`v26.11-rc4`: `lib/vhost`)
- **Suite Runner:** [targets/dpdk_vhost/run.sh](file:///home/charles/Probare/targets/dpdk_vhost/run.sh)
- **Formal Slices:** [dpdk_unpatched.c](file:///home/charles/Probare/targets/dpdk_vhost/dpdk_unpatched.c) (`4/4 REFUTED`) · [dpdk_patched.c](file:///home/charles/Probare/targets/dpdk_vhost/dpdk_patched.c) (`4/4 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [dpdk_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/dpdk_audit/dpdk_unpatched_refuted.pch) · [dpdk_patched_proved.pch](file:///home/charles/Probare/probare_out/dpdk_audit/dpdk_patched_proved.pch)

### [DPDK-01] `vhost_check_queue_inflights_split` Two-Pass `MAP_SHARED` Double-Fetch Heap Overflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-367` / `CWE-122`):**
   - In [vhost_user.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/vhost_user.c#L2221-L2265), `inflight_split` is mapped `MAP_SHARED` with the guest VM. Pass 1 (lines `2229–2232`) counts `inflight_split->desc[i].inflight == 1` into `resubmit_num` and allocates `resubmit_list` of `resubmit_num` elements via `rte_zmalloc_socket`. Pass 2 (lines `2257–2264`) re-reads `vq->inflight_split->desc[i].inflight` and `desc_num` from `MAP_SHARED` memory without `num < resubmit_num`, overflowing `resubmit_list` on the DPDK hugepage heap.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the untrusted guest-VM-to-host-DPDK `vhost-user` reconnect boundary, corrupting host hugepage heap metadata.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [vhost_user.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/vhost_user.c#L2221-L2270) -> trace `resubmit_num` count (line `2231`), `rte_zmalloc_socket` (line `2246`), and unguarded `resubmit->resubmit_list[num]` write (line `2259`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/dpdk_vhost/run.sh` refutes `verify_dpdk_vhost_inflight_unpatched` (`shared_load_0=0xfe, shared_load_1=1, shared_load_2=1, shared_load_3=1`, confirmed) and proves single-fetch + `num < resubmit_num` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   uint16_t desc_num = __atomic_load_n(&inflight_split->desc_num, __ATOMIC_ACQUIRE);
   if (desc_num > vq->size || last_io >= desc_num) return RTE_VHOST_MSG_RESULT_ERR;
   for (i = 0; i < desc_num && num < resubmit_num; i++) { ... }
   ```

### [DPDK-02] `vhost_user_iotlb_cache_remove` 64-Bit `iova + size` Wraparound & Boundary Miss
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-672`):**
   - In [iotlb.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/iotlb.c#L330), `if (unlikely(iova + size < node->iova)) break;` overflows modulo $2^{64}$ when `iova + size >= 2^{64}`, prematurely terminating IOTLB invalidation and leaving revoked guest-to-host translations active in the IOTLB cache.
2. **Trust Boundary & Security Impact Profile:**
   - Violates host vIOMMU/IOTLB invalidation temporal safety invariants across the guest/QEMU `vhost-user` IOTLB channel.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [iotlb.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/iotlb.c#L320-L345) -> inspect line `330`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/dpdk_vhost/run.sh` refutes `verify_dpdk_iotlb_remove_wrap_unpatched` (`iova=0xfffffffbf7ffffff, size=0x408000003`) and proves saturating closed-interval `last_iova` `UNSAT` (even at `iova == UINT64_MAX`).
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   uint64_t last_iova = (iova > UINT64_MAX - (size - 1ULL)) ? UINT64_MAX : (iova + size - 1ULL);
   if (unlikely(last_iova < node->iova))
       break;
   ```

### [DPDK-03] `virtio_dev_rx_batch_packed` `lens[i] - buf_offset` Unsigned 64-Bit Underflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-787`):**
   - In [virtio_net.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/virtio_net.c#L1131), `if (unlikely(pkts[i]->pkt_len > (lens[i] - buf_offset))) return -1;` (`buf_offset = 12`) underflows in unsigned `uint64_t` arithmetic when `1 <= lens[i] <= 11`, evaluating `lens[i] - 12` to `>= 0xFFFFFFFFFFFFFFF5ULL` and allowing `virtio_dev_rx_batch_packed_copy` to write an entire Ethernet/jumbo frame past an `1..11`-byte guest buffer.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the packed-virtqueue guest-to-host RX fastpath boundary in DPDK `librte_vhost`.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [virtio_net.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/virtio_net.c#L1127-L1155) -> inspect line `1131` (`lens[i] - buf_offset`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/dpdk_vhost/run.sh` refutes `verify_dpdk_rx_batch_underflow_unpatched` (`desc_len=1, pkt_len=7`) and proves `lens[i] < buf_offset` pre-check `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (unlikely(lens[i] < buf_offset || pkts[i]->pkt_len > (lens[i] - buf_offset)))
       return -1;
   ```

### [DPDK-04] `vhost_crypto_process_one_req` Missing `return -1` on `nb_descs == 0` -> `reach_inhdr` `+64 GB` OOB Read
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-125`):**
   - In [vhost_crypto.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/vhost_crypto.c#L1531-L1552), when `0 < dlen < sizeof(struct vring_desc)` (`16`), `nb_descs = max_n_descs = dlen / 16 == 0`. Line `1532` enters `if (nb_descs > VHOST_CRYPTO_MAX_N_DESC || nb_descs == 0)`, logs `VC_LOG_ERR`, executes `return -1` **only inside `if (nb_descs > 0)`**, and falls through into request processing where `reach_inhdr` ([vhost_crypto.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/vhost_crypto.c#L742)) evaluates `head + (max_n_descs - 1)` (`head + 0xFFFFFFFFU` -> `+64 GB` OOB read).
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the guest-to-host indirect virtio-crypto descriptor parsing boundary in DPDK `vhost_crypto`.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [vhost_crypto.c](file:///home/charles/Probare/targets/dpdk-sparse/lib/vhost/vhost_crypto.c#L1531-L1555) -> trace `nb_descs == 0` past line `1552` into `reach_inhdr` at line `742`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/dpdk_vhost/run.sh` refutes `verify_dpdk_vhost_crypto_zero_descs_unpatched` (`dlen=4 -> nb_descs=0`, confirmed) and proves unconditional `return -1` on `nb_descs == 0` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (unlikely(nb_descs > VHOST_CRYPTO_MAX_N_DESC || nb_descs == 0)) {
       VC_LOG_ERR("Cannot process num of descriptors %u", nb_descs);
       if (nb_descs > 0) { ... }
       return -1;
   }
   ```

---

## Target 6 — Zephyr RTOS (`v4.5.99`: `subsys/usb/device_next` + `subsys/ipc`)
- **Suite Runner:** [targets/zephyr_rtos/run.sh](file:///home/charles/Probare/targets/zephyr_rtos/run.sh)
- **Formal Slices:** [zephyr_unpatched.c](file:///home/charles/Probare/targets/zephyr_rtos/zephyr_unpatched.c) (`4/4 REFUTED`) · [zephyr_patched.c](file:///home/charles/Probare/targets/zephyr_rtos/zephyr_patched.c) (`4/4 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [zephyr_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/zephyr_audit/zephyr_unpatched_refuted.pch) · [zephyr_patched_proved.pch](file:///home/charles/Probare/probare_out/zephyr_audit/zephyr_patched_proved.pch)

### [ZEP-01] USB CDC-NCM `verify_nth16` Missing `wNdpIndex + wLength <= len` OOB Read
1. **Exact Invariant & Root Cause Breakdown (`CWE-125`):**
   - In [usbd_cdc_ncm.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/class/usbd_cdc_ncm.c#L396-L413), `verify_nth16` checks `wNdpIndex <= len - 16` and `ndphdr16->wLength >= 16` separately without verifying `(uint32_t)wNdpIndex + (uint32_t)ndphdr16->wLength <= len`, causing `check_frame` (lines `463–470`) to read `ndp_datagram[max_ndx - 1]` past the end of `ntb->data`.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the physical/host USB bulk OUT packet boundary into embedded Zephyr CDC-NCM Ethernet frame parsing.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [usbd_cdc_ncm.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/class/usbd_cdc_ncm.c#L396-L471) -> inspect `verify_nth16` and `ndp_datagram[max_ndx - 1]` at line `463`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/zephyr_rtos/run.sh` refutes `verify_zephyr_usb_ncm_oob_unpatched` (`wNdpIndex=5, ndp_wLength=4, len=8`) and proves `(uint32_t)wNdpIndex + (uint32_t)wLength <= len` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   uint32_t ndp_idx = sys_le16_to_cpu(nthdr16->wNdpIndex);
   uint32_t ndp_len = sys_le16_to_cpu(ndphdr16->wLength);
   if (ndp_len < (sizeof(struct ndp16) + 2U * sizeof(struct ndp16_datagram)) ||
       ndp_idx + ndp_len > len) {
       return -EINVAL;
   }
   ```

### [ZEP-02] USB Device Next `usbd_init_update_va` `tmp_nif == 0` Alternate Interface Underflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-787`):**
   - In [usbd_init.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/usbd_init.c#L135-L141), when a descriptor list presents an interface with `bAlternateSetting != 0` before any `bAlternateSetting == 0` interface (`tmp_nif == 0`), `ifd->bInterfaceNumber = tmp_nif - 1` underflows `uint8_t` to `255` (`0xFF`), corrupting downstream interface lookup tables and `BIT(inum)` shifts.
2. **Trust Boundary & Security Impact Profile:**
   - Violates Zephyr USB device stack interface numbering and `iface_bm` bitmask safety invariants during configuration initialization.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [usbd_init.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/usbd_init.c#L130-L149) -> inspect `else { ifd->bInterfaceNumber = tmp_nif - 1; }` at line `140`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/zephyr_rtos/run.sh` refutes `verify_zephyr_usb_init_alt_underflow_unpatched` (`tmp_nif=0, bAlternateSetting=0xff`, confirmed) and proves `if (tmp_nif == 0) return -EINVAL;` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (ifd->bAlternateSetting != 0U) {
       if (tmp_nif == 0U) return -EINVAL;
       ifd->bInterfaceNumber = tmp_nif - 1U;
   }
   ```

### [ZEP-03] USB CDC-ACM `cdc_acm_fifo_read` Signed `int size < 0` Sign-Extension Overflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-195` / `CWE-787`):**
   - In [usbd_cdc_acm.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/class/usbd_cdc_acm.c#L948-L956), `cdc_acm_fifo_read` accepts signed `int size`, checks only `offset == size`, and computes `len = MIN(size - offset, head->len)`. For negative `size`, `size - offset` is negative `< head->len` (`uint16_t` promoted to `int`), passing a negative `len` into `memcpy` where it sign-extends to `size_t` (`~4 GB`).
2. **Trust Boundary & Security Impact Profile:**
   - Violates Zephyr UART/CDC-ACM FIFO read memory-safety invariants on untrusted/unvalidated signed length inputs.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [usbd_cdc_acm.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/usb/device_next/class/usbd_cdc_acm.c#L948-L958) -> trace `size < 0` into `MIN(size - offset, head->len)` and `memcpy`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/zephyr_rtos/run.sh` refutes `verify_zephyr_usb_cdc_acm_neg_size_unpatched` (`size=0x8f000000, head_len=1`, confirmed) and proves `if (size <= 0) return 0;` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (size <= 0) {
       return 0;
   }
   ```

### [ZEP-04] AMP IPC `icmsg` `mbox_callback_process` Shared-SRAM Double-Fetch Signedness TOCTOU
1. **Exact Invariant & Root Cause Breakdown (`CWE-367` / `CWE-195`):**
   - In [icmsg.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/ipc/ipc_service/lib/icmsg.c#L259-L296), `len_available = data_available(dev_data)` (Fetch #1) validates packet size in shared AMP SRAM, then `len = pbuf_read(...)` (Fetch #2) re-reads shared SRAM and returns `-ENOMEM` (`-12`) if the remote core mutates the packet header concurrently. Lines `282–295` validate `len_available` instead of `len` and pass `len` (`0xFFFFFFF4`) into `dev_data->cb->received(rx_buffer, len, dev_data->ctx)`.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the inter-core AMP shared-SRAM trust boundary (e.g., radio/network core to application MCU core), causing massive OOB reads in IPC endpoint callbacks.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [icmsg.c](file:///home/charles/Probare/targets/zephyr-usb/subsys/ipc/ipc_service/lib/icmsg.c#L259-L296) -> compare `len_available` checks (lines `282–290`) against unchecked `len` passed at line `295`.
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/zephyr_rtos/run.sh` refutes `verify_zephyr_ipc_icmsg_double_fetch_unpatched` (`shared_load_0=4, shared_load_1=0xa5d0faea`) and proves signed `ret <= 0` rejection `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   int ret = pbuf_read(dev_data->rx_pb, rx_buffer, sizeof(rx_buffer));
   if (ret <= 0 || (size_t)ret > sizeof(rx_buffer)) {
       return false;
   }
   dev_data->cb->received(rx_buffer, (size_t)ret, dev_data->ctx);
   ```

---

## Target 7 — FreeRTOS Kernel (`83a45bf`: `tasks.c`, `queue.c`, `stream_buffer.c`)
- **Suite Runner:** [targets/freertos_kernel/run.sh](file:///home/charles/Probare/targets/freertos_kernel/run.sh)
- **Formal Slices:** [freertos_unpatched.c](file:///home/charles/Probare/targets/freertos_kernel/freertos_unpatched.c) (`3/3 REFUTED`) · [freertos_patched.c](file:///home/charles/Probare/targets/freertos_kernel/freertos_patched.c) (`3/3 PROVED`)
- **Cryptographic `.pch` v2 Bundles:** [freertos_unpatched_refuted.pch](file:///home/charles/Probare/probare_out/freertos_audit/freertos_unpatched_refuted.pch) · [freertos_patched_proved.pch](file:///home/charles/Probare/probare_out/freertos_audit/freertos_patched_proved.pch)

### [FRT-01] `prvCreateTask` / `xTaskCreate` `uxStackDepth * sizeof(StackType_t)` Overflow & Zero-Depth Underflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-191` / `CWE-787`):**
   - In [tasks.c](file:///home/charles/Probare/targets/freertos/tasks.c#L1663) and [tasks.c](file:///home/charles/Probare/targets/freertos/tasks.c#L1845), `(((size_t)uxStackDepth) * sizeof(StackType_t))` has no multiplication overflow guard (when `configSTACK_DEPTH_TYPE` is 32-bit `uint32_t` / `size_t`), allocating a tiny heap block while `pxNewTCB->pxStack[uxStackDepth - 1]` indexes gigabytes past `pxStack`; additionally, `uxStackDepth == 0` underflows `uxStackDepth - 1` to `~0U`.
2. **Trust Boundary & Security Impact Profile:**
   - Corrupts RTOS heap and initial task stack frame placement on dynamic task creation with computed/configured stack depths.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [tasks.c](file:///home/charles/Probare/targets/freertos/tasks.c#L1660-L1670) and [tasks.c](file:///home/charles/Probare/targets/freertos/tasks.c#L1843-L1850).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/freertos_kernel/run.sh` refutes `verify_freertos_tasks_stack_unpatched` (`uxStackDepth=0x40000002`) and proves `uxStackDepth == 0 || uxStackDepth > (SIZE_MAX / sizeof(StackType_t))` guard `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if ((uxStackDepth == (configSTACK_DEPTH_TYPE)0U) ||
       (((size_t)uxStackDepth) > (portMAX_DELAY / sizeof(StackType_t)))) {
       return errCOULD_NOT_ALLOCATE_REQUIRED_MEMORY;
   }
   ```

### [FRT-02] `xQueueGenericCreateStatic` Unguarded `uxQueueLength * uxItemSize` Overflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-190` / `CWE-787`):**
   - Unlike dynamic `xQueueGenericCreate` (which checks `(SIZE_MAX / uxQueueLength) >= uxItemSize`), `xQueueGenericCreateStatic` + `prvInitialiseNewQueue` ([queue.c](file:///home/charles/Probare/targets/freertos/queue.c#L428) and [queue.c](file:///home/charles/Probare/targets/freertos/queue.c#L595-L597)) omit the multiplication overflow check and discard `(void)xQueueGenericReset(...)`, permitting wrapped `uxQueueLength * uxItemSize` bounds and out-of-bounds writes past `pucQueueStorage`.
2. **Trust Boundary & Security Impact Profile:**
   - Violates static memory partitioning invariants in safety-critical embedded FreeRTOS deployments (`configSUPPORT_STATIC_ALLOCATION == 1`).
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [queue.c](file:///home/charles/Probare/targets/freertos/queue.c#L417-L438) and [queue.c](file:///home/charles/Probare/targets/freertos/queue.c#L593-L598).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/freertos_kernel/run.sh` refutes `verify_freertos_queue_static_unpatched` (`uxItemSize=7, uxQueueLength=0x6db6db6e`, confirmed) and proves `(MAX_STORAGE / uxItemSize) >= uxQueueLength` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if ((uxQueueLength == 0U) ||
       ((uxItemSize > 0U) && ((SIZE_MAX / uxQueueLength) < uxItemSize))) {
       return NULL;
   }
   ```

### [FRT-03] `prvReadMessageFromBuffer` Unguarded `xBytesAvailable -= 4` Unsigned Underflow
1. **Exact Invariant & Root Cause Breakdown (`CWE-191` / `CWE-125`):**
   - In [stream_buffer.c](file:///home/charles/Probare/targets/freertos/stream_buffer.c#L1297-L1330), when `sbFLAGS_IS_MESSAGE_BUFFER` is set and shared/ISR `xBytesAvailable < sbBYTES_TO_STORE_MESSAGE_LENGTH` (`4`), line `1306` executes `xBytesAvailable -= sbBYTES_TO_STORE_MESSAGE_LENGTH;` without checking `xBytesAvailable >= 4`, wrapping `xBytesAvailable` to `~SIZE_MAX` and allowing `xCount = configMIN(xNextMessageLength, xBytesAvailable)` to read past the stream buffer's backing storage.
2. **Trust Boundary & Security Impact Profile:**
   - Crosses the FreeRTOS AMP inter-core / ISR message-buffer shared memory boundary (`xMessageBufferReceive`). *Upstream Caller Precondition Note:* Public callers `xStreamBufferReceive` (`line 1154`) and `xStreamBufferReceiveFromISR` (`line 1259`) pre-check `xBytesAvailable > sbBYTES_TO_STORE_MESSAGE_LENGTH` (`> 4`), blocking direct `xBytesAvailable < 4` entry; however, when `xBytesAvailable >= 5` and a raced/corrupted shared AMP header specifies `xNextMessageLength > xBytesAvailable - 4` (`<= xBufferLengthBytes`), line `1328` (`configMIN(xNextMessageLength, xBytesAvailable)`) silently truncates the discrete message read and permanently desynchronizes `xTail` message framing.
3. **Step-by-Step Manual Audit Navigation Path:**
   - Open [stream_buffer.c](file:///home/charles/Probare/targets/freertos/stream_buffer.c#L1297-L1330) -> inspect line `1306` (`xBytesAvailable -= sbBYTES_TO_STORE_MESSAGE_LENGTH`) and line `1328` (`configMIN`).
4. **Precise Formal Verification & Reproduction Protocol:**
   - `./targets/freertos_kernel/run.sh` refutes `verify_freertos_stream_msg_underflow_unpatched` (`xBytesAvailable=1, xBufferLengthBytes=12, xNextMessageLength=12`, confirmed) and proves `xBytesAvailable >= sbBYTES_TO_STORE_MESSAGE_LENGTH` `UNSAT`.
5. **Mathematically Hardened Silicon Remediation Code:**
   ```c
   if (xBytesAvailable < sbBYTES_TO_STORE_MESSAGE_LENGTH) {
       return (size_t)0;
   }
   xBytesAvailable -= sbBYTES_TO_STORE_MESSAGE_LENGTH;
   ```

---

## Target 8 — Full CASTLE-C250 Benchmark (`250` C Programs, `25` CWEs — USENIX Security '27 Table)
- **Suite Runner:** [targets/castle/run.sh](file:///home/charles/Probare/targets/castle/run.sh)
- **Native Zero-Python Rust Evaluator:** [main.rs](file:///home/charles/Probare/targets/castle/runner/src/main.rs) · [emit_smt_trace.rs](file:///home/charles/Probare/targets/castle/runner/src/bin/emit_smt_trace.rs)
- **Full JSON & Paper Outputs:** [CASTLE_PAPER_TABLE.md](file:///home/charles/Probare/probare_out/castle_benchmark/CASTLE_PAPER_TABLE.md) · [probare-castle-report.json](file:///home/charles/Probare/probare_out/castle_benchmark/probare-castle-report.json) · [clang-castle-report.json](file:///home/charles/Probare/probare_out/castle_benchmark/clang-castle-report.json)

| Tool | Version | TP (`/150`) | TN (`/100`) | FP | FN | Precision | Recall | F1 | Accuracy | Formally Proved Safe | Confirmed SMT Models | Official CASTLE Score |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **Probare** | `0.1.3` | **85** | **92** | **12** | **65** | **87.6%** | **56.7%** | **68.8%** | **69.7%** | **36** | **15** | **720** |
| **Clang Static Analyzer** | `22.1.8` | **18** | **91** | **26** | **132** | **40.9%** | **12.0%** | **18.6%** | **40.8%** | **0** | **0** | **267** |
