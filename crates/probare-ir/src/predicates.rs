//! Standard extend-and-compare safety predicates (spec section 4.3.5).

use probare_core::mutant;

use crate::formula::Formula;
use crate::term::Term;

/// Converts a signed integer to two's complement bit-vector representation of given width.
pub fn to_twos_complement(val: i128, width: u32) -> u128 {
    let mask = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    (val as u128) & mask
}

/// Converts a two's complement bit-vector representation to signed integer.
pub fn from_twos_complement(val: u128, width: u32) -> i128 {
    let mask = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let v = val & mask;
    if width < 128 && (v & (1u128 << (width - 1))) != 0 {
        let sign_ext = !mask;
        (v | sign_ext) as i128
    } else {
        v as i128
    }
}

/// Computes safety predicate for addition `a + b`.
pub fn safe_add(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M28", true, false) {
        return Formula::True;
    }
    let ext_w = mutant!("M91", w, w + 1);
    if is_signed {
        let a_ext = Term::SignExtend(1, Box::new(a));
        let b_ext = Term::SignExtend(1, Box::new(b));
        let sum = Term::BVAdd(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(sum.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(sum), Box::new(max_term)),
        ])
    } else {
        let a_ext = Term::ZeroExtend(1, Box::new(a));
        let b_ext = Term::ZeroExtend(1, Box::new(b));
        let sum = Term::BVAdd(Box::new(a_ext), Box::new(b_ext));

        let max_val = (1u128 << w) - 1;
        let max_term = Term::bv_lit(max_val, ext_w);

        Formula::BvULe(Box::new(sum), Box::new(max_term))
    }
}

/// Computes safety predicate for subtraction `a - b`.
pub fn safe_sub(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M29", true, false) {
        return Formula::True;
    }
    if is_signed {
        let ext_w = w + 1;
        let a_ext = Term::SignExtend(1, Box::new(a));
        let b_ext = Term::SignExtend(1, Box::new(b));
        let diff = Term::BVSub(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(diff.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(diff), Box::new(max_term)),
        ])
    } else {
        Formula::BvUGe(Box::new(a), Box::new(b))
    }
}

/// Computes safety predicate for multiplication `a * b`.
pub fn safe_mul(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M30", true, false) {
        return Formula::True;
    }
    let ext_w = 2 * w;
    if is_signed {
        let a_ext = Term::SignExtend(w, Box::new(a));
        let b_ext = Term::SignExtend(w, Box::new(b));
        let prod = Term::BVMul(Box::new(a_ext), Box::new(b_ext));

        let min_val = -(1i128 << (w - 1));
        let max_val = (1i128 << (w - 1)) - 1;
        let min_term = Term::bv_lit(to_twos_complement(min_val, ext_w), ext_w);
        let max_term = Term::bv_lit(to_twos_complement(max_val, ext_w), ext_w);

        Formula::and(vec![
            Formula::BvSGe(Box::new(prod.clone()), Box::new(min_term)),
            Formula::BvSLe(Box::new(prod), Box::new(max_term)),
        ])
    } else {
        let a_ext = Term::ZeroExtend(w, Box::new(a));
        let b_ext = Term::ZeroExtend(w, Box::new(b));
        let prod = Term::BVMul(Box::new(a_ext), Box::new(b_ext));

        let max_val = (1u128 << w) - 1;
        let max_term = Term::bv_lit(max_val, ext_w);

        Formula::BvULe(Box::new(prod), Box::new(max_term))
    }
}

/// Computes safety predicate for unary minus `-a`.
pub fn safe_neg(a: Term, is_signed: bool, w: u32) -> Formula {
    if mutant!("M31", true, false) {
        return Formula::True;
    }
    if is_signed {
        let min_val = mutant!("M94", (1u128 << (w - 1)) + 1, 1u128 << (w - 1));
        Formula::negate(Formula::eq(a, Term::bv_lit(min_val, w)))
    } else {
        Formula::False
    }
}

/// Computes safety predicate for division `a / b`.
pub fn safe_div(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    let div_zero = if mutant!("M24", true, false) {
        Formula::True
    } else {
        Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, w)))
    };
    if is_signed {
        let min_val = 1u128 << (w - 1);
        let minus_one = to_twos_complement(-1, w);
        let overflow = if mutant!("M26", true, false) {
            Formula::False
        } else {
            Formula::and(vec![
                Formula::eq(a, Term::bv_lit(min_val, w)),
                Formula::eq(b, Term::bv_lit(minus_one, w)),
            ])
        };
        Formula::and(vec![div_zero, Formula::negate(overflow)])
    } else {
        div_zero
    }
}

/// Computes safety predicate for remainder `a % b`.
pub fn safe_rem(a: Term, b: Term, is_signed: bool, w: u32) -> Formula {
    let div_zero = if mutant!("M25", true, false) {
        Formula::True
    } else {
        Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, w)))
    };
    if is_signed {
        let min_val = 1u128 << (w - 1);
        let minus_one = to_twos_complement(-1, w);
        let overflow = if mutant!("M27", true, false) {
            Formula::False
        } else {
            Formula::and(vec![
                Formula::eq(a, Term::bv_lit(min_val, w)),
                Formula::eq(b, Term::bv_lit(minus_one, w)),
            ])
        };
        Formula::and(vec![div_zero, Formula::negate(overflow)])
    } else {
        div_zero
    }
}

/// Computes safety predicate for bitwise shift `a << amount` or `a >> amount`.
pub fn safe_shift(amount: Term, is_signed: bool, w: u32) -> Formula {
    let limit = Term::bv_lit(w as u128, w);
    if is_signed {
        let ge_zero = if mutant!("M34", true, false) {
            Formula::True
        } else {
            Formula::BvSGe(Box::new(amount.clone()), Box::new(Term::bv_lit(0, w)))
        };
        let lt_limit = if mutant!("M33", true, false) {
            Formula::True
        } else {
            Formula::BvSLt(Box::new(amount), Box::new(limit))
        };
        Formula::and(vec![ge_zero, lt_limit])
    } else if mutant!("M33", true, false) {
        Formula::True
    } else {
        Formula::BvULt(Box::new(amount), Box::new(limit))
    }
}

/// Computes safety predicate for array index `a[idx]`.
pub fn safe_index(idx: Term, bound_n: u64, idx_signed: bool, idx_w: u32) -> Formula {
    let ext_w = idx_w + 1;
    let idx_ext = if idx_signed {
        Term::SignExtend(1, Box::new(idx))
    } else {
        Term::ZeroExtend(1, Box::new(idx))
    };
    let zero_term = Term::bv_lit(0, ext_w);
    let bound_term = Term::bv_lit(bound_n as u128, ext_w);

    let ge_check = if mutant!("M23", true, false) {
        Formula::True
    } else {
        Formula::BvSGe(Box::new(idx_ext.clone()), Box::new(zero_term))
    };

    let lt_check = if mutant!("M22", true, false) {
        Formula::BvSLe(Box::new(idx_ext), Box::new(bound_term))
    } else {
        Formula::BvSLt(Box::new(idx_ext), Box::new(bound_term))
    };

    Formula::and(vec![ge_check, lt_check])
}

/// Computes safety predicate for cast `e as T`.
pub fn safe_cast(e: Term, src_signed: bool, src_w: u32, dst_signed: bool, dst_w: u32) -> Formula {
    let ext_w = src_w.max(dst_w) + 1;
    let e_ext = if mutant!("M95", !src_signed, src_signed) {
        Term::SignExtend(ext_w - src_w, Box::new(e))
    } else {
        Term::ZeroExtend(ext_w - src_w, Box::new(e))
    };

    let (dst_min, dst_max) = if dst_signed {
        (-(1i128 << (dst_w - 1)), (1i128 << (dst_w - 1)) - 1)
    } else {
        (0i128, (1i128 << dst_w) - 1)
    };

    let min_term = Term::bv_lit(to_twos_complement(dst_min, ext_w), ext_w);
    let max_term = Term::bv_lit(to_twos_complement(dst_max, ext_w), ext_w);

    let ge_check = if mutant!("M36", true, false) {
        Formula::True
    } else {
        Formula::BvSGe(Box::new(e_ext.clone()), Box::new(min_term))
    };

    let le_check = if mutant!("M35", true, false) {
        Formula::True
    } else {
        Formula::BvSLe(Box::new(e_ext), Box::new(max_term))
    };

    Formula::and(vec![ge_check, le_check])
}

/// Arithmetic operator kind for [`SafetyPredicate::Overflow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArithPredOp {
    /// Addition (`a + b`).
    Add,
    /// Subtraction (`a - b`).
    Sub,
    /// Multiplication (`a * b`).
    Mul,
}

/// First-class safety predicate family in the Logic IR.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SafetyPredicate {
    /// Out-of-bounds memory access (`base <= addr` and `addr + access <= base + size`).
    Oob {
        /// Target byte offset or address (`BV64`).
        addr: Term,
        /// Base address (`BV64`).
        base: Term,
        /// Maximum valid offset (`size - access_bytes`, `BV64`).
        size: Term,
    },
    /// Signed or unsigned integer arithmetic overflow.
    Overflow {
        /// Arithmetic operator.
        op: ArithPredOp,
        /// Left operand.
        a: Term,
        /// Right operand.
        b: Term,
        /// Whether signed overflow semantics apply.
        is_signed: bool,
        /// Operand bit width.
        width: u32,
    },
    /// Null pointer dereference (`ptr != 0`).
    NullDeref {
        /// Pointer term (`BV64`).
        ptr: Term,
    },
    /// Division or remainder by zero (`b != 0`).
    DivByZero {
        /// Dividend.
        a: Term,
        /// Divisor.
        b: Term,
        /// Bit width.
        width: u32,
    },
    /// Invalid shift amount (`0 <= b < width`).
    InvalidShift {
        /// Shifted operand.
        a: Term,
        /// Shift count.
        b: Term,
        /// Whether shift count is signed.
        is_signed: bool,
        /// Bit width.
        width: u32,
    },
    /// Temporal Use-After-Free predicate at pointer dereference:
    /// requires `freed == 0` AND `refcount > 0`.
    UseAfterFree {
        /// Dereferenced pointer address (`BV64`).
        ptr: Term,
        /// Target object identifier (`BV32`).
        obj_id: Term,
        /// Address of the object's reference count (`BV64`).
        refcount_addr: Term,
        /// Current 32-bit reference count (`BV32`).
        refcount: Term,
        /// Current 1-bit freed flag (`BV1`: `0` = alive, `1` = freed).
        freed: Term,
    },
    /// Reference-count decrement underflow check:
    /// requires `freed == 0` AND `refcount > 0` prior to decrement.
    RefcountUnderflow {
        /// Target object identifier (`BV32`).
        obj_id: Term,
        /// Address of the object's reference count (`BV64`).
        refcount_addr: Term,
        /// Current 32-bit reference count (`BV32`) before decrement.
        refcount: Term,
        /// Current 1-bit freed flag (`BV1`: `0` = alive, `1` = freed).
        freed: Term,
    },
    /// Context-bounded concurrent data-race safety check (`conflict => synchronized`):
    /// two accesses from distinct threads that overlap in byte address with at least one write
    /// must be ordered by happens-before, protected by a common lock, or both atomic.
    DataRace {
        /// Byte address of the first thread's access (`BV64`).
        addr1: Term,
        /// Byte size of the first thread's access (`BV64`).
        size1: Term,
        /// Byte address of the second thread's access (`BV64`).
        addr2: Term,
        /// Byte size of the second thread's access (`BV64`).
        size2: Term,
        /// Whether at least one of the two accesses is a write (`Bool` formula).
        has_write: Formula,
        /// Whether happens-before, common lock, or dual-atomicity orders/protects the pair.
        synchronized: Formula,
    },
    /// Bounded heap/slab allocator metadata corruption safety check:
    /// a write `[write_addr, write_addr + write_size)` must not overlap any active
    /// free chunk's `[chunk_addr, chunk_addr + 16)` `fd`/`bk` freelist pointers.
    HeapCorruption {
        /// Linear byte address of the memory write (`BV64`).
        write_addr: Term,
        /// Byte width of the memory write (`BV64`).
        write_size: Term,
        /// Linear start address of the candidate chunk (`BV64`).
        chunk_addr: Term,
        /// 1-bit flag indicating whether the candidate chunk is currently on the freelist (`BV1`).
        is_free: Term,
    },
    /// Container / union / Mach-port `kotype` downcast safety check (`Primitive 3`):
    /// `actual_type == expected_type || compatible(actual_type, field_type, offset)`.
    TypeConfusion {
        /// Underlying allocated object identifier (`BV32`).
        obj_id: Term,
        /// Expected target struct / kotype identifier.
        expected_type: u32,
        /// Actual runtime `type_id[obj_id]` term (`BV32`).
        actual_type: Term,
        /// Full compatibility disjunction formula.
        assertion: Formula,
    },
    /// Control-Flow Integrity (CFI) indirect-call / vtable signature check (`Primitive 3`):
    /// `fn_sig[obj_id] == expected_sig`.
    CfiViolation {
        /// Function-pointer / vtable slot object identifier (`BV32`).
        obj_id: Term,
        /// Expected call-site signature identifier.
        expected_sig: u32,
        /// Actual runtime `fn_sig[obj_id]` term (`BV32`).
        actual_sig: Term,
        /// Equality assertion formula (`actual_sig == expected_sig`).
        assertion: Formula,
    },
    /// Untrusted taint-to-sensitive-sink authorization check (`Primitive 5`):
    /// `(tainted == 1) => authorized`.
    TaintSink {
        /// Originating taint category (`UserInput`, `NetworkRx`, `DmaShared`, `MmioRead`).
        source: crate::taint::TaintSource,
        /// 1-bit symbolic taint term (`BV1`).
        tainted: Term,
        /// Dominating capability / sanitizer authorization formula.
        authorized: Formula,
    },
}

/// Computes temporal liveness safety predicate for dereferencing an object:
/// `freed == 0 && bvugt(refcount, 0)`.
pub fn safe_use_after_free(refcount: Term, freed: Term) -> Formula {
    if mutant!("M121", true, false) {
        return Formula::True;
    }
    let not_freed = Formula::eq(freed, Term::bv_lit(0, 1));
    let zero_rc = Term::bv_lit(0, 32);
    let rc_positive = if mutant!("M122", true, false) {
        Formula::BvUGe(Box::new(refcount), Box::new(zero_rc))
    } else {
        Formula::BvUGt(Box::new(refcount), Box::new(zero_rc))
    };
    Formula::and(vec![not_freed, rc_positive])
}

/// Computes temporal safety predicate for an explicit deallocation (`free`/`kfree`):
/// the object must not already be freed (`freed == 0`).
pub fn safe_free_liveness(freed: Term) -> Formula {
    if mutant!("M121", true, false) {
        return Formula::True;
    }
    Formula::eq(freed, Term::bv_lit(0, 1))
}

/// Computes safety predicate for decrementing a 32-bit reference count:
/// `freed == 0 && bvugt(refcount, 0)`.
pub fn safe_refcount_underflow(refcount: Term, freed: Term) -> Formula {
    if mutant!("M123", true, false) {
        return Formula::True;
    }
    let not_freed = Formula::eq(freed, Term::bv_lit(0, 1));
    let rc_positive = Formula::BvUGt(Box::new(refcount), Box::new(Term::bv_lit(0, 32)));
    Formula::and(vec![not_freed, rc_positive])
}

/// Computes race-freedom safety predicate for two concurrent memory accesses:
/// `(has_write && overlap(addr1, size1, addr2, size2)) => synchronized`.
pub fn safe_data_race(
    addr1: Term,
    size1: Term,
    addr2: Term,
    size2: Term,
    has_write: Formula,
    synchronized: Formula,
) -> Formula {
    if mutant!("M126", true, false) {
        return Formula::True;
    }
    let end1 = Term::BVAdd(Box::new(addr1.clone()), Box::new(size1));
    let end2 = Term::BVAdd(Box::new(addr2.clone()), Box::new(size2));
    let overlap = if mutant!("M127", true, false) {
        Formula::False
    } else {
        Formula::and(vec![
            Formula::BvULt(Box::new(addr1), Box::new(end2)),
            Formula::BvULt(Box::new(addr2), Box::new(end1)),
        ])
    };
    let conflict = Formula::and(vec![has_write, overlap]);
    Formula::implies(conflict, synchronized)
}

impl SafetyPredicate {
    /// Canonical obligation kind string recorded in reports and `.pch` metadata.
    pub const fn kind(&self) -> &'static str {
        match self {
            SafetyPredicate::Oob { .. } => "Oob",
            SafetyPredicate::Overflow { .. } => "Overflow",
            SafetyPredicate::NullDeref { .. } => "NullDeref",
            SafetyPredicate::DivByZero { .. } => "DivZero",
            SafetyPredicate::InvalidShift { .. } => "ShiftRange",
            SafetyPredicate::UseAfterFree { .. } => "UseAfterFree",
            SafetyPredicate::RefcountUnderflow { .. } => "RefcountUnderflow",
            SafetyPredicate::DataRace { .. } => "DataRace",
            SafetyPredicate::HeapCorruption { .. } => "HeapCorruption",
            SafetyPredicate::TypeConfusion { .. } => "TypeConfusion",
            SafetyPredicate::CfiViolation { .. } => "CfiViolation",
            SafetyPredicate::TaintSink { .. } => "TaintSink",
        }
    }

    /// Lowers this safety predicate into a quantifier-free Logic IR [`Formula`].
    pub fn to_formula(&self) -> Formula {
        match self {
            SafetyPredicate::Oob { addr, base, size } => Formula::and(vec![
                Formula::BvUGe(Box::new(addr.clone()), Box::new(base.clone())),
                Formula::BvULe(
                    Box::new(addr.clone()),
                    Box::new(Term::BVAdd(Box::new(base.clone()), Box::new(size.clone()))),
                ),
            ]),
            SafetyPredicate::Overflow {
                op,
                a,
                b,
                is_signed,
                width,
            } => match op {
                ArithPredOp::Add => safe_add(a.clone(), b.clone(), *is_signed, *width),
                ArithPredOp::Sub => safe_sub(a.clone(), b.clone(), *is_signed, *width),
                ArithPredOp::Mul => safe_mul(a.clone(), b.clone(), *is_signed, *width),
            },
            SafetyPredicate::NullDeref { ptr } => {
                Formula::negate(Formula::eq(ptr.clone(), Term::bv_lit(0, 64)))
            }
            SafetyPredicate::DivByZero { b, width, .. } => {
                Formula::negate(Formula::eq(b.clone(), Term::bv_lit(0, *width)))
            }
            SafetyPredicate::InvalidShift {
                b,
                is_signed,
                width,
                ..
            } => safe_shift(b.clone(), *is_signed, *width),
            SafetyPredicate::UseAfterFree {
                refcount, freed, ..
            } => safe_use_after_free(refcount.clone(), freed.clone()),
            SafetyPredicate::RefcountUnderflow {
                refcount, freed, ..
            } => safe_refcount_underflow(refcount.clone(), freed.clone()),
            SafetyPredicate::DataRace {
                addr1,
                size1,
                addr2,
                size2,
                has_write,
                synchronized,
            } => safe_data_race(
                addr1.clone(),
                size1.clone(),
                addr2.clone(),
                size2.clone(),
                has_write.clone(),
                synchronized.clone(),
            ),
            SafetyPredicate::HeapCorruption {
                write_addr,
                write_size,
                chunk_addr,
                is_free,
            } => crate::allocator_model::safe_heap_corruption(
                write_addr.clone(),
                write_size.clone(),
                chunk_addr.clone(),
                is_free.clone(),
            ),
            SafetyPredicate::TypeConfusion { assertion, .. }
            | SafetyPredicate::CfiViolation { assertion, .. } => assertion.clone(),
            SafetyPredicate::TaintSink {
                tainted,
                authorized,
                ..
            } => crate::taint::safe_taint_sink(tainted.clone(), authorized.clone()),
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
    fn test_use_after_free_predicate_rejects_zero_refcount_and_freed() {
        let rc = Term::var("rc", Sort::BitVec(32));
        let fr = Term::var("fr", Sort::BitVec(1));
        let pred = SafetyPredicate::UseAfterFree {
            ptr: Term::bv_lit(0x1000, 64),
            obj_id: Term::bv_lit(1, 32),
            refcount_addr: Term::bv_lit(0x1000, 64),
            refcount: rc,
            freed: fr,
        };
        assert_eq!(pred.kind(), "UseAfterFree");
        let f = pred.to_formula();

        // Alive (fr = 0, rc = 1) -> true
        let mut env = HashMap::new();
        env.insert("rc".to_string(), ModelValue::BitVec(1, 32));
        env.insert("fr".to_string(), ModelValue::BitVec(0, 1));
        assert_eq!(eval_formula(&f, &env), Ok(true));

        // Zero refcount (fr = 0, rc = 0) -> false (kills M121 and M122)
        env.insert("rc".to_string(), ModelValue::BitVec(0, 32));
        assert_eq!(eval_formula(&f, &env), Ok(false));

        // Explicitly freed (fr = 1, rc = 1) -> false (kills M121)
        env.insert("rc".to_string(), ModelValue::BitVec(1, 32));
        env.insert("fr".to_string(), ModelValue::BitVec(1, 1));
        assert_eq!(eval_formula(&f, &env), Ok(false));
    }

    #[test]
    fn test_refcount_underflow_predicate_rejects_zero_and_freed() {
        let rc = Term::var("rc", Sort::BitVec(32));
        let fr = Term::var("fr", Sort::BitVec(1));
        let pred = SafetyPredicate::RefcountUnderflow {
            obj_id: Term::bv_lit(1, 32),
            refcount_addr: Term::bv_lit(0x1000, 64),
            refcount: rc,
            freed: fr,
        };
        assert_eq!(pred.kind(), "RefcountUnderflow");
        let f = pred.to_formula();

        let mut env = HashMap::new();
        env.insert("rc".to_string(), ModelValue::BitVec(2, 32));
        env.insert("fr".to_string(), ModelValue::BitVec(0, 1));
        assert_eq!(eval_formula(&f, &env), Ok(true));

        // Decrement at rc = 0 -> false (kills M123)
        env.insert("rc".to_string(), ModelValue::BitVec(0, 32));
        assert_eq!(eval_formula(&f, &env), Ok(false));
    }

    #[test]
    fn test_data_race_predicate_detects_unsynchronized_overlapping_write() {
        let a1 = Term::var("a1", Sort::BitVec(64));
        let a2 = Term::var("a2", Sort::BitVec(64));
        let sync = Formula::Var("sync".to_string());
        let pred = SafetyPredicate::DataRace {
            addr1: a1,
            size1: Term::bv_lit(4, 64),
            addr2: a2,
            size2: Term::bv_lit(4, 64),
            has_write: Formula::True,
            synchronized: sync,
        };
        assert_eq!(pred.kind(), "DataRace");
        let f = pred.to_formula();

        let mut env = HashMap::new();
        // Overlapping [0x1000..0x1004) and [0x1002..0x1006) without sync -> false (kills M126 & M127)
        env.insert("a1".to_string(), ModelValue::BitVec(0x1000, 64));
        env.insert("a2".to_string(), ModelValue::BitVec(0x1002, 64));
        env.insert("sync".to_string(), ModelValue::Bool(false));
        assert_eq!(eval_formula(&f, &env), Ok(false));

        // Same overlap WITH synchronization -> true
        env.insert("sync".to_string(), ModelValue::Bool(true));
        assert_eq!(eval_formula(&f, &env), Ok(true));

        // Disjoint [0x1000..0x1004) and [0x1004..0x1008) without sync -> true
        env.insert("a2".to_string(), ModelValue::BitVec(0x1004, 64));
        env.insert("sync".to_string(), ModelValue::Bool(false));
        assert_eq!(eval_formula(&f, &env), Ok(true));
    }
}
