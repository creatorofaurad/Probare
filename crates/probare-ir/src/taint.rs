//! Symbolic taint labels, memory taint state, and sink authorization predicates (`taint.rs`, Primitive 5).

use std::collections::HashMap;

use probare_core::mutant;

use crate::{Formula, Sort, Term};

/// Origin label classifying untrusted external data entering the kernel/target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaintSource {
    /// `copy_from_user` / `get_user` / `__user` (`addrspace(1)`) pointer.
    UserInput,
    /// Network RX (`skb_pull*`, `virtio` RX ring, wire packet).
    NetworkRx,
    /// Hostile DMA-shared ring/descriptor memory.
    DmaShared,
    /// Unvalidated hardware MMIO register read (`addrspace(3)` / `mmio_read*`).
    MmioRead,
}

/// Symbolic taint propagation state threaded alongside values and memory in the WP engine.
#[derive(Debug, Clone)]
pub struct TaintState {
    /// Per-SSA-register 1-bit taint term (`BV1`: `1` = tainted, `0` = untainted).
    pub ssa_taint: HashMap<String, (Term, TaintSource)>,
    /// Byte-addressed memory taint array (`Array(BV64, BV1)`).
    pub taint_mem: Term,
}

impl Default for TaintState {
    fn default() -> Self {
        Self {
            ssa_taint: HashMap::new(),
            taint_mem: Term::var(
                "global.taint.0",
                Sort::array(Sort::BitVec(64), Sort::BitVec(1)),
            ),
        }
    }
}

impl TaintState {
    /// Combines two 1-bit taint terms via lattice join (`0 | 0 = 0`, `1 | _ = 1`, else `BVOr`).
    pub fn join_bits(a: &Term, b: &Term) -> Term {
        if *a == Term::bv_lit(1, 1) || *b == Term::bv_lit(1, 1) {
            Term::bv_lit(1, 1)
        } else if *a == Term::bv_lit(0, 1) {
            b.clone()
        } else if *b == Term::bv_lit(0, 1) || a == b {
            a.clone()
        } else {
            Term::BVOr(Box::new(a.clone()), Box::new(b.clone()))
        }
    }
}

/// Computes the safety predicate for a sensitive sink consuming value with taint `tainted`:
/// `(tainted == 1) => authorized`.
pub fn safe_taint_sink(tainted: Term, authorized: Formula) -> Formula {
    if mutant!("M324", true, false) {
        return Formula::True;
    }
    let untainted = Formula::eq(tainted, Term::bv_lit(0, 1));
    if mutant!("M325", true, false) {
        return untainted;
    }
    Formula::or(vec![untainted, authorized])
}
