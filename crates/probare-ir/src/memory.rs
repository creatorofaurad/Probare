//! Memory model and strict aliasing assertions for QF_ABV.

use crate::{Formula, Term};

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
