//! Lane G mutation registry slice (IDs M300..M399).
//!
//! Owned by Lane G (Gemini).

use crate::mutation::MutantInfo;

/// Lane G registry slice.
pub const MUTANTS_G: &[MutantInfo] = &[
    // T13 mutant
    MutantInfo {
        id: "M300",
        component: "probare-evidence",
        description: "evidence: skip writing results.json during export",
        location: "crates/probare-evidence/src/lib.rs:135",
        killer_suite: "tests:probare-cli",
    },
    // T10 mutant
    MutantInfo {
        id: "M301",
        component: "probare-assume",
        description: "assume: bypass min > max range check",
        location: "crates/probare-assume/src/lib.rs:245",
        killer_suite: "tests:probare-cli",
    },
];
