//! Weakest-precondition VC generator (spec section 4). Gate 2 / module M4.
//!
//! Implements the wp table and the loop rule exactly as written in the spec.
//! Every goal carries a label (rule + source span) so diagnostics can point at
//! the failing check. Any change here needs explicit human review.
