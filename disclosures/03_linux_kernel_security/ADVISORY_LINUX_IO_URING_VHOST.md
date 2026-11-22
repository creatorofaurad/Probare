# Linux Kernel Security Advisory: `io_uring` Cloned `IO_REGBUF_F_KBUF` Page-Level Use-After-Free & `vhost`/`vringh` Bounds Violations (`Linux 7.4.0-rc3`)

- **Recipient**: Linux Kernel Security Team (`security@kernel.org`)
- **Affected Subsystems**:
  1. `io_uring` Registered Buffers (`io_uring/rsrc.c`)
  2. `drivers/vhost` (`drivers/vhost/vringh.c`, `drivers/vhost/vhost.c`)
- **Upstream Version Verified**: Linux `7.4.0-rc3`
- **Formal Verification Proof Bundle**: `targets/linux_kernel/certs/linux_unpatched_refuted.pch` (Refuted / Counterexamples Confirmed) & `targets/linux_kernel/certs/linux_patched_proved.pch` (Remediation Proved `UNSAT`)

---

## Finding 1 (`LNX-05` — CRITICAL): Page-Level Use-After-Free via `IORING_REGISTER_CLONE_BUFFERS` on `IO_REGBUF_F_KBUF` Buffers (`io_uring/rsrc.c:1162, 1261-1271, 1525-1538`)

### 1. Affected Component & Exact Location
- **File**: `io_uring/rsrc.c`
- **Functions**:
  - `io_kernel_buffer_init()` (`io_uring/rsrc.c:1145-1169`)
  - `io_buffer_unregister()` (`io_uring/rsrc.c:1241-1277`)
  - `io_clone_buffers()` (`io_uring/rsrc.c:1463-1565`)
- **CWE Classification**: `CWE-416` (Use-After-Free — Dangling Physical Page Reference across `io_ring_ctx`)

### 2. Root-Cause Analysis
In Linux `io_uring/rsrc.c`, kernel-registered request buffers (registered via `io_buffer_register_request()`, e.g. by `ublk_drv` zero-copy request handling) initialize an `io_mapped_ubuf` via `io_kernel_buffer_init()` (`rsrc.c:1162`):
```c
imu->flags = IO_REGBUF_F_KBUF;
imu->release = req-> release callback;
refcount_set(&imu->refs, 1);
```
Unlike normal user-pinned registered buffers (which hold long-term `FOLL_PIN` page references until the last `imu->refs` drops in `io_rsrc_buf_put()`), an `IO_REGBUF_F_KBUF` buffer borrows bio/request `struct page *` pointers owned by an in-flight block request and relies on `io_buffer_unregister()` (`rsrc.c:1261-1271`) to revoke access before the block request finishes:
```c
        if (refcount_dec_and_test(&imu->refs)) {
                io_ring_submit_unlock(ctx, issue_flags);
                imu->release(imu->priv);
                io_free_kbuf(imu);
                return 0;
        }
        io_ring_submit_unlock(ctx, issue_flags);
        return 0;
```
However, `io_clone_buffers()` (`IORING_REGISTER_CLONE_BUFFERS`, `io_uring/rsrc.c:1525-1538`) allows user space to clone registered buffers from `src_ctx` into a second ring `ctx` (`dst_ctx`). At line `1525`, `io_clone_buffers()` checks `IO_REGBUF_F_DMABUF`, **but completely forgets to reject `IO_REGBUF_F_KBUF`**:
```c
                        /* we don't allow IOPOLL rw with dma-buf for now */
                        if ((src_node->buf->flags & IO_REGBUF_F_DMABUF) &&
                            (ctx->flags & IORING_SETUP_IOPOLL)) {
                                io_rsrc_data_free(ctx, &data);
                                return -EOPNOTSUPP;
                        }
...
                        refcount_inc(&src_node->buf->refs);
                        dst_node->buf = src_node->buf;
```

### 3. Exploitation / UAF Sequence & Privilege Boundary (`CAP_SYS_ADMIN` -> Physical Page R/W / Kernel Lockdown Bypass)
> **Scope Note**: The in-tree caller of `io_buffer_register_bvec()` is `ublk_drv` zero-copy (`UBLK_F_SUPPORT_ZERO_COPY`, which requires `CAP_SYS_ADMIN` per `include/uapi/linux/ublk_cmd.h:226-229`). Therefore, this is reported directly to `security@kernel.org` as a **mainline Linux Kernel Page-Level Use-After-Free (`CWE-416`) / Kernel Lockdown & Physical Page R/W primitive** (not as an unprivileged `kernelCTF` LTS submission).

1. While an `IO_REGBUF_F_KBUF` buffer is active in `src_ctx->buf_table` (`imu->refs == 1`), user space invokes `io_uring_register(dst_fd, IORING_REGISTER_CLONE_BUFFERS, ...)` from `src_ctx` to `dst_ctx`.
2. `io_clone_buffers()` increments `imu->refs` from `1 -> 2` and installs `dst_node->buf = imu` into `dst_ctx->buf_table`.
3. When the in-flight kernel request completes and calls `io_buffer_unregister()` on `src_ctx`, `src_ctx`'s slot is cleared and `refcount_dec_and_test(&imu->refs)` decrements `imu->refs` from `2 -> 1` (returning `false`).
4. `io_buffer_unregister()` returns `0` (success!). The block layer completes the request and **frees the underlying physical `struct page *` pages** back to the kernel page allocator.
5. Meanwhile, `dst_ctx` still holds a live `dst_node->buf = imu` (`imu->bvec[]` pointing directly to the freed `struct page *` physical pages) and can issue arbitrary `IORING_OP_READ_FIXED` / `IORING_OP_WRITE_FIXED` operations to read and write freed kernel pages!

---

## Finding 2 (`LNX-04`): Stale Host `src` Pointer Across Disjoint IOVA Ranges in `vringh` `slow_copy()` (`drivers/vhost/vringh.c:256-290`)

### 1. Affected Component & Exact Location
- **File**: `drivers/vhost/vringh.c`
- **Function**: `slow_copy()` (lines `256-290`)
- **CWE Classification**: `CWE-125` (Out-of-Bounds Read across IOVA Range Boundary)

### 2. Root-Cause Analysis
When a 16-byte `struct vring_desc` straddles the boundary between two non-contiguous IOVA ranges (`range->end`), `vringh_getdesc_iotlb()` falls back to `slow_copy()` (`drivers/vhost/vringh.c:271-288`):
```c
        do {
                u64 addr;
                int err;

                part = len;
                addr = (u64)(unsigned long)src - range->offset;

                if (!rcheck(vrh, addr, &part, range, getrange))
                        return -EINVAL;

                err = copy(vrh, dst, src, part);
                if (err)
                        return err;

                dst += part;
                src += part;
                len -= part;
        } while (len);
```
Look closely at what happens on iteration 2 of the `do { ... } while (len)` loop when `addr` crosses into a new IOVA mapping:
1. Iteration 1 copies `part` bytes up to the end of the first range, then advances `src += part`. At this point, `(u64)(unsigned long)src - range->offset` equals the guest IOVA `addr` of the second half of the descriptor (because `range->offset` is still the **old** range's offset).
2. Iteration 2 calls `rcheck(vrh, addr, &part, range, getrange)`, which looks up the **new** range and **overwrites `range->offset`** with the new range's host-to-IOVA translation offset!
3. However, line `281` then passes the **untranslated `src` pointer** (still computed from the old range's virtual address!) directly to `copy(vrh, dst, src, part)` instead of recomputing `src = (const void *)(unsigned long)(addr + range->offset)` after `rcheck()` updates `range`!
4. As a result, the second chunk of `struct vring_desc` is read from `old_host_va + part` (out-of-bounds past the end of the first IOTLB mapping) instead of the new IOTLB mapping's host virtual address.

---

## Finding 3 (`LNX-03`): 64-Bit Unsigned Addition Overflow in `VHOST_IOTLB_INVALIDATE` (`drivers/vhost/vhost.c:1700-1712`)

### 1. Affected Component & Exact Location
- **File**: `drivers/vhost/vhost.c`
- **Function**: `vhost_process_iotlb_msg()` (lines `1700-1712`)
- **CWE Classification**: `CWE-190` (Integer Overflow / Wraparound)

### 2. Root-Cause Analysis
While `VHOST_IOTLB_UPDATE` checks `vhost_overflow(msg->iova, msg->size)`, the `VHOST_IOTLB_INVALIDATE` case at `drivers/vhost/vhost.c:1705-1712` only checks `if (!msg->size)` and then computes:
```c
vhost_iotlb_del_range(dev->iotlb, msg->iova,
                      msg->iova + msg->size - 1);
```
If `msg->iova + msg->size - 1` overflows `u64` (e.g., `iova = 0xFFFFFFFFFFFFF000`, `size = 0x2000`), `last = msg->iova + msg->size - 1` wraps around to `0x0000000000000FFF < start`, causing the interval-tree traversal in `vhost_iotlb_del_range()` to fail to evict stale IOTLB mappings (`start > last`).

---

## Finding 4 (`LNX-02`): Unmasked `nheads[i]` Addition in `vhost_add_used_n()` Dirty-Log Loop (`drivers/vhost/vhost.c:3204-3221`)

### 1. Affected Component & Exact Location
- **File**: `drivers/vhost/vhost.c`
- **Function**: `vhost_add_used_n()` (lines `3204-3221`)
- **CWE Classification**: `CWE-787` (Improper Modulo Reduction on Dirty-Log Index)

### 2. Root-Cause Analysis
In `vhost_add_used_n()`, `next = start + nheads[i]; if (next >= vq->num) next -= vq->num;` assumes `nheads[i] <= vq->num`. Using `next = (start + nheads[i]) & (vq->num - 1)` guarantees `0 <= start < vq->num` across all dirty-bitmap logging calls.

---

## Remediation Patches

See attached unified patches:
1. `0001-io_uring-rsrc-reject-IO_REGBUF_F_KBUF-in-io_clone_buffers.patch`
2. `0002-vhost-vringh-fix-slow_copy-iotlb-and-used-log-bounds.patch`

Both patches are formally verified `UNSAT` (`PROVED` safe) via `targets/linux_kernel/certs/linux_patched_proved.pch`.
