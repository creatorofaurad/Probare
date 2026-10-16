//! Lane G mutation registry slice (IDs M300..M399).
//!
//! Owned by Lane G (Gemini). This file is the counterpart to
//! `mutation.rs` (Lane H, IDs M01..M299). The `all_mutants()` iterator in
//! `mutation.rs` chains the two slices so every consumer — the mutation
//! harness, the anti-dead-entry mechanism test — sees one unified registry.

use crate::mutation::MutantInfo;

/// Lane G registry slice.
pub const MUTANTS_G: &[MutantInfo] = &[
    MutantInfo {
        id: "M98",
        component: "probare-verdict",
        description: "Missing or Unapproved check moved after Unsat/Unsat",
        location: "crates/probare-verdict/src/lib.rs:270",
        killer_suite: "tests:probare-verdict",
    },
    MutantInfo {
        id: "M99",
        component: "probare-verdict",
        description: "Verdict UNKNOWN > POSSIBLE_VIOLATION in aggregate",
        location: "crates/probare-verdict/src/lib.rs:415",
        killer_suite: "tests:probare-verdict",
    },
    MutantInfo {
        id: "M100",
        component: "probare-verdict",
        description: "Verdict empty obligation list PROVED",
        location: "crates/probare-verdict/src/lib.rs:382",
        killer_suite: "tests:probare-verdict",
    },
    MutantInfo {
        id: "M101",
        component: "probare-driver",
        description: "Driver accepts unsat anywhere in output",
        location: "crates/probare-driver/src/parse.rs:67",
        killer_suite: "tests:probare-driver",
    },
    MutantInfo {
        id: "M102",
        component: "probare-driver",
        description: "Driver timeout mapped to Unsat",
        location: "crates/probare-driver/src/parse.rs:57",
        killer_suite: "tests:probare-driver",
    },
    MutantInfo {
        id: "M103",
        component: "probare-driver",
        description: "Driver version check uses empty substring",
        location: "crates/probare-driver/src/manifest.rs:25",
        killer_suite: "tests:probare-driver",
    },
];

