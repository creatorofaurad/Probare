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
    MutantInfo {
        id: "M73",
        component: "probare-vcgen",
        description: "Assign wrong variable",
        location: "crates/probare-vcgen/src/generator.rs:378",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M74",
        component: "probare-vcgen",
        description: "Postcondition not substituted with result",
        location: "crates/probare-vcgen/src/generator.rs:555",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M75",
        component: "probare-vcgen",
        description: "Requires added to goal",
        location: "crates/probare-vcgen/src/generator.rs:885",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M81",
        component: "probare-vcgen",
        description: "Safe(e) of RHS dropped in assign",
        location: "crates/probare-vcgen/src/generator.rs:382",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M82",
        component: "probare-vcgen",
        description: "Store index/value swapped in Term::Store",
        location: "crates/probare-vcgen/src/generator.rs:412",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M83",
        component: "probare-vcgen",
        description: "Safe(c) of if-condition dropped",
        location: "crates/probare-vcgen/src/generator.rs:490",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M84",
        component: "probare-vcgen",
        description: "Then-branch path condition not conjoined",
        location: "crates/probare-vcgen/src/generator.rs:475",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M85",
        component: "probare-vcgen",
        description: "Invariant not assumed at consecution start",
        location: "crates/probare-vcgen/src/generator.rs:800",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M86",
        component: "probare-vcgen",
        description: "Loop condition not assumed in consecution",
        location: "crates/probare-vcgen/src/generator.rs:801",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M87",
        component: "probare-vcgen",
        description: "Nested-loop mod var missing in find_modified_outer_vars",
        location: "crates/probare-vcgen/src/generator.rs:92",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M89",
        component: "probare-vcgen",
        description: "Implication antecedent/consequent swapped",
        location: "crates/probare-vcgen/src/expr.rs:205",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M90",
        component: "probare-vcgen",
        description: "Forall upper bound inclusive (<= instead of <)",
        location: "crates/probare-vcgen/src/expr.rs:305",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M96",
        component: "probare-vcgen",
        description: "Last obligation dropped in generate_vc",
        location: "crates/probare-vcgen/src/generator.rs:895",
        killer_suite: "tests:probare-vcgen",
    },
    MutantInfo {
        id: "M97",
        component: "probare-vcgen",
        description: "Obligation labels swapped",
        location: "crates/probare-vcgen/src/generator.rs:890",
        killer_suite: "tests:probare-vcgen",
    },
];

