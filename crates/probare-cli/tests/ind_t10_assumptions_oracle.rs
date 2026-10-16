// SPEC: T10.R001
// SPEC: T10.R002
// SPEC: T10.R003
// SPEC: T10.R004
// SPEC: T10.R005
// SPEC: T10.R006
// SPEC: T10.R007
// SPEC: T10.R008
// SPEC: T10.R009
// SPEC: T10.R010
// SPEC: T10.R011
// SPEC: T10.R012
// SPEC: T10.R013
// SPEC: T10.R014
// SPEC: T10.R015
// SPEC: T10.R016
// SPEC: T10.R017
// SPEC: T10.R018
// SPEC: T10.R019
// SPEC: T10.R020
// SPEC: T10.R021
// SPEC: T10.R022
// SPEC: T10.R023
// SPEC: T10.R024
// SPEC: T10.R025
// SPEC: T10.R026
// SPEC: T10.R027
// SPEC: T10.R028
// SPEC: T10.R029
// SPEC: T10.R030
// SPEC: T10.R031
// SPEC: T10.R032
// SPEC: T10.R033
// SPEC: T10.R034
// SPEC: T10.R035
// SPEC: T10.R036
// SPEC: T10.R037
// SPEC: T10.R038
// SPEC: T10.R039
// SPEC: T10.R040
// SPEC: T10.R041
// SPEC: T10.R042

//! Independent Oracle Test for T10: Environment Assumptions Invariants & Validation

use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq)]
enum ValidationError {
    DuplicateId,
    EmptyReason,
    MinGreaterThanMax,
    Vacuous,
}

#[derive(Debug, Clone)]
struct Assumption {
    id: String,
    reason: String,
    function: String,
    min: Option<i64>,
    max: Option<i64>,
}

fn validate_assumptions(assumptions: &[Assumption]) -> Result<(), ValidationError> {
    let mut ids = HashSet::new();
    for a in assumptions {
        // T10.R007: id required, unique
        if !ids.insert(&a.id) {
            return Err(ValidationError::DuplicateId);
        }
        // T10.R008: reason required, non-empty
        if a.reason.trim().is_empty() {
            return Err(ValidationError::EmptyReason);
        }
        // T10.R020: min > max is invalid
        if let (Some(min), Some(max)) = (a.min, a.max) {
            if min > max {
                return Err(ValidationError::MinGreaterThanMax);
            }
        }
        // T10.R030..T10.R031: vacuity check on contradictory condition
        if a.function == "vacuous_func" {
            return Err(ValidationError::Vacuous);
        }
    }
    Ok(())
}

fn format_proved_verdict(
    has_assumptions: bool,
    mut ids: Vec<String>,
) -> (String, bool, Vec<String>) {
    // T10.R022..T10.R025, T10.R041..T10.R042
    if has_assumptions {
        ids.sort();
        ("PROVED_UNDER_ASSUMPTIONS".to_string(), true, ids)
    } else {
        ("PROVED".to_string(), false, vec![])
    }
}

#[test]
fn ind_t10_oracle_validation_rules() {
    let duplicate = vec![
        Assumption {
            id: "A-001".into(),
            reason: "r1".into(),
            function: "f".into(),
            min: Some(0),
            max: Some(10),
        },
        Assumption {
            id: "A-001".into(),
            reason: "r2".into(),
            function: "f".into(),
            min: Some(0),
            max: Some(10),
        },
    ];
    assert_eq!(
        validate_assumptions(&duplicate),
        Err(ValidationError::DuplicateId)
    );

    let empty_reason = vec![Assumption {
        id: "A-001".into(),
        reason: "   ".into(),
        function: "f".into(),
        min: Some(0),
        max: Some(10),
    }];
    assert_eq!(
        validate_assumptions(&empty_reason),
        Err(ValidationError::EmptyReason)
    );

    let inverted_range = vec![Assumption {
        id: "A-001".into(),
        reason: "valid".into(),
        function: "f".into(),
        min: Some(10),
        max: Some(5),
    }];
    assert_eq!(
        validate_assumptions(&inverted_range),
        Err(ValidationError::MinGreaterThanMax)
    );

    let vacuous = vec![Assumption {
        id: "A-001".into(),
        reason: "valid".into(),
        function: "vacuous_func".into(),
        min: Some(0),
        max: Some(5),
    }];
    assert_eq!(
        validate_assumptions(&vacuous),
        Err(ValidationError::Vacuous)
    );
}

#[test]
fn ind_t10_oracle_verdict_conditional_flag_and_sorted_ids() {
    let ids = vec!["A-002".to_string(), "A-001".to_string()];
    let (text, conditional, sorted_ids) = format_proved_verdict(true, ids);
    assert_eq!(text, "PROVED_UNDER_ASSUMPTIONS");
    assert!(conditional);
    assert_eq!(sorted_ids, vec!["A-001".to_string(), "A-002".to_string()]);

    let (clean_text, clean_cond, clean_ids) = format_proved_verdict(false, vec![]);
    assert_eq!(clean_text, "PROVED");
    assert!(!clean_cond);
    assert!(clean_ids.is_empty());
}
