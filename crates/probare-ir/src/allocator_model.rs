//! Bounded heap and slab allocator state machine (`AllocatorState`, `Chunk`) for
//! detecting freelist/chunk metadata corruption (Heap Feng Shui).
//!
//! Models ptmalloc / Linux SLUB / Zephyr `k_heap` chunk transitions over a bounded
//! linear arena (`K_alloc` chunks). Each `malloc` either pops a fitting free chunk
//! from `free_list` (`is_free == 1 && size >= req`) or carves from `top_addr`.
//! Each `free` transitions the target chunk's `is_free` flag to `1` and links its
//! `fd`/`bk` pointers (`[addr, addr + 16)`). Any write overlapping an active free
//! chunk's `[addr, addr + 16)` metadata window refutes [`safe_heap_corruption`].

use probare_core::mutant;

use crate::formula::Formula;
use crate::predicates::SafetyPredicate;
use crate::term::Term;

/// Default maximum number of tracked allocator transitions (`K_alloc`).
pub const DEFAULT_K_ALLOC: usize = 8;

/// Canonical base virtual address of the modeled heap/slab arena.
pub const DEFAULT_HEAP_BASE: u64 = 0x4000_0000;

/// Canonical byte capacity of the modeled bounded arena (`1 MiB`).
pub const DEFAULT_ARENA_SIZE: u32 = 0x0010_0000;

/// Byte width of a free chunk's `fd` + `bk` freelist pointer metadata (`16` bytes on 64-bit).
pub const FREE_CHUNK_METADATA_BYTES: u64 = 16;

/// Minimum chunk span in bytes so every freed chunk can hold `(fd, bk)` pointers.
pub const MIN_CHUNK_SPAN_BYTES: u64 = 16;

/// Symbolic state of a single heap/slab chunk tracked in [`AllocatorState`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chunk {
    /// Logical object ID associated with this chunk (`u64`).
    pub obj_id: u64,
    /// 64-bit linear start address of the chunk (`BV64`).
    pub addr: Term,
    /// 32-bit aligned byte span of the chunk (`BV32`).
    pub size: Term,
    /// 64-bit forward freelist pointer (`fd` at `addr + 0`, `BV64`).
    pub next_free: Term,
    /// 64-bit backward freelist pointer (`bk` at `addr + 8`, `BV64`).
    pub prev_free: Term,
    /// 1-bit freelist membership flag (`BV1`: `1` = free on freelist, `0` = allocated).
    pub is_free: Term,
}

/// Bounded symbolic allocator transition system (`free_list` + `top` wilderness + arena bounds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocatorState {
    /// Tracked chunks in allocation order (bounded by `K_alloc`).
    pub free_list: Vec<Chunk>,
    /// Current 64-bit wilderness (`brk` / slab bump) pointer (`BV64`).
    pub top_addr: Term,
    /// Remaining 32-bit byte capacity of the top wilderness chunk (`BV32`).
    pub top_size: Term,
    /// Arena start address (`BV64`).
    pub heap_start: Term,
    /// Arena end address (`BV64`).
    pub heap_end: Term,
    /// Current head of the freelist (`BV64`, `0` when empty).
    pub freelist_head: Term,
}

/// Aligns a 64-bit byte size term up to an 8-byte boundary and clamps to `>= 16`.
pub fn align_chunk_size_64(raw_size: &Term) -> Term {
    if let Term::BitVecLit(v, 64) = raw_size {
        let clamped = (*v).max(MIN_CHUNK_SPAN_BYTES as u128);
        let aligned = (clamped + 7) & !7;
        return Term::bv_lit(aligned, 64);
    }
    let min_term = Term::bv_lit(MIN_CHUNK_SPAN_BYTES as u128, 64);
    let clamped = Term::Ite(
        Box::new(Formula::BvULt(
            Box::new(raw_size.clone()),
            Box::new(min_term.clone()),
        )),
        Box::new(min_term),
        Box::new(raw_size.clone()),
    );
    let plus7 = Term::BVAdd(Box::new(clamped), Box::new(Term::bv_lit(7, 64)));
    Term::BVAnd(
        Box::new(plus7),
        Box::new(Term::bv_lit(0xffff_ffff_ffff_fff8, 64)),
    )
}

/// Computes the quantifier-free safety formula asserting that a write to
/// `[write_addr, write_addr + write_size)` does NOT corrupt free chunk metadata
/// `[chunk_addr, chunk_addr + 16)` (`fd` at `+0..+8`, `bk` at `+8..+16`) when `is_free == 1`.
pub fn safe_heap_corruption(
    write_addr: Term,
    write_size: Term,
    chunk_addr: Term,
    is_free: Term,
) -> Formula {
    if mutant!("M130", true, false) {
        return Formula::True;
    }
    let meta_bytes: u128 = if mutant!("M131", true, false) {
        8
    } else {
        FREE_CHUNK_METADATA_BYTES as u128
    };
    let write_end = Term::BVAdd(Box::new(write_addr.clone()), Box::new(write_size));
    let meta_end = Term::BVAdd(
        Box::new(chunk_addr.clone()),
        Box::new(Term::bv_lit(meta_bytes, 64)),
    );
    let overlaps_meta = Formula::and(vec![
        Formula::BvULt(Box::new(write_addr), Box::new(meta_end)),
        Formula::BvULt(Box::new(chunk_addr), Box::new(write_end)),
    ]);
    let chunk_is_free = Formula::eq(is_free, Term::bv_lit(1, 1));
    Formula::implies(chunk_is_free, Formula::negate(overlaps_meta))
}

impl AllocatorState {
    /// Creates a fresh bounded allocator state rooted at `[heap_base, heap_base + arena_size)`.
    pub fn new_bounded(heap_base: u64, arena_size: u32) -> Self {
        let start = Term::bv_lit(heap_base as u128, 64);
        let end = Term::bv_lit((heap_base + u64::from(arena_size)) as u128, 64);
        Self {
            free_list: Vec::new(),
            top_addr: start.clone(),
            top_size: Term::bv_lit(u128::from(arena_size), 32),
            heap_start: start,
            heap_end: end,
            freelist_head: Term::bv_lit(0, 64),
        }
    }

    /// Looks up the linear start address of tracked heap object `obj_id`, if registered.
    pub fn chunk_addr(&self, obj_id: u64) -> Option<&Term> {
        self.free_list
            .iter()
            .find(|c| c.obj_id == obj_id)
            .map(|c| &c.addr)
    }

    /// Applies a `malloc(payload_size_64)` transition for new `obj_id` under `path_cond`:
    /// - If an existing free chunk in `free_list` has `is_free == 1 && size >= aligned_span`,
    ///   pops the first matching chunk (`is_free := 0`) and reuses its `addr`.
    /// - Otherwise carves `[top_addr, top_addr + aligned_span)` from the wilderness.
    pub fn malloc_transition(
        &mut self,
        obj_id: u64,
        payload_size_64: &Term,
        path_cond: &Formula,
    ) -> Term {
        let span64 = align_chunk_size_64(payload_size_64);
        let span32 = match &span64 {
            Term::BitVecLit(v, _) => Term::bv_lit(*v & 0xffff_ffff, 32),
            other => Term::Extract(31, 0, Box::new(other.clone())),
        };

        // Check existing slots in deterministic LIFO/first-fit order for exact/fitting reuse.
        let mut chosen_addr = self.top_addr.clone();
        let mut any_reused = Formula::False;

        for idx in (0..self.free_list.len()).rev() {
            let chunk = &self.free_list[idx];
            if chunk.is_free == Term::bv_lit(0, 1) {
                continue;
            }
            let chunk_sz64 = match &chunk.size {
                Term::BitVecLit(v, _) => Term::bv_lit(*v, 64),
                other => Term::ZeroExtend(32, Box::new(other.clone())),
            };
            let free_cond = if chunk.is_free == Term::bv_lit(1, 1) {
                Formula::True
            } else {
                Formula::eq(chunk.is_free.clone(), Term::bv_lit(1, 1))
            };
            let size_fits = match (&chunk_sz64, &span64) {
                (Term::BitVecLit(csz, 64), Term::BitVecLit(req, 64)) => {
                    if csz >= req {
                        Formula::True
                    } else {
                        Formula::False
                    }
                }
                _ => Formula::BvUGe(Box::new(chunk_sz64), Box::new(span64.clone())),
            };
            let cand = Formula::and(vec![free_cond, size_fits]);
            let fits = Formula::and(vec![cand.clone(), Formula::negate(any_reused.clone())]);
            let take_this = Formula::and(vec![path_cond.clone(), fits.clone()]);
            if take_this == Formula::False {
                continue;
            }

            if fits == Formula::True && *path_cond == Formula::True {
                let reused_addr = chunk.addr.clone();
                let next_head = chunk.next_free.clone();
                self.free_list[idx].is_free = Term::bv_lit(0, 1);
                self.freelist_head = next_head;
                self.free_list.push(Chunk {
                    obj_id,
                    addr: reused_addr.clone(),
                    size: span32,
                    next_free: Term::bv_lit(0, 64),
                    prev_free: Term::bv_lit(0, 64),
                    is_free: Term::bv_lit(0, 1),
                });
                return reused_addr;
            }

            chosen_addr = Term::Ite(
                Box::new(take_this.clone()),
                Box::new(chunk.addr.clone()),
                Box::new(chosen_addr),
            );
            let updated_free = Term::Ite(
                Box::new(take_this.clone()),
                Box::new(Term::bv_lit(0, 1)),
                Box::new(chunk.is_free.clone()),
            );
            let updated_head = Term::Ite(
                Box::new(take_this),
                Box::new(chunk.next_free.clone()),
                Box::new(self.freelist_head.clone()),
            );
            self.free_list[idx].is_free = updated_free;
            self.freelist_head = updated_head;
            any_reused = Formula::or(vec![any_reused, cand]);
        }

        // Bump wilderness pointer when no free chunk was reused.
        let need_top = Formula::and(vec![path_cond.clone(), Formula::negate(any_reused)]);
        let bumped_top = match (&self.top_addr, &span64) {
            (Term::BitVecLit(a, 64), Term::BitVecLit(s, 64)) => {
                Term::bv_lit(a.wrapping_add(*s) & 0xffff_ffff_ffff_ffff, 64)
            }
            _ => Term::BVAdd(Box::new(self.top_addr.clone()), Box::new(span64)),
        };
        let bumped_sz = match (&self.top_size, &span32) {
            (Term::BitVecLit(ts, 32), Term::BitVecLit(s, 32)) => {
                Term::bv_lit(ts.saturating_sub(*s) & 0xffff_ffff, 32)
            }
            _ => Term::BVSub(Box::new(self.top_size.clone()), Box::new(span32.clone())),
        };
        if need_top == Formula::True {
            self.top_addr = bumped_top;
            self.top_size = bumped_sz;
        } else if need_top != Formula::False {
            self.top_addr = Term::Ite(
                Box::new(need_top.clone()),
                Box::new(bumped_top),
                Box::new(self.top_addr.clone()),
            );
            self.top_size = Term::Ite(
                Box::new(need_top),
                Box::new(bumped_sz),
                Box::new(self.top_size.clone()),
            );
        }

        if self.free_list.len() < DEFAULT_K_ALLOC * 4 {
            self.free_list.push(Chunk {
                obj_id,
                addr: chosen_addr.clone(),
                size: span32,
                next_free: Term::bv_lit(0, 64),
                prev_free: Term::bv_lit(0, 64),
                is_free: Term::bv_lit(0, 1),
            });
        }
        chosen_addr
    }

    /// Applies a `free(obj_id)` transition under `path_cond`, marking all chunks matching
    /// `obj_id` (or sharing its reused slot address) as free (`is_free = 1`) and linking
    /// `next_free = freelist_head`.
    pub fn free_transition(&mut self, obj_id: u64, path_cond: &Formula, mark_free_bit: u128) {
        let Some(pos) = self.free_list.iter().rposition(|c| c.obj_id == obj_id) else {
            return;
        };
        let target_addr = self.free_list[pos].addr.clone();
        let old_head = self.freelist_head.clone();
        let target_bit = Term::bv_lit(mark_free_bit, 1);

        let cur_free = self.free_list[pos].is_free.clone();
        let cur_fd = self.free_list[pos].next_free.clone();
        if *path_cond == Formula::True {
            self.free_list[pos].is_free = target_bit;
            self.free_list[pos].next_free = old_head;
            self.freelist_head = target_addr;
        } else {
            self.free_list[pos].is_free = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(target_bit),
                Box::new(cur_free),
            );
            self.free_list[pos].next_free = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(old_head),
                Box::new(cur_fd),
            );
            self.freelist_head = Term::Ite(
                Box::new(path_cond.clone()),
                Box::new(target_addr),
                Box::new(self.freelist_head.clone()),
            );
        }
    }

    /// Generates [`SafetyPredicate::HeapCorruption`] predicates checking that a write of
    /// `write_bytes` at `off` relative to heap object `writer_obj_id` does not corrupt
    /// any other chunk's `fd`/`bk` freelist header when that chunk is free.
    pub fn check_write_safety(
        &self,
        writer_obj_id: u64,
        off: &Term,
        write_bytes: u64,
    ) -> Vec<SafetyPredicate> {
        let Some(base_addr) = self.chunk_addr(writer_obj_id) else {
            return Vec::new();
        };
        let write_addr = match (base_addr, off) {
            (Term::BitVecLit(b, 64), Term::BitVecLit(o, 64)) => {
                Term::bv_lit(b.wrapping_add(*o) & 0xffff_ffff_ffff_ffff, 64)
            }
            _ => Term::BVAdd(Box::new(base_addr.clone()), Box::new(off.clone())),
        };
        let write_size = Term::bv_lit(write_bytes.max(1) as u128, 64);

        let mut preds = Vec::new();
        for chunk in &self.free_list {
            if chunk.obj_id == writer_obj_id {
                continue;
            }
            if chunk.is_free == Term::bv_lit(0, 1) {
                continue;
            }
            preds.push(SafetyPredicate::HeapCorruption {
                write_addr: write_addr.clone(),
                write_size: write_size.clone(),
                chunk_addr: chunk.addr.clone(),
                is_free: chunk.is_free.clone(),
            });
        }
        preds
    }

    /// Merges two predecessor [`AllocatorState`] snapshots at a CFG join under `cond`.
    pub fn join(cond: &Formula, then_st: &Self, else_st: &Self) -> Self {
        let top_addr = if then_st.top_addr == else_st.top_addr {
            then_st.top_addr.clone()
        } else {
            Term::Ite(
                Box::new(cond.clone()),
                Box::new(then_st.top_addr.clone()),
                Box::new(else_st.top_addr.clone()),
            )
        };
        let top_size = if then_st.top_size == else_st.top_size {
            then_st.top_size.clone()
        } else {
            Term::Ite(
                Box::new(cond.clone()),
                Box::new(then_st.top_size.clone()),
                Box::new(else_st.top_size.clone()),
            )
        };
        let freelist_head = if then_st.freelist_head == else_st.freelist_head {
            then_st.freelist_head.clone()
        } else {
            Term::Ite(
                Box::new(cond.clone()),
                Box::new(then_st.freelist_head.clone()),
                Box::new(else_st.freelist_head.clone()),
            )
        };

        let mut merged: Vec<Chunk> = Vec::new();
        for tc in &then_st.free_list {
            if let Some(ec) = else_st.free_list.iter().find(|c| c.obj_id == tc.obj_id) {
                let addr = if tc.addr == ec.addr {
                    tc.addr.clone()
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.addr.clone()),
                        Box::new(ec.addr.clone()),
                    )
                };
                let size = if tc.size == ec.size {
                    tc.size.clone()
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.size.clone()),
                        Box::new(ec.size.clone()),
                    )
                };
                let next_free = if tc.next_free == ec.next_free {
                    tc.next_free.clone()
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.next_free.clone()),
                        Box::new(ec.next_free.clone()),
                    )
                };
                let prev_free = if tc.prev_free == ec.prev_free {
                    tc.prev_free.clone()
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.prev_free.clone()),
                        Box::new(ec.prev_free.clone()),
                    )
                };
                let is_free = if tc.is_free == ec.is_free {
                    tc.is_free.clone()
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.is_free.clone()),
                        Box::new(ec.is_free.clone()),
                    )
                };
                merged.push(Chunk {
                    obj_id: tc.obj_id,
                    addr,
                    size,
                    next_free,
                    prev_free,
                    is_free,
                });
            } else {
                let zero = Term::bv_lit(0, 1);
                let is_free = if tc.is_free == zero {
                    zero
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(tc.is_free.clone()),
                        Box::new(zero),
                    )
                };
                merged.push(Chunk {
                    is_free,
                    ..tc.clone()
                });
            }
        }
        for ec in &else_st.free_list {
            if !merged.iter().any(|c| c.obj_id == ec.obj_id) {
                let zero = Term::bv_lit(0, 1);
                let is_free = if ec.is_free == zero {
                    zero
                } else {
                    Term::Ite(
                        Box::new(cond.clone()),
                        Box::new(zero),
                        Box::new(ec.is_free.clone()),
                    )
                };
                merged.push(Chunk {
                    is_free,
                    ..ec.clone()
                });
            }
        }

        Self {
            free_list: merged,
            top_addr,
            top_size,
            heap_start: then_st.heap_start.clone(),
            heap_end: then_st.heap_end.clone(),
            freelist_head,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{eval_formula, ModelValue};
    use crate::sort::Sort;
    use std::collections::HashMap;

    #[test]
    fn test_allocator_state_fd_and_bk_corruption_predicates() {
        let mut st = AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE);
        let a_addr = st.malloc_transition(1, &Term::bv_lit(32, 64), &Formula::True);
        let b_addr = st.malloc_transition(2, &Term::bv_lit(32, 64), &Formula::True);
        assert_eq!(a_addr, Term::bv_lit(0x4000_0000, 64));
        assert_eq!(b_addr, Term::bv_lit(0x4000_0020, 64));

        // Free chunk B -> enters freelist with [0x4000_0020, 0x4000_0030) metadata
        st.free_transition(2, &Formula::True, 1);

        let off_var = Term::var("off", Sort::BitVec(64));
        let preds = st.check_write_safety(1, &off_var, 8);
        assert_eq!(preds.len(), 1);
        let f = preds[0].to_formula();

        let mut env = HashMap::new();
        // Safe write at offset 24..32 (ends right at 0x4000_0020) -> true
        env.insert("off".to_string(), ModelValue::BitVec(24, 64));
        assert_eq!(eval_formula(&f, &env), Ok(true));

        // OOB write at offset 32..40 hits B's `fd` pointer -> false (kills M130)
        env.insert("off".to_string(), ModelValue::BitVec(32, 64));
        assert_eq!(eval_formula(&f, &env), Ok(false));

        // OOB write at offset 40..48 hits B's `bk` pointer -> false (kills M131)
        env.insert("off".to_string(), ModelValue::BitVec(40, 64));
        assert_eq!(eval_formula(&f, &env), Ok(false));

        // Write past B's 16-byte metadata at offset 48..56 -> no metadata corruption -> true
        env.insert("off".to_string(), ModelValue::BitVec(48, 64));
        assert_eq!(eval_formula(&f, &env), Ok(true));
    }

    #[test]
    fn test_allocator_state_reuse_clears_free_status() {
        let mut st = AllocatorState::new_bounded(DEFAULT_HEAP_BASE, DEFAULT_ARENA_SIZE);
        let _ = st.malloc_transition(1, &Term::bv_lit(32, 64), &Formula::True);
        let b_addr = st.malloc_transition(2, &Term::bv_lit(32, 64), &Formula::True);
        st.free_transition(2, &Formula::True, 1);

        // Re-allocating 32 bytes pops B's slot and clears B's is_free flag!
        let c_addr = st.malloc_transition(3, &Term::bv_lit(32, 64), &Formula::True);
        assert_eq!(c_addr, b_addr);
        assert!(st
            .check_write_safety(1, &Term::bv_lit(32, 64), 8)
            .is_empty());
    }
}
