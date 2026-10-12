//! Gate 3 Mutation Test Suite across showcase verification cases.
//!
//! Invariant (spec section 10):
//! Every golden showcase program must produce `Proved`.
//! Every mutant must produce non-`Proved` (`Refuted`, `Unknown`, or `Error`).
//! A mutant producing `Proved` is a FATAL unsoundness bug.

use probare_cli::{verify_source, PipelineConfig};
use probare_verdict::Outcome;

struct MutantCase {
    name: &'static str,
    category: &'static str,
    source: &'static str,
}

fn assert_proved(name: &str, source: &str) {
    let config = PipelineConfig::default();
    let report = match verify_source(source, &config) {
        Ok(r) => r,
        Err(e) => panic!("Showcase golden case '{name}' failed to parse/check: {e:?}"),
    };

    assert!(
        report.outcome.is_proved(),
        "FATAL: Golden showcase case '{name}' must be Proved, got: {:?}",
        report.outcome
    );
}

fn assert_mutant_rejected(case: &MutantCase) {
    let config = PipelineConfig::default();
    let report_res = verify_source(case.source, &config);

    match report_res {
        Ok(report) => {
            if report.outcome.is_proved() {
                panic!(
                    "FATAL UNSOUNDNESS: Mutant '{}' [{}] was PROVED! Source:\n{}",
                    case.name, case.category, case.source
                );
            }
            assert!(
                matches!(
                    report.outcome,
                    Outcome::RefutedConfirmed { .. }
                        | Outcome::Refuted
                        | Outcome::PossibleViolation
                        | Outcome::Unknown(_)
                        | Outcome::Error(_)
                ),
                "Mutant '{}' [{}] produced unexpected outcome: {:?}",
                case.name,
                case.category,
                report.outcome
            );
        }
        Err(_) => {
            // Static semantic rejection (e.g. type error or syntax error from mutation) is non-Proved.
        }
    }
}

// -----------------------------------------------------------------------------
// 1. Checked Addition
// -----------------------------------------------------------------------------
const GOLDEN_CHECKED_ADD: &str = r#"
fn checked_add(a: u8, b: u8) -> u8
requires a <= 120;
requires b <= 120;
ensures result == a + b;
{
    return a + b;
}
"#;

const MUTANTS_CHECKED_ADD: &[MutantCase] = &[
    MutantCase {
        name: "checked_add:drop_b_guard",
        category: "weaken_precondition",
        source: r#"
fn checked_add(a: u8, b: u8) -> u8
requires a <= 120;
ensures result == a + b;
{
    return a + b;
}
"#,
    },
    MutantCase {
        name: "checked_add:weaken_guard_overflow",
        category: "weaken_precondition",
        source: r#"
fn checked_add(a: u8, b: u8) -> u8
requires a <= 200;
requires b <= 200;
ensures result == a + b;
{
    return a + b;
}
"#,
    },
    MutantCase {
        name: "checked_add:strengthen_postcondition",
        category: "strengthen_postcondition",
        source: r#"
fn checked_add(a: u8, b: u8) -> u8
requires a <= 120;
requires b <= 120;
ensures result == a + b + 1;
{
    return a + b;
}
"#,
    },
    MutantCase {
        name: "checked_add:wrong_return_operand",
        category: "boundary_mutation",
        source: r#"
fn checked_add(a: u8, b: u8) -> u8
requires a <= 120;
requires b <= 120;
ensures result == a + b;
{
    return a;
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 2. Checked Multiplication
// -----------------------------------------------------------------------------
const GOLDEN_CHECKED_MUL: &str = r#"
fn checked_mul(a: u8, b: u8) -> u8
requires a <= 15;
requires b <= 15;
ensures result == a * b;
{
    return a * b;
}
"#;

const MUTANTS_CHECKED_MUL: &[MutantCase] = &[
    MutantCase {
        name: "checked_mul:weaken_precondition_overflow",
        category: "weaken_precondition",
        source: r#"
fn checked_mul(a: u8, b: u8) -> u8
requires a <= 20;
requires b <= 20;
ensures result == a * b;
{
    return a * b;
}
"#,
    },
    MutantCase {
        name: "checked_mul:drop_a_guard",
        category: "weaken_precondition",
        source: r#"
fn checked_mul(a: u8, b: u8) -> u8
requires b <= 15;
ensures result == a * b;
{
    return a * b;
}
"#,
    },
    MutantCase {
        name: "checked_mul:strengthen_postcondition_strictly_positive",
        category: "strengthen_postcondition",
        source: r#"
fn checked_mul(a: u8, b: u8) -> u8
requires a <= 15;
requires b <= 15;
ensures result > 0;
{
    return a * b;
}
"#,
    },
    MutantCase {
        name: "checked_mul:operator_swap_to_add",
        category: "boundary_mutation",
        source: r#"
fn checked_mul(a: u8, b: u8) -> u8
requires a <= 15;
requires b <= 15;
ensures result == a * b;
{
    return a + b;
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 3. Absolute Value
// -----------------------------------------------------------------------------
const GOLDEN_ABS: &str = r#"
fn abs_val(x: i8) -> i8
requires x > -128;
ensures result >= 0;
{
    if x < 0 {
        return -x;
    } else {
        return x;
    }
}
"#;

const MUTANTS_ABS: &[MutantCase] = &[
    MutantCase {
        name: "abs:drop_i8_min_guard",
        category: "weaken_precondition",
        source: r#"
fn abs_val(x: i8) -> i8
ensures result >= 0;
{
    if x < 0 {
        return -x;
    } else {
        return x;
    }
}
"#,
    },
    MutantCase {
        name: "abs:off_by_one_guard",
        category: "off_by_one",
        source: r#"
fn abs_val(x: i8) -> i8
requires x >= -128;
ensures result >= 0;
{
    if x < 0 {
        return -x;
    } else {
        return x;
    }
}
"#,
    },
    MutantCase {
        name: "abs:strengthen_postcondition_positive",
        category: "strengthen_postcondition",
        source: r#"
fn abs_val(x: i8) -> i8
requires x > -128;
ensures result > 0;
{
    if x < 0 {
        return -x;
    } else {
        return x;
    }
}
"#,
    },
    MutantCase {
        name: "abs:inverted_branch_condition",
        category: "boundary_mutation",
        source: r#"
fn abs_val(x: i8) -> i8
requires x > -128;
ensures result >= 0;
{
    if x > 0 {
        return -x;
    } else {
        return x;
    }
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 4. Min and Max
// -----------------------------------------------------------------------------
const GOLDEN_MIN_MAX: &str = r#"
fn min_val(a: i8, b: i8) -> i8
ensures result <= a;
ensures result <= b;
ensures result == a || result == b;
{
    if a < b {
        return a;
    } else {
        return b;
    }
}

fn max_val(a: i8, b: i8) -> i8
ensures result >= a;
ensures result >= b;
ensures result == a || result == b;
{
    if a > b {
        return a;
    } else {
        return b;
    }
}
"#;

const MUTANTS_MIN_MAX: &[MutantCase] = &[
    MutantCase {
        name: "min:inverted_comparison",
        category: "boundary_mutation",
        source: r#"
fn min_val(a: i8, b: i8) -> i8
ensures result <= a;
ensures result <= b;
ensures result == a || result == b;
{
    if a > b {
        return a;
    } else {
        return b;
    }
}
"#,
    },
    MutantCase {
        name: "min:strengthen_postcondition_strict",
        category: "strengthen_postcondition",
        source: r#"
fn min_val(a: i8, b: i8) -> i8
ensures result < a;
ensures result <= b;
{
    if a < b {
        return a;
    } else {
        return b;
    }
}
"#,
    },
    MutantCase {
        name: "max:inverted_return_branches",
        category: "boundary_mutation",
        source: r#"
fn max_val(a: i8, b: i8) -> i8
ensures result >= a;
ensures result >= b;
ensures result == a || result == b;
{
    if a > b {
        return b;
    } else {
        return a;
    }
}
"#,
    },
    MutantCase {
        name: "max:constant_return",
        category: "boundary_mutation",
        source: r#"
fn max_val(a: i8, b: i8) -> i8
ensures result >= a;
ensures result >= b;
ensures result == a || result == b;
{
    return 0;
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 5. Ring Buffer Index Arithmetic
// -----------------------------------------------------------------------------
const GOLDEN_RING_BUFFER: &str = r#"
fn ring_next(head: u8, cap: u8) -> u8
requires cap > 0;
requires cap <= 128;
requires head < cap;
ensures result < cap;
{
    if head + 1 == cap {
        return 0;
    } else {
        return head + 1;
    }
}
"#;

const MUTANTS_RING_BUFFER: &[MutantCase] = &[
    MutantCase {
        name: "ring_next:weaken_head_guard_to_le",
        category: "weaken_precondition",
        source: r#"
fn ring_next(head: u8, cap: u8) -> u8
requires cap > 0;
requires cap <= 128;
requires head <= cap;
ensures result < cap;
{
    if head + 1 == cap {
        return 0;
    } else {
        return head + 1;
    }
}
"#,
    },
    MutantCase {
        name: "ring_next:drop_head_in_bounds_guard",
        category: "weaken_precondition",
        source: r#"
fn ring_next(head: u8, cap: u8) -> u8
requires cap > 0;
requires cap <= 128;
ensures result < cap;
{
    if head + 1 == cap {
        return 0;
    } else {
        return head + 1;
    }
}
"#,
    },
    MutantCase {
        name: "ring_next:off_by_one_wrap_check",
        category: "off_by_one",
        source: r#"
fn ring_next(head: u8, cap: u8) -> u8
requires cap > 0;
requires cap <= 128;
requires head < cap;
ensures result < cap;
{
    if head == cap {
        return 0;
    } else {
        return head + 1;
    }
}
"#,
    },
    MutantCase {
        name: "ring_next:strengthen_postcondition_nonzero",
        category: "strengthen_postcondition",
        source: r#"
fn ring_next(head: u8, cap: u8) -> u8
requires cap > 0;
requires cap <= 128;
requires head < cap;
ensures result > 0;
{
    if head + 1 == cap {
        return 0;
    } else {
        return head + 1;
    }
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 6. Array Sum with Overflow Guard
// -----------------------------------------------------------------------------
const GOLDEN_ARRAY_SUM: &str = r#"
fn array_sum(arr: [u8; 2]) -> u8
requires arr[0] <= 100;
requires arr[1] <= 100;
ensures result == arr[0] + arr[1];
{
    return arr[0] + arr[1];
}
"#;

const MUTANTS_ARRAY_SUM: &[MutantCase] = &[
    MutantCase {
        name: "array_sum:drop_arr0_guard",
        category: "weaken_precondition",
        source: r#"
fn array_sum(arr: [u8; 2]) -> u8
requires arr[1] <= 100;
ensures result == arr[0] + arr[1];
{
    return arr[0] + arr[1];
}
"#,
    },
    MutantCase {
        name: "array_sum:weaken_guard_allowing_overflow",
        category: "weaken_precondition",
        source: r#"
fn array_sum(arr: [u8; 2]) -> u8
requires arr[0] <= 200;
requires arr[1] <= 200;
ensures result == arr[0] + arr[1];
{
    return arr[0] + arr[1];
}
"#,
    },
    MutantCase {
        name: "array_sum:strengthen_postcondition",
        category: "strengthen_postcondition",
        source: r#"
fn array_sum(arr: [u8; 2]) -> u8
requires arr[0] <= 100;
requires arr[1] <= 100;
ensures result == arr[0] + arr[1] + 1;
{
    return arr[0] + arr[1];
}
"#,
    },
    MutantCase {
        name: "array_sum:wrong_indexed_operand",
        category: "boundary_mutation",
        source: r#"
fn array_sum(arr: [u8; 2]) -> u8
requires arr[0] <= 100;
requires arr[1] <= 100;
ensures result == arr[0] + arr[1];
{
    return arr[0] + arr[0];
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 7. Binary Search
// -----------------------------------------------------------------------------
const GOLDEN_BINARY_SEARCH: &str = r#"
fn binary_search_mid(low: i8, high: i8) -> i8
requires low >= 0;
requires low <= high;
ensures result >= low;
ensures result <= high;
{
    return low + (high - low) / 2;
}
"#;

const MUTANTS_BINARY_SEARCH: &[MutantCase] = &[
    MutantCase {
        name: "bsearch:classic_bloch_overflow",
        category: "boundary_mutation",
        source: r#"
fn binary_search_mid(low: i8, high: i8) -> i8
requires low >= 0;
requires low <= high;
ensures result >= low;
ensures result <= high;
{
    return (low + high) / 2;
}
"#,
    },
    MutantCase {
        name: "bsearch:drop_ordered_bounds_guard",
        category: "weaken_precondition",
        source: r#"
fn binary_search_mid(low: i8, high: i8) -> i8
requires low >= 0;
ensures result >= low;
ensures result <= high;
{
    return low + (high - low) / 2;
}
"#,
    },
    MutantCase {
        name: "bsearch:off_by_one_mid",
        category: "off_by_one",
        source: r#"
fn binary_search_mid(low: i8, high: i8) -> i8
requires low >= 0;
requires low <= high;
ensures result >= low;
ensures result <= high;
{
    return low + (high - low) / 2 + 1;
}
"#,
    },
    MutantCase {
        name: "bsearch:strengthen_postcondition_strict",
        category: "strengthen_postcondition",
        source: r#"
fn binary_search_mid(low: i8, high: i8) -> i8
requires low >= 0;
requires low <= high;
ensures result > low;
ensures result <= high;
{
    return low + (high - low) / 2;
}
"#,
    },
];

// -----------------------------------------------------------------------------
// 8. Insertion Sort
// -----------------------------------------------------------------------------
const GOLDEN_INSERTION_SORT: &str = r#"
fn sort_pair(arr: [i8; 2]) -> [i8; 2]
ensures result[0] <= result[1];
ensures (result[0] == arr[0] && result[1] == arr[1]) || (result[0] == arr[1] && result[1] == arr[0]);
{
    let mut out: [i8; 2] = arr;
    if arr[0] > arr[1] {
        out[0] = arr[1];
        out[1] = arr[0];
        return out;
    } else {
        return out;
    }
}
"#;

const MUTANTS_INSERTION_SORT: &[MutantCase] = &[
    MutantCase {
        name: "sort_pair:inverted_comparison",
        category: "boundary_mutation",
        source: r#"
fn sort_pair(arr: [i8; 2]) -> [i8; 2]
ensures result[0] <= result[1];
ensures (result[0] == arr[0] && result[1] == arr[1]) || (result[0] == arr[1] && result[1] == arr[0]);
{
    let mut out: [i8; 2] = arr;
    if arr[0] < arr[1] {
        out[0] = arr[1];
        out[1] = arr[0];
        return out;
    } else {
        return out;
    }
}
"#,
    },
    MutantCase {
        name: "sort_pair:strengthen_postcondition_strict",
        category: "strengthen_postcondition",
        source: r#"
fn sort_pair(arr: [i8; 2]) -> [i8; 2]
ensures result[0] < result[1];
{
    let mut out: [i8; 2] = arr;
    if arr[0] > arr[1] {
        out[0] = arr[1];
        out[1] = arr[0];
        return out;
    } else {
        return out;
    }
}
"#,
    },
    MutantCase {
        name: "sort_pair:omitted_swap",
        category: "boundary_mutation",
        source: r#"
fn sort_pair(arr: [i8; 2]) -> [i8; 2]
ensures result[0] <= result[1];
ensures (result[0] == arr[0] && result[1] == arr[1]) || (result[0] == arr[1] && result[1] == arr[0]);
{
    return arr;
}
"#,
    },
    MutantCase {
        name: "sort_pair:element_corruption",
        category: "boundary_mutation",
        source: r#"
fn sort_pair(arr: [i8; 2]) -> [i8; 2]
ensures result[0] <= result[1];
ensures (result[0] == arr[0] && result[1] == arr[1]) || (result[0] == arr[1] && result[1] == arr[0]);
{
    let mut out: [i8; 2] = arr;
    out[0] = arr[0];
    out[1] = arr[0];
    return out;
}
"#,
    },
];

// -----------------------------------------------------------------------------
// Test Runner
// -----------------------------------------------------------------------------

#[test]
fn test_gate3_showcase_golden_cases_all_prove() {
    if !probare_driver::is_available("z3") || !probare_driver::is_available("cvc5") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/dev/stderr") {
            let _ = writeln!(f, "SKIPPED: z3 and cvc5 not installed; Gate 3 showcase results are vacuous without real solvers");
        }
        println!("SKIPPED: z3 and cvc5 not installed; Gate 3 showcase results are vacuous without real solvers");
        return;
    }
    assert_proved("checked_add", GOLDEN_CHECKED_ADD);
    assert_proved("checked_mul", GOLDEN_CHECKED_MUL);
    assert_proved("abs", GOLDEN_ABS);
    assert_proved("min_max", GOLDEN_MIN_MAX);
    assert_proved("ring_buffer", GOLDEN_RING_BUFFER);
    assert_proved("array_sum", GOLDEN_ARRAY_SUM);
    assert_proved("binary_search", GOLDEN_BINARY_SEARCH);
    assert_proved("insertion_sort", GOLDEN_INSERTION_SORT);
}

#[test]
fn test_gate3_showcase_mutants_all_rejected_never_proved() {
    let all_mutants = [
        MUTANTS_CHECKED_ADD,
        MUTANTS_CHECKED_MUL,
        MUTANTS_ABS,
        MUTANTS_MIN_MAX,
        MUTANTS_RING_BUFFER,
        MUTANTS_ARRAY_SUM,
        MUTANTS_BINARY_SEARCH,
        MUTANTS_INSERTION_SORT,
    ];

    let mut total_mutants = 0;
    for mutant_group in &all_mutants {
        for mutant in *mutant_group {
            assert_mutant_rejected(mutant);
            total_mutants += 1;
        }
    }

    assert_eq!(total_mutants, 32, "must verify all 32 mutation cases");
}
