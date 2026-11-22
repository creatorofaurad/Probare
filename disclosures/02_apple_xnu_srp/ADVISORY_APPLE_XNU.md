# Apple Security Bounty Vulnerability Report: XNU Skywalk Channel Ring & Mach IPC Memory Safety Violations (`xnu-12377.1.9`)

- **Portal**: Apple Security Research Portal (`https://security.apple.com/`) / `security-research@apple.com`
- **Target Component**: XNU Kernel (`xnu-12377.1.9`) — Skywalk Networking (`bsd/skywalk/channel/channel_ring.c`) & Mach IPC (`osfmk/ipc/ipc_kmsg.c`)
- **Threat Boundary**: **User-Space Application -> XNU Kernel (`Ring 0` / EL1)** via shared memory-mapped Skywalk channel rings (`struct __user_channel_ring`, `struct __user_packet`) and Mach IPC `mach_msg2_trap()`
- **Formal Verification Proof Bundle**: `targets/xnu_skywalk/certs/xnu_unpatched_refuted.pch` (Refuted / Counterexamples Confirmed) & `targets/xnu_skywalk/certs/xnu_patched_proved.pch` (Remediation Proved `UNSAT`)

---

## Executive Summary

Using the **Probare** LLVM IR + SMT formal verification engine (`Z3` / `cvc5`), we audited XNU (`xnu-12377.1.9`) across the user-kernel shared-memory boundary in Skywalk (`bsd/skywalk/channel/channel_ring.c`) and Mach IPC (`osfmk/ipc/ipc_kmsg.c`) and formally confirmed **three directly reachable user-to-kernel vulnerabilities** (plus two defense-in-depth findings):

1. **`XNU-01` (`CWE-125` / `CWE-787`) — Missing `(_rh) >= _n` Upper-Bound Check in `_KR_RXRING_VALIDATE` Wrapped-Ring Branch (`bsd/skywalk/channel/channel_ring.c:956-973, 1015, 1040`)**:
   When a Skywalk RX ring is in a wrapped state (`ckr_ktail < ckr_khead`), `_KR_RXRING_VALIDATE` checks `NM_FAIL_ON((_rh) < (_kh) && (_rh) > (_kt), ...)` but **omits the upper-bound check `(_rh) >= _n`** (`ckr_num_slots`). A user process writing `ring->ring_head >= ckr_num_slots` in the memory-mapped `__user_channel_ring` passes validation unconditionally, storing an out-of-bounds slot index into `kring->ckr_rhead` (line `1040`) and passing it directly into `kring->ckr_prologue(ch, kring, head, ...)` (line `1027`), corrupting kernel slot descriptor array indexing (`ckr_ksds[idx]`).
2. **`XNU-02` (`CWE-367` / `CWE-476`) — Shared-Memory Double-Fetch TOCTOU on `upkt->pkt_bufs_cnt` inside `PKT_GET_NEXT_BUFLET` (`bsd/skywalk/channel/channel_ring.c:1697-1725`)**:
   In `kr_tx_packet_internalize()` (`channel_ring.c:1697`), the kernel fetches `bcnt = upkt->pkt_bufs_cnt` from the user-mapped quantum/packet memory page and validates `(bcnt == 0) || (bcnt > bmax)`. Inside the loop at line `1720`, `PKT_GET_NEXT_BUFLET(kpkt, bcnt, pkbuf, kbuf)` expands internally or compares against `upkt->pkt_bufs_cnt` / kernel buflet chain pointers; furthermore, `_PKT_INTERNALIZE(upkt, kpkt)` at line `1690` copies `upkt->pkt_bufs_cnt` into `kpkt->pkt_bufs_cnt` **before** line `1697` fetches `bcnt = upkt->pkt_bufs_cnt` a second time! If a concurrent user thread mutates `upkt->pkt_bufs_cnt` in the shared memory page between line `1690` (`_PKT_INTERNALIZE`) and line `1697` (`bcnt = upkt->pkt_bufs_cnt`), `kpkt->pkt_bufs_cnt` and the validated local `bcnt` desynchronize, resulting in an out-of-bounds buflet walk or `NULL` `kbuf` dereference (`kbuf->buf_flag` at line `1722` when `ASSERT` is compiled out in release kernels).
3. **`XNU-05` (`CWE-191` / `CWE-787`) — Inverted Unsigned Subtraction Underflows `dctx.dctx_trailer_size` in `ipc_kmsg_put_to_user()` (`osfmk/ipc/ipc_kmsg.c:4810-4813`)**:
   In `ipc_kmsg_put_to_user()`, when `usize > recv_bufs->recv_msg_size`, line `4811` executes:
   ```c
   if (usize > recv_bufs->recv_msg_size) {
       dctx.dctx_trailer_size -= recv_bufs->recv_msg_size - usize;
       usize = recv_bufs->recv_msg_size;
   }
   ```
   Because `usize > recv_bufs->recv_msg_size`, the quantity `(recv_bufs->recv_msg_size - usize)` wraps modulo $2^{32}$ to a large positive `mach_msg_size_t`, and subtracting it from `dctx.dctx_trailer_size` actually **adds** `(usize - recv_bufs->recv_msg_size)` to `dctx.dctx_trailer_size` instead of subtracting the excess bytes!

---

## Finding 1 (`XNU-01`): `_KR_RXRING_VALIDATE` Wrapped-Ring Missing Upper-Bound Check (`_rh >= _n`)

### 1. Exact Location in `xnu-12377.1.9`
- **File**: `bsd/skywalk/channel/channel_ring.c`
- **Macro / Function**: `_KR_RXRING_VALIDATE` (lines `956-973`) invoked by `kr_rxsync_prologue()` (lines `981-1052`)

### 2. Vulnerable Code
```c
#define _KR_RXRING_VALIDATE(_kring, _ring, _kh, _kt, _rh)       do {    \
        slot_idx_t _n = (_kring)->ckr_num_slots;                        \
        /* kernel sanity checks */                                      \
        NM_FAIL_ON((_kh) >= _n || (_kt) >= _n,                          \
            SKYWALK_KILL_REASON_BASIC_SANITY);                          \
        /* user sanity checks */                                        \
        if ((_kt) >= (_kh)) {                                           \
        /* want khead <= head <= ktail */                               \
                NM_FAIL_ON((_rh) < (_kh) || (_rh) > (_kt),              \
                    SKYWALK_KILL_REASON_HEAD_OOB);                      \
        } else {                                                        \
        /* we need head outside ktail..khead */                         \
                NM_FAIL_ON((_rh) < (_kh) && (_rh) > (_kt),              \
                    SKYWALK_KILL_REASON_HEAD_OOB_WRAPPED);              \
        }                                                               \
        NM_FAIL_ON((_ring)->ring_tail != (_kring)->ckr_rtail,           \
            SKYWALK_KILL_REASON_TAIL_MISMATCH);                         \
} while (0)
```
Compare this directly with `_KR_TXRING_VALIDATE` (`channel_ring.c:696-718`) in the very same file, which explicitly checks `(_rt) >= _n` in its `else` branch:
- In `_KR_RXRING_VALIDATE`, when `_kt < _kh` (the ring is wrapped around slot `0`), the valid range for user-supplied `_rh` (`ring->ring_head`) is `[0, _kt] U [_kh, _n - 1]`.
- Because the `else` branch only rejects `(_rh) < (_kh) && (_rh) > (_kt)` and **never checks `(_rh) >= _n`**, any user-supplied `ring->ring_head >= _n` (e.g., `ring_head = 256` when `ckr_num_slots = 256`, `_kh = 200`, `_kt = 50`) satisfies `_rh >= _kh` and passes `_KR_RXRING_VALIDATE` without triggering `NM_FAIL_ON`!
- Line `1027` then passes `head = 256` into `kring->ckr_prologue(ch, kring, head, ...)` and line `1040` commits `kring->ckr_rhead = head` (`>= ckr_num_slots`), breaking the fundamental Skywalk ring invariant `0 <= ckr_rhead < ckr_num_slots`.

### 3. Formal SMT Counterexample (`Z3` / `cvc5`)
- `ckr_num_slots (_n) = 64`
- `ckr_khead (_kh) = 48`, `ckr_ktail (_kt) = 16` (`_kt < _kh`, wrapped ring state)
- User-mapped `ring->ring_head (_rh) = 64` (or `0xFFFF`)
- `_KR_RXRING_VALIDATE` evaluates `(64 < 48 && 64 > 16) == false` -> validation succeeds -> `kring->ckr_rhead = 64` (**Out-of-Bounds slot index committed**).

---

## Finding 2 (`XNU-02`): Shared-Memory Double-Fetch TOCTOU on `upkt->pkt_bufs_cnt` in `kr_tx_packet_internalize()`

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
1. At line `1690`, `_PKT_INTERNALIZE(upkt, kpkt)` reads `upkt->pkt_bufs_cnt` (and `upkt->pkt_bufs_max`) from the user-mapped packet memory page into `kpkt->pkt_com`.
2. At line `1697` and `1701`, the kernel performs a **second fetch** directly from user-writable shared memory (`bcnt = upkt->pkt_bufs_cnt` and `upkt->pkt_bufs_max != bmax`) instead of reading from the internalized kernel copy `kpkt->pkt_bufs_cnt` / `kpkt->pkt_bufs_max` (and then overwriting `kpkt->pkt_bufs_cnt = bcnt`).
3. If a second user thread concurrently mutates `upkt->pkt_bufs_cnt` in shared memory between line `1690` and line `1697`, `kpkt->pkt_bufs_cnt` can hold an unvalidated value (`0` or `> bmax`) while `bcnt` passes the check at line `1700` (or vice versa), causing `PKT_GET_NEXT_BUFLET` and downstream packet consumers that read `kpkt->pkt_bufs_cnt` to walk beyond the allocated buflet chain (`kbuf == NULL` dereference at `kbuf->buf_flag`, line `1722`).

---

## Finding 3 (`XNU-05`): Inverted Unsigned Subtraction in `ipc_kmsg_put_to_user()`

### 1. Exact Location in `xnu-12377.1.9`
- **File**: `osfmk/ipc/ipc_kmsg.c`
- **Function**: `ipc_kmsg_put_to_user()` (lines `4810-4813`)

### 2. Vulnerable Code
```c
        if (usize > recv_bufs->recv_msg_size) {
                dctx.dctx_trailer_size -= recv_bufs->recv_msg_size - usize;
                usize = recv_bufs->recv_msg_size;
        }
```
When `usize > recv_bufs->recv_msg_size`, the author intended to shrink `dctx.dctx_trailer_size` by the excess `(usize - recv_bufs->recv_msg_size)`. Because the operands of the subtraction are reversed (`recv_bufs->recv_msg_size - usize`), subtracting a negative (wrapped unsigned) delta **increases** `dctx.dctx_trailer_size` by `(usize - recv_bufs->recv_msg_size)` instead of decreasing it, corrupting the trailer copyout length passed to `ipc_kmsg_Copyout_dest()`.

---

## Additional Defense-in-Depth Findings Included in Patch
- **`XNU-03` (`osfmk/ipc/ipc_kmsg.c:5033`)**: In `ipc_kmsg_sign_descriptors()`, `int idx = 0` is declared at line `4987` for `array[idx++]`, but line `5033` writes `array[i].type = desc_type` using loop index `i` (which ranges up to `dsc_count`, whereas `array` is allocated for `total_ool_Ports_count` elements).
- **`XNU-04` (`bsd/skywalk/nexus/netif/nx_netif.c:2182`)**: Ensure `pkt_copy_multi_buflet()` validates target buflet `dbdoff + len <= dlim` before `bcopy()`.

---

## Remediation Patch

See attached unified patch `0001-xnu-skywalk-mach-ipc-bounds-and-toctou-fixes.patch`, formally verified `UNSAT` (`PROVED` safe across all invariants) via `targets/xnu_skywalk/certs/xnu_patched_proved.pch`.
