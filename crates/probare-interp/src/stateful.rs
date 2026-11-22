//! Concrete reference evaluators for stateful safety predicates (temporal refcounts,
//! context-bounded concurrency schedules, and bounded heap allocator transitions).
//!
//! Part of the trusted reference interpreter (`probare-interp`), providing an
//! executable ground-truth oracle with zero external dependencies.

use std::collections::HashMap;

use probare_core::RuntimeError;

/// Concrete temporal state of a single tracked memory object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectLifecycle {
    /// Current 32-bit reference count.
    pub refcount: u32,
    /// Whether the object has been deallocated.
    pub freed: bool,
}

/// Executable reference table tracking per-object liveness and reference counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConcreteRefcountTable {
    objects: HashMap<u64, ObjectLifecycle>,
}

impl ConcreteRefcountTable {
    /// Creates an empty concrete refcount table.
    pub fn new() -> Self {
        Self {
            objects: HashMap::new(),
        }
    }

    /// Registers a freshly allocated or initialized object (`refcount = initial_rc`, `freed = false`).
    pub fn init_object(&mut self, obj_id: u64, initial_rc: u32) {
        self.objects.insert(
            obj_id,
            ObjectLifecycle {
                refcount: initial_rc,
                freed: initial_rc == 0,
            },
        );
    }

    /// Queries the current concrete lifecycle state of `obj_id`.
    pub fn state(&self, obj_id: u64) -> Option<ObjectLifecycle> {
        self.objects.get(&obj_id).copied()
    }

    /// Validates a pointer dereference (`load` / `store`) on `obj_id`.
    /// Returns `Err(RuntimeError::UseAfterFree)` if freed or `refcount == 0`.
    pub fn check_deref(&self, obj_id: u64) -> Result<(), RuntimeError> {
        let Some(st) = self.objects.get(&obj_id) else {
            return Ok(());
        };
        if st.freed || st.refcount == 0 {
            return Err(RuntimeError::UseAfterFree);
        }
        Ok(())
    }

    /// Increments `obj_id`'s reference count (`kref_get` / `refcount_inc`).
    /// Rejects resurrection of dead (`freed` or `refcount == 0`) objects with `UseAfterFree`,
    /// and rejects `u32::MAX` wrap with `Overflow`.
    pub fn inc(&mut self, obj_id: u64) -> Result<u32, RuntimeError> {
        let st = self
            .objects
            .get_mut(&obj_id)
            .ok_or(RuntimeError::Internal("unknown refcount object"))?;
        if st.freed || st.refcount == 0 {
            return Err(RuntimeError::UseAfterFree);
        }
        let next = st.refcount.checked_add(1).ok_or(RuntimeError::Overflow)?;
        st.refcount = next;
        Ok(next)
    }

    /// Decrements `obj_id`'s reference count (`kref_put` / `refcount_dec`).
    /// Returns `Err(RuntimeError::RefcountUnderflow)` if `freed` or `refcount == 0`.
    /// When `auto_free` is `true` and the count reaches `0`, marks `freed = true`.
    pub fn dec(&mut self, obj_id: u64, auto_free: bool) -> Result<u32, RuntimeError> {
        let st = self
            .objects
            .get_mut(&obj_id)
            .ok_or(RuntimeError::Internal("unknown refcount object"))?;
        if st.freed || st.refcount == 0 {
            return Err(RuntimeError::RefcountUnderflow);
        }
        st.refcount -= 1;
        if auto_free && st.refcount == 0 {
            st.freed = true;
        }
        Ok(st.refcount)
    }

    /// Explicitly frees `obj_id` (`kfree` / `free` / `kmem_cache_free` / `zfree`).
    /// Returns `Err(RuntimeError::UseAfterFree)` on double-free (`st.freed == true`).
    pub fn explicit_free(&mut self, obj_id: u64) -> Result<(), RuntimeError> {
        let st = self
            .objects
            .get_mut(&obj_id)
            .ok_or(RuntimeError::Internal("unknown refcount object"))?;
        if st.freed {
            return Err(RuntimeError::UseAfterFree);
        }
        st.freed = true;
        st.refcount = 0;
        Ok(())
    }
}

/// Concrete memory access recorded during a multi-thread schedule replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcreteThreadAccess {
    /// Logical thread identifier (`1`, `2`, ...).
    pub thread_id: u32,
    /// Concrete 64-bit byte address.
    pub addr: u64,
    /// Concrete byte width of the access.
    pub size: u64,
    /// `true` for a store/RMW write, `false` for a read.
    pub is_write: bool,
    /// `true` when performed via an atomic instruction or primitive.
    pub is_atomic: bool,
    /// Sorted identifiers of locks held by `thread_id` at this access.
    pub held_locks: Vec<u64>,
    /// Causal happens-before epoch (`e1` and `e2` are unordered when `hb_ordered(e1, e2)` is false).
    pub unordered_with_other: bool,
}

/// Concrete oracle checking whether an interleaved multi-thread access trace is race-free.
/// Returns `Err(RuntimeError::DataRace)` if any pair of unordered accesses from distinct
/// threads overlaps in byte address, has at least one write, is not dual-atomic, and shares no lock.
pub fn eval_interleaving_race_free(trace: &[ConcreteThreadAccess]) -> Result<(), RuntimeError> {
    for (i, e1) in trace.iter().enumerate() {
        for e2 in &trace[i + 1..] {
            if e1.thread_id == e2.thread_id {
                continue;
            }
            if !e1.unordered_with_other || !e2.unordered_with_other {
                continue;
            }
            if !e1.is_write && !e2.is_write {
                continue;
            }
            if e1.is_atomic && e2.is_atomic {
                continue;
            }
            let end1 = e1.addr.saturating_add(e1.size.max(1));
            let end2 = e2.addr.saturating_add(e2.size.max(1));
            let overlaps = e1.addr < end2 && e2.addr < end1;
            if !overlaps {
                continue;
            }
            let shares_lock = e1.held_locks.iter().any(|l| e2.held_locks.contains(l));
            if !shares_lock {
                return Err(RuntimeError::DataRace);
            }
        }
    }
    Ok(())
}

/// Concrete state of a single chunk in [`ConcreteAllocator`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcreteChunk {
    /// Logical object identifier.
    pub obj_id: u64,
    /// Concrete 64-bit start address in the arena.
    pub addr: u64,
    /// Aligned byte span (at least `16` bytes so `(fd, bk)` fit when free).
    pub size: u64,
    /// Forward freelist pointer (`fd`).
    pub next_free: u64,
    /// Backward freelist pointer (`bk`).
    pub prev_free: u64,
    /// Whether this chunk currently resides on the freelist.
    pub is_free: bool,
}

/// Concrete reference allocator oracle for bounded Heap Feng Shui verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcreteAllocator {
    chunks: Vec<ConcreteChunk>,
    top_addr: u64,
    heap_start: u64,
    heap_end: u64,
    freelist_head: u64,
    next_obj_id: u64,
}

impl ConcreteAllocator {
    /// Creates a bounded concrete allocator spanning `[heap_base, heap_base + arena_size)`.
    pub fn new(heap_base: u64, arena_size: u64) -> Self {
        Self {
            chunks: Vec::new(),
            top_addr: heap_base,
            heap_start: heap_base,
            heap_end: heap_base.saturating_add(arena_size),
            freelist_head: 0,
            next_obj_id: 1,
        }
    }

    /// Allocates an aligned chunk of `payload_size` bytes, reusing a fitting free chunk
    /// when available or bumping `top_addr`. Returns `(obj_id, addr)`.
    pub fn malloc(&mut self, payload_size: u64) -> Result<(u64, u64), RuntimeError> {
        let clamped = payload_size.max(16);
        let span = (clamped.saturating_add(7)) & !7;
        let obj_id = self.next_obj_id;
        self.next_obj_id += 1;

        if let Some(pos) = self
            .chunks
            .iter()
            .rposition(|c| c.is_free && c.size >= span)
        {
            let addr = self.chunks[pos].addr;
            let next_head = self.chunks[pos].next_free;
            self.chunks[pos].is_free = false;
            self.freelist_head = next_head;
            self.chunks.push(ConcreteChunk {
                obj_id,
                addr,
                size: span,
                next_free: 0,
                prev_free: 0,
                is_free: false,
            });
            return Ok((obj_id, addr));
        }

        let next_top = self
            .top_addr
            .checked_add(span)
            .ok_or(RuntimeError::Overflow)?;
        if next_top > self.heap_end {
            return Err(RuntimeError::OutOfBounds);
        }
        let addr = self.top_addr;
        self.top_addr = next_top;
        self.chunks.push(ConcreteChunk {
            obj_id,
            addr,
            size: span,
            next_free: 0,
            prev_free: 0,
            is_free: false,
        });
        Ok((obj_id, addr))
    }

    /// Frees the active chunk starting at `addr`, pushing it onto the freelist.
    /// Returns `Err(RuntimeError::UseAfterFree)` on double-free and
    /// `Err(RuntimeError::HeapCorruption)` on unaligned/non-chunk pointer free.
    pub fn free(&mut self, addr: u64) -> Result<(), RuntimeError> {
        let Some(pos) = self.chunks.iter().rposition(|c| c.addr == addr) else {
            return Err(RuntimeError::HeapCorruption);
        };
        if self.chunks[pos].is_free {
            return Err(RuntimeError::UseAfterFree);
        }
        self.chunks[pos].is_free = true;
        self.chunks[pos].next_free = self.freelist_head;
        self.chunks[pos].prev_free = 0;
        self.freelist_head = addr;
        Ok(())
    }

    /// Validates a concrete write `[write_addr, write_addr + write_size)` against all
    /// active freelist chunk headers (`[c.addr, c.addr + 16)`).
    pub fn check_write(&self, write_addr: u64, write_size: u64) -> Result<(), RuntimeError> {
        let write_end = write_addr.saturating_add(write_size.max(1));
        for c in &self.chunks {
            if !c.is_free {
                continue;
            }
            let meta_end = c.addr.saturating_add(16);
            if write_addr < meta_end && c.addr < write_end {
                return Err(RuntimeError::HeapCorruption);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_concrete_refcount_lifecycle_and_uaf() {
        let mut tbl = ConcreteRefcountTable::new();
        tbl.init_object(7, 1);
        assert_eq!(tbl.check_deref(7), Ok(()));
        assert_eq!(tbl.inc(7), Ok(2));
        assert_eq!(tbl.dec(7, true), Ok(1));
        assert_eq!(tbl.check_deref(7), Ok(()));
        assert_eq!(tbl.dec(7, true), Ok(0));
        assert_eq!(tbl.check_deref(7), Err(RuntimeError::UseAfterFree));
        assert_eq!(tbl.dec(7, true), Err(RuntimeError::RefcountUnderflow));
    }

    #[test]
    fn test_concrete_dec_and_test_then_explicit_free() {
        let mut tbl = ConcreteRefcountTable::new();
        tbl.init_object(3, 1);
        assert_eq!(tbl.dec(3, false), Ok(0));
        assert_eq!(tbl.explicit_free(3), Ok(()));
        assert_eq!(tbl.explicit_free(3), Err(RuntimeError::UseAfterFree));
        assert_eq!(tbl.check_deref(3), Err(RuntimeError::UseAfterFree));
    }

    #[test]
    fn test_concrete_interleaving_race_detection() {
        let a1 = ConcreteThreadAccess {
            thread_id: 1,
            addr: 0x2000,
            size: 4,
            is_write: true,
            is_atomic: false,
            held_locks: Vec::new(),
            unordered_with_other: true,
        };
        let a2 = ConcreteThreadAccess {
            thread_id: 2,
            addr: 0x2000,
            size: 4,
            is_write: false,
            is_atomic: false,
            held_locks: Vec::new(),
            unordered_with_other: true,
        };
        assert_eq!(
            eval_interleaving_race_free(&[a1.clone(), a2.clone()]),
            Err(RuntimeError::DataRace)
        );

        // Protected by common mutex #1 -> race-free
        let mut l1 = a1;
        l1.held_locks = vec![1];
        let mut l2 = a2;
        l2.held_locks = vec![1];
        assert_eq!(eval_interleaving_race_free(&[l1, l2]), Ok(()));
    }

    #[test]
    fn test_concrete_allocator_feng_shui_corruption_and_reuse() {
        let mut alloc = ConcreteAllocator::new(0x4000_0000, 0x10_000);
        let (_id_a, addr_a) = match alloc.malloc(32) {
            Ok(v) => v,
            Err(e) => panic!("unexpected malloc error: {e}"),
        };
        let (_id_b, addr_b) = match alloc.malloc(32) {
            Ok(v) => v,
            Err(e) => panic!("unexpected malloc error: {e}"),
        };
        assert_eq!(addr_a, 0x4000_0000);
        assert_eq!(addr_b, 0x4000_0020);
        assert_eq!(alloc.free(addr_b), Ok(()));

        // Safe write inside A
        assert_eq!(alloc.check_write(addr_a + 24, 8), Ok(()));
        // OOB write hitting B's fd pointer at addr_b
        assert_eq!(
            alloc.check_write(addr_a + 32, 8),
            Err(RuntimeError::HeapCorruption)
        );
        // OOB write hitting B's bk pointer at addr_b + 8
        assert_eq!(
            alloc.check_write(addr_a + 40, 8),
            Err(RuntimeError::HeapCorruption)
        );

        // Re-allocating 32B pops B off freelist -> no longer free metadata
        let (_id_c, addr_c) = match alloc.malloc(32) {
            Ok(v) => v,
            Err(e) => panic!("unexpected malloc error: {e}"),
        };
        assert_eq!(addr_c, addr_b);
        assert_eq!(alloc.check_write(addr_c, 8), Ok(()));
    }
}
