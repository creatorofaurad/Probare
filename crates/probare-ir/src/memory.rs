//! Memory model, byte-addressed array state, obligation taxonomy, and strict aliasing assertions for QF_ABV.

use crate::{Formula, Sort, Term};

/// Taxonomy of verification obligations emitted by Probare frontends and analyzers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObligationKind {
    /// Raw pointer dereference (bounds, alignment, allocation liveness).
    RawPointerDeref,
    /// Type punning / `transmute` (size equality and destination validity).
    TypePunning,
    /// Resource leak via `mem::forget` or dropped ownership without release.
    Leak,
    /// Use-after-move of a non-Copy binding.
    UseAfterMove,
    /// Out-of-bounds array or slice access.
    BoundsCheck,
    /// Signed or unsigned arithmetic overflow / division by zero.
    IntegerOverflow,
    /// Null or dangling pointer dereference.
    NullDeref,
    /// Data race or unsynchronized mutable static / concurrent access.
    DataRace,
    /// Inline assembly or foreign FFI call safety boundary.
    UnsafeFfiOrAsm,
    /// Union field read validity obligation.
    UnionFieldRead,
    /// Hardware SystemVerilog SVA assertion / invariant obligation.
    HardwareAssertion,
    /// Kernel-specific verification obligation (page table, slab, RCU, locks, DMA).
    KernelInvariant,
}

/// Symbolic byte-addressed memory state in QF_ABV (`(Array (_ BitVec addr_bits) (_ BitVec val_bits))`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryState {
    /// Address bit width (typically 64).
    pub addr_bits: u32,
    /// Cell value bit width (typically 8 for byte-addressed memory).
    pub val_bits: u32,
    /// Current symbolic memory array term.
    pub array: Term,
    /// Monotonic version counter for SSA memory updates (`mem_0`, `mem_1`, ...).
    pub version: u32,
    /// Recorded byte-level memory accesses (`(is_write, addr_expr, byte_width)`).
    pub accesses: Vec<(bool, Term, u32)>,
}

impl MemoryState {
    /// Constructs a fresh symbolic memory state with given address and cell widths.
    pub fn new(addr_bits: u32, val_bits: u32) -> Self {
        let sort = Sort::array(Sort::bitvec(addr_bits), Sort::bitvec(val_bits));
        Self {
            addr_bits,
            val_bits,
            array: Term::var("mem_0", sort),
            version: 0,
            accesses: Vec::new(),
        }
    }

    /// Reads a single cell at `addr` from the current memory array.
    pub fn load(&mut self, addr: Term) -> Term {
        self.accesses.push((false, addr.clone(), self.val_bits / 8));
        Term::Select(Box::new(self.array.clone()), Box::new(addr))
    }

    /// Stores a single cell `val` at `addr`, advancing the memory version.
    pub fn store(&mut self, addr: Term, val: Term) -> Term {
        self.accesses.push((true, addr.clone(), self.val_bits / 8));
        self.version = self.version.saturating_add(1);
        self.array = Term::Store(Box::new(self.array.clone()), Box::new(addr), Box::new(val));
        self.array.clone()
    }
}

/// Generate strict aliasing / non-overlapping memory invariant between two pointers.
///
/// In SMT-LIB2 / QF_ABV logic:
/// `ptr1 != ptr2 => (ptr1 + size <= ptr2 || ptr2 + size <= ptr1)`
pub fn generate_strict_aliasing_assertion(ptr1: &Term, ptr2: &Term, size: u64) -> Formula {
    let size_term = Term::bv_lit(size as u128, 64);
    let p1_end = Term::BVAdd(Box::new(ptr1.clone()), Box::new(size_term.clone()));
    let p2_end = Term::BVAdd(Box::new(ptr2.clone()), Box::new(size_term));

    let disjoint = Formula::Or(vec![
        Formula::BvULe(Box::new(p1_end), Box::new(ptr2.clone())),
        Formula::BvULe(Box::new(p2_end), Box::new(ptr1.clone())),
    ]);

    Formula::Implies(
        Box::new(Formula::Not(Box::new(Formula::Eq(
            Box::new(ptr1.clone()),
            Box::new(ptr2.clone()),
        )))),
        Box::new(disjoint),
    )
}
