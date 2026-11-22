# Apple Security Bounty Vulnerability Report: XNU Skywalk `kr_rxprologue` Kernel Heap Overflow & ARM64e PAC `ipc_kmsg_sign_descriptors` OOB R/W (`xnu-12377.1.9`)

- **Portal**: Apple Security Research Portal (`https://security.apple.com/`) / `security-research@apple.com`
- **Target Component**: XNU Kernel (`xnu-12377.1.9`) — Skywalk Networking (`bsd/skywalk/channel/channel_ring.c`) & Mach IPC ARM64e PAC (`osfmk/ipc/ipc_kmsg.c`)
- **Threat Boundary**:
  1. **User-Space Process -> XNU Kernel (`Ring 0` / EL1)** via shared memory-mapped Skywalk channel rings (`struct __user_channel_ring`, `struct __user_packet`)
  2. **DriverKit / Kernel Extension Mach IPC Endpoint (`MACH64_POLICY_KERNEL_EXTENSION`) -> ARM64e PAC Kernel Heap**
- **Formal Verification Proof Bundle**: `targets/xnu_skywalk/certs/xnu_unpatched_refuted.pch` (Refuted / Counterexamples Confirmed) & `targets/xnu_skywalk/certs/xnu_patched_proved.pch` (Remediation Proved `UNSAT`)

---

## Executive Summary

Using the **Probare** LLVM IR + SMT formal verification engine (`Z3` / `cvc5`), we audited XNU (`xnu-12377.1.9`) across Skywalk (`bsd/skywalk/channel/channel_ring.c`) and Mach IPC (`osfmk/ipc/ipc_kmsg.c`) and confirmed **three high-impact kernel memory safety violations** (note: `XNU-05` in `ipc_kmsg_put_to_user()` line `4811` is dead stores on `dctx_trailer_size` and has been excluded so only live exploitable kernel primitives are reported):

1. **`XNU-01` (`CWE-787` / `CWE-835`) — Unbounded Kernel Heap Overflow on `kring->ckr_scratch[nfree++]` in `kr_rxprologue()` via Wrapped-Ring `_KR_RXRING_VALIDATE` Missing `(_rh) >= _n` (`bsd/skywalk/channel/channel_ring.c:956-973, 1027, 772-805`)**:
   - When a Skywalk RX ring is in a wrapped state (`ckr_ktail < ckr_khead`), `_KR_RXRING_VALIDATE` (`channel_ring.c:966-970`) checks `NM_FAIL_ON((_rh) < (_kh) && (_rh) > (_kt), ...)` but **omits the upper-bound check `(_rh) >= _n`** (`ckr_num_slots`).
   - Crucially, **before** the caller `channel_sync()` (`bsd/skywalk/channel/channel.c:1360`) can check the return value `if (kr_rxsync_prologue(ch, kring, p) >= kring->ckr_num_slots)`, `kr_rxsync_prologue()` immediately invokes `kring->ckr_prologue(ch, kring, head, ...)` at line `1027` -> **`kr_rxprologue()`** (`channel_ring.c:772-805`)!
   - Inside `kr_rxprologue()` (lines `786-800`):
     ```c
     while (slot_idx != head) {
             struct __kern_slot_desc *ksd = KR_KSD(kring, slot_idx);
             struct __kern_quantum *kqum = ksd->sd_qum;
             ...
             (void) KR_SLOT_DETACH_METADATA(kring, ksd);
             ASSERT(nfree < kring->ckr_num_slots);
             kring->ckr_scratch[nfree++] = (uint64_t)kqum;

             slot_idx = SLOT_NEXT(slot_idx, kring->ckr_lim);
     }
     ```
     Because `SLOT_NEXT(slot_idx, kring->ckr_lim)` wraps `slot_idx` modulo `ckr_num_slots` (`0 .. ckr_num_slots - 1`) while `head >= ckr_num_slots`, **`slot_idx != head` is ALWAYS true!** In Release kernels (where `ASSERT(nfree < kring->ckr_num_slots)` compiles out), `kring->ckr_scratch[nfree++] = (uint64_t)kqum` writes `uint64_t` values sequentially past the end of the `kring->ckr_scratch` kernel heap buffer indefinitely!
2. **`XNU-03` (`CWE-125` / `CWE-787`) — ARM64e PAC Kernel Heap Out-of-Bounds Read/Write in `ipc_kmsg_sign_descriptors()` and `ipc_kmsg_strip_descriptors()` (`osfmk/ipc/ipc_kmsg.c:596-598, 673-675`)**:
   - Under `#if __has_feature(ptrauth_calls)` (all Apple Silicon ARM64e devices), both `ipc_kmsg_sign_descriptors()` (`lines 591-601`) and `ipc_kmsg_strip_descriptors()` (`lines 668-678`) iterate over an OOL port array `for (mach_msg_size_t j = 0; j < dsc->count; j++)` but index `array[i].port = ports[i]` and `ports[i] = array[i].port` using the **outer descriptor index `i`** (`0 .. dsc_count - 1`) instead of the inner port index `j` (`0 .. dsc->count - 1`)!
   - Whenever a complex Mach message sent to or from a `MACH64_POLICY_KERNEL_EXTENSION` endpoint contains `dsc_count > dsc->count` (e.g., 10 descriptors where descriptor `i = 9` is a `MACH_MSG_OOL_PORTS_DESCRIPTOR` with `dsc->count = 1`), `array[i].port = ports[i]` reads and writes `8 * 9 = 72` bytes out-of-bounds past the 1-element `dsc->kext_address` (`kalloc_type`) port array on the ARM64e kernel heap!
3. **`XNU-02` (`CWE-367` / `CWE-476`) — Shared-Memory Double-Fetch TOCTOU on `upkt->pkt_bufs_cnt` in `kr_tx_packet_internalize()` (`bsd/skywalk/channel/channel_ring.c:1690-1725`)**:
   - At line `1690`, `_PKT_INTERNALIZE(upkt, kpkt)` copies `upkt->pkt_bufs_cnt` from user-shared packet memory into `kpkt->pkt_bufs_cnt`.
   - At line `1697`, `bcnt = upkt->pkt_bufs_cnt` fetches `pkt_bufs_cnt` a **second time** from user-writable shared memory instead of reading `kpkt->pkt_bufs_cnt`. If a concurrent user thread mutates `upkt->pkt_bufs_cnt` between line `1690` and line `1697`, `kpkt->pkt_bufs_cnt` holds an unvalidated value while `bcnt` passes the bounds check (or vice versa), desynchronizing `PKT_GET_NEXT_BUFLET(kpkt, bcnt, pkbuf, kbuf)` and dereferencing `kbuf == NULL` at `kbuf->buf_flag` (`line 1722`).

---

## Finding 1 (`XNU-01`): Unbounded Kernel Heap Overflow on `kring->ckr_scratch[nfree++]` in `kr_rxprologue()`

### 1. Exact Location in `xnu-12377.1.9`
- **File**: `bsd/skywalk/channel/channel_ring.c`
- **Functions**:
  - `_KR_RXRING_VALIDATE` (lines `956-973`)
  - `kr_rxsync_prologue()` (lines `981-1052`)
  - `kr_rxprologue()` (lines `772-805`)

### 2. Step-by-Step Execution Path to Kernel Heap Overflow
1. **Wrapped RX Ring State**: The RX ring is in a wrapped configuration where `ckr_ktail < ckr_khead` (for example, `ckr_num_slots = 64`, `ckr_khead = 48`, `ckr_ktail = 16`).
2. **Missing Upper-Bound Check in `_KR_RXRING_VALIDATE` (`channel_ring.c:966-970`)**:
   ```c
        if ((_kt) >= (_kh)) {                                           \
        /* want khead <= head <= ktail */                               \
                NM_FAIL_ON((_rh) < (_kh) || (_rh) > (_kt),              \
                    SKYWALK_KILL_REASON_HEAD_OOB);                      \
        } else {                                                        \
        /* we need head outside ktail..khead */                         \
                NM_FAIL_ON((_rh) < (_kh) && (_rh) > (_kt),              \
                    SKYWALK_KILL_REASON_HEAD_OOB_WRAPPED);              \
        }                                                               \
   ```
   (Compare with `_KR_TXRING_VALIDATE` at `channel_ring.c:710`, which explicitly checks `(_rt) >= _n` in its `else` branch!)
   When user space sets `ring->ring_head = 64` (or any value `>= ckr_num_slots` in the `mmap`'d `__user_channel_ring`) and calls `channel_sync(fd, CHANNEL_SYNC_RX, ...)`, `_KR_RXRING_VALIDATE` evaluates `(64 < 48 && 64 > 16) == false` and **passes validation**!
3. **Immediate Callback Before Caller Return-Check (`channel_ring.c:1027` -> `786-800`)**:
   Although `channel_sync()` (`bsd/skywalk/channel/channel.c:1360`) checks `if (kr_rxsync_prologue(ch, kring, p) >= kring->ckr_num_slots)`, that check happens **after** `kr_rxsync_prologue()` returns! Inside `kr_rxsync_prologue()`, line `1027` immediately invokes `kring->ckr_prologue(ch, kring, head, &byte_count, &err_reason, p)`:
   - For standard netif/flowswitch rings (`kr_rxprologue`, `channel_ring.c:786-800`):
     ```c
     while (slot_idx != head) {
             struct __kern_slot_desc *ksd = KR_KSD(kring, slot_idx);
             struct __kern_quantum *kqum = ksd->sd_qum;

             ASSERT(KSD_VALID_METADATA(ksd));
             /* # of new bytes transferred */
             *byte_count += kqum->qum_len;

             /* detach and free the packet */
             (void) KR_SLOT_DETACH_METADATA(kring, ksd);
             ASSERT(nfree < kring->ckr_num_slots);
             kring->ckr_scratch[nfree++] = (uint64_t)kqum;

             slot_idx = SLOT_NEXT(slot_idx, kring->ckr_lim);
     }
     ```
   - `slot_idx` steps `0, 1, ..., ckr_num_slots - 1, 0, 1, ...` via `SLOT_NEXT(slot_idx, kring->ckr_lim)` (`ckr_lim = ckr_num_slots - 1`).
   - Because `head >= ckr_num_slots`, **`slot_idx != head` never terminates!**
   - After the first `ckr_num_slots` iterations, `nfree` exceeds `ckr_num_slots` (where `kring->ckr_scratch` was allocated with `ckr_num_slots` elements) and **`kring->ckr_scratch[nfree++]` overflows linearly across the XNU kernel heap**!

---

## Finding 2 (`XNU-03`): ARM64e PAC Kernel Heap Out-of-Bounds R/W in `ipc_kmsg_sign_descriptors()` and `ipc_kmsg_strip_descriptors()`

### 1. Exact Location in `xnu-12377.1.9`
- **File**: `osfmk/ipc/ipc_kmsg.c`
- **Functions**:
  - `ipc_kmsg_sign_descriptors()` (lines `575-613`)
  - `ipc_kmsg_strip_descriptors()` (lines `651-688`)

### 2. Vulnerable Code (`osfmk/ipc/ipc_kmsg.c:591-601` & `668-678`)
```c
                case MACH_MSG_OOL_PORTS_DESCRIPTOR: {
                        mach_msg_ool_ports_descriptor_t *dsc = &kdesc->kdesc_port_array;
                        ipc_port_t          *ports = dsc->kext_address;
                        mach_port_array_t    array = dsc->kext_address;

                        for (mach_msg_size_t j = 0; j < dsc->count; j++) {
                                array[i].port = ports[i];
                        }
                        dsc->address = array;
                        break;
                }
```
and in `ipc_kmsg_strip_descriptors()` (`lines 668-678`):
```c
                case MACH_MSG_OOL_PORTS_DESCRIPTOR: {
                        mach_msg_ool_ports_descriptor_t *dsc = &dst_dsc->kdesc_port_array;
                        ipc_port_t          *ports = dsc->address;
                        mach_port_array_t    array = dsc->address;

                        for (mach_msg_size_t j = 0; j < dsc->count; j++) {
                                ports[i] = array[i].port;
                        }
                        dsc->kext_address = array;
                        break;
                }
```
1. Look at the loop variable vs. the array index: the inner loop iterates `for (mach_msg_size_t j = 0; j < dsc->count; j++)`, where `dsc->count` is the number of ports allocated in the `dsc->kext_address` buffer.
2. However, the body accesses `array[i].port = ports[i]` (and `ports[i] = array[i].port`) using the **outer descriptor index `i`** (`0 <= i < dsc_count`) instead of `j`!
3. When a Mach message contains `dsc_count` descriptors (say `dsc_count = 32`) and descriptor `i = 31` is a `MACH_MSG_OOL_PORTS_DESCRIPTOR` with `dsc->count = 1` (allocated in a 1-port `8`-byte buffer), `array[31].port = ports[31]` reads a raw pointer from offset `+248` bytes past `ports`, signs or strips its ARM64e PAC signature (`mach_port_array_t` has `ptrauth` qualifier on `.port`), and writes the PAC-signed/stripped pointer back to offset `+248` bytes on the kernel heap!
4. Furthermore, for `j = 1 .. dsc->count - 1` when `i == 0`, ports `1 .. dsc->count - 1` are never PAC-signed or stripped at all (only `array[0]` is overwritten `dsc->count` times), causing a PAC authentication fault in the kernel when any OOL port at index `j >= 1` is consumed!

---

## Finding 3 (`XNU-02`): Shared-Memory Double-Fetch TOCTOU on `upkt->pkt_bufs_cnt` in `kr_tx_packet_internalize()`

### 1. Exact Location in `xnu-12377.1.9`
- **File**: `bsd/skywalk/channel/channel_ring.c`
- **Function**: `kr_tx_packet_internalize()` (lines `1690-1735`)

### 2. Vulnerable Code
```c
        _PKT_INTERNALIZE(upkt, kpkt);

        if (__probable(ch != NULL)) {
                _UUID_COPY(kpkt->pkt_flowsrc_id,
                    ch->ch_info->cinfo_ch_id);
        }

        bcnt = upkt->pkt_bufs_cnt;
        bmax = kpkt->pkt_bufs_max;
        ASSERT(bmax == maxfrags);
        if (__improbable((bcnt == 0) || (bcnt > bmax) ||
            (upkt->pkt_bufs_max != bmax))) {
```
`_PKT_INTERNALIZE(upkt, kpkt)` at line `1690` copies `upkt->pkt_bufs_cnt` from user-mapped shared memory into `kpkt->pkt_bufs_cnt`, and line `1697` performs a **second fetch** (`bcnt = upkt->pkt_bufs_cnt`) from user-writable shared memory instead of reading `kpkt->pkt_bufs_cnt`.

---

## Remediation Patch

See attached unified patch `0001-xnu-skywalk-mach-ipc-bounds-and-toctou-fixes.patch`, formally verified `UNSAT` (`PROVED` safe across all invariants) via `targets/xnu_skywalk/certs/xnu_patched_proved.pch`.
