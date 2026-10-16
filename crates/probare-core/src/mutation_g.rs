//! Lane G mutation registry slice (IDs M300..M399).
//!
//! Owned by Lane G (Gemini). This file is the counterpart to
//! `mutation.rs` (Lane H, IDs M01..M299). The `all_mutants()` iterator in
//! `mutation.rs` chains the two slices so every consumer — the mutation
//! harness, the anti-dead-entry mechanism test — sees one unified registry.

use crate::mutation::MutantInfo;

/// Lane G registry slice. Initially empty; Lane G appends its M300..M399
/// entries here without ever editing `mutation.rs`.
pub const MUTANTS_G: &[MutantInfo] = &[];
