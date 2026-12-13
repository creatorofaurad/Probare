//! Lane G integration and oracle tests for Task T6 (label hygiene).
//! SPEC: T6.R001..T6.R009

#![allow(clippy::unwrap_used, clippy::expect_used)]

use probare_llvm::labels::{sort_and_verify_unique_labels, LabelError};

#[derive(Clone, Debug, PartialEq, Eq)]
struct FakeObligation {
    label: String,
    pc: String,
    def: String,
}

#[test]
fn test_t6_uniqueness_and_lexicographic_ordering() {
    // SPEC: T6.R003, T6.R006, T6.R007
    let mut obs = vec![
        FakeObligation {
            label: "f:entry:3:SubNsw".into(),
            pc: "true".into(),
            def: "x > 0".into(),
        },
        FakeObligation {
            label: "f:entry:1:AddNsw".into(),
            pc: "true".into(),
            def: "x < 10".into(),
        },
        FakeObligation {
            label: "f:entry:2:DivZero".into(),
            pc: "true".into(),
            def: "y != 0".into(),
        },
    ];

    sort_and_verify_unique_labels(&mut obs, |o| &o.label)
        .expect("sort_and_verify_unique_labels failed");

    assert_eq!(obs[0].label, "f:entry:1:AddNsw");
    assert_eq!(obs[1].label, "f:entry:2:DivZero");
    assert_eq!(obs[2].label, "f:entry:3:SubNsw");
}

#[test]
fn test_t6_collision_returns_error_never_silent_rename() {
    // SPEC: T6.R002, T6.R009
    let mut obs = vec![
        FakeObligation {
            label: "f:entry:1:AddNsw".into(),
            pc: "true".into(),
            def: "x < 10".into(),
        },
        FakeObligation {
            label: "f:entry:1:AddNsw".into(),
            pc: "true".into(),
            def: "x < 10".into(),
        },
    ];

    let err = sort_and_verify_unique_labels(&mut obs, |o| &o.label);
    assert_eq!(
        err,
        Err(LabelError::DuplicateLabel("f:entry:1:AddNsw".into()))
    );
}

#[test]
fn test_t6_identical_formulas_at_different_labels_both_kept() {
    // SPEC: T6.R004
    // Two obligations with identical (PC, Def) formula at different labels are both kept
    let mut obs = vec![
        FakeObligation {
            label: "f:entry:2:AddNsw".into(),
            pc: "true".into(),
            def: "x < 10".into(),
        },
        FakeObligation {
            label: "f:entry:1:AddNsw".into(),
            pc: "true".into(),
            def: "x < 10".into(),
        },
    ];

    sort_and_verify_unique_labels(&mut obs, |o| &o.label)
        .expect("sort_and_verify_unique_labels failed");

    assert_eq!(obs.len(), 2, "Both obligations must be preserved");
    assert_eq!(obs[0].label, "f:entry:1:AddNsw");
    assert_eq!(obs[1].label, "f:entry:2:AddNsw");
    assert_eq!(obs[0].def, obs[1].def);
}

#[test]
fn test_t6_empty_label_fails() {
    // SPEC: T6.R008
    let mut obs = vec![FakeObligation {
        label: "".into(),
        pc: "true".into(),
        def: "x < 10".into(),
    }];

    let err = sort_and_verify_unique_labels(&mut obs, |o| &o.label);
    assert_eq!(err, Err(LabelError::EmptyLabel));
}
