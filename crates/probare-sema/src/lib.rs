//! Type checker and typed IR (spec section 2.3). Gate 2 / module M2.
//!
//! Input: `probare_syntax::Program`. Output: a typed IR that the interpreter
//! and the VC generator both consume, so they cannot disagree about types.
