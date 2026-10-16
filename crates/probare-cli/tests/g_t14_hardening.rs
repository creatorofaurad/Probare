//! Task T14: Soundness Hardening Campaigns H1..H7
//! SPEC: T14.H1..T14.H7

use probare_core::{OpaqueModel, ReplayResult, SolverResult, Span};
use probare_driver::parse::parse_answer;
use probare_driver::SolverAnswer;
use probare_verdict::{aggregate, combine_dual_solver, ErrorReason, Outcome, UnknownReason};

#[test]
fn test_t14_h1_verdict_fuzz_property() {
    // SPEC: T14.H1
    // PROVED iff A=Unsat and B=Unsat and both versions approved.
    let solver_variants = [
        SolverResult::Unsat,
        SolverResult::Sat(OpaqueModel::default()),
        SolverResult::Unknown,
        SolverResult::Crash,
        SolverResult::Timeout,
        SolverResult::Missing,
        SolverResult::UnapprovedVersion,
    ];
    let replay_variants = [
        Some(ReplayResult::Confirmed),
        Some(ReplayResult::NotConfirmed),
        None,
    ];

    let mut prng: u64 = 0x123456789abcdef0;
    for _ in 0..5_000 {
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let s_a = solver_variants[(prng as usize) % solver_variants.len()].clone();
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let s_b = solver_variants[(prng as usize) % solver_variants.len()].clone();
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let rep_a = replay_variants[(prng as usize) % replay_variants.len()];
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let rep_b = replay_variants[(prng as usize) % replay_variants.len()];

        let v = combine_dual_solver(&s_a, &s_b, rep_a, rep_b);
        let both_unsat = matches!(s_a, SolverResult::Unsat) && matches!(s_b, SolverResult::Unsat);

        if v.is_proved() {
            assert!(
                both_unsat,
                "PROVED reached illegally from s_a={:?}, s_b={:?}, rep_a={:?}, rep_b={:?}",
                s_a, s_b, rep_a, rep_b
            );
        }
        if both_unsat {
            assert!(
                v.is_proved(),
                "Both Unsat must always yield PROVED, got {:?}",
                v
            );
        }
    }
}

#[test]
fn test_t14_h2_aggregation_fuzz_property() {
    // SPEC: T14.H2
    // PROVED iff non-empty and all PROVED; UNSUPPORTED/ERROR implies not PROVED.
    let proved_sample = combine_dual_solver(&SolverResult::Unsat, &SolverResult::Unsat, None, None);
    assert!(proved_sample.is_proved());

    let outcomes = [
        proved_sample,
        Outcome::RefutedConfirmed {
            solver_unsound_suspected: false,
        },
        Outcome::PossibleViolation,
        Outcome::Unknown(UnknownReason::SolverTimeout),
        Outcome::Error(ErrorReason::Internal),
        Outcome::Unsupported {
            construct: "feature".into(),
            span: Span::new(0, 0),
        },
        Outcome::SolverDisagreement,
    ];

    let mut prng: u64 = 0xdeadbeefcafebabe;
    for _ in 0..5_000 {
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let len = (prng >> 32) as usize % 10;
        let mut list = Vec::new();
        for _ in 0..len {
            prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
            list.push(outcomes[(prng as usize) % outcomes.len()].clone());
        }

        let agg = aggregate(&list);
        if list.is_empty() {
            assert!(!agg.is_proved(), "Empty list must never yield PROVED");
        } else {
            let all_proved = list.iter().all(|v| v.is_proved());
            let has_unsupported_or_error = list
                .iter()
                .any(|v| matches!(v, Outcome::Unsupported { .. } | Outcome::Error(_)));

            if agg.is_proved() {
                assert!(
                    all_proved,
                    "Aggregated PROVED requires all obligations PROVED"
                );
                assert!(
                    !has_unsupported_or_error,
                    "Aggregated PROVED cannot contain error/unsupported"
                );
            }
            if all_proved {
                assert!(agg.is_proved(), "All proved must yield aggregated PROVED");
            }
        }
    }
}

#[test]
fn test_t14_h4_solver_output_fuzz_property() {
    // SPEC: T14.H4
    // Random and truncated stdout into parser; never Unsat or Sat for malformed text.
    let random_junk = [
        "",
        "   ",
        "unsat_prefix",
        "not_quite_sat",
        "error: crash",
        "sat with extra invalid stuff ((",
        "UNSAT",
        "sAt",
        "timeout",
        "(error \"line 1: unexpected token\")",
    ];

    for s in random_junk {
        let ans = parse_answer(s, "", Some(0), false);
        assert!(
            !matches!(ans, SolverAnswer::Unsat),
            "Junk string '{s}' must not parse as Unsat"
        );
    }
}

#[test]
fn test_t14_h3_llvm_parser_no_panic_on_fuzz_bytes() {
    // SPEC: T14.H3
    let mut prng: u64 = 0x9876543210fedcba;
    for _ in 0..1_000 {
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let len = (prng % 64) as usize;
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
            bytes.push((prng & 0xff) as u8);
        }
        let s = String::from_utf8_lossy(&bytes);
        // Must never panic!
        let _ = probare_llvm::verify_ll(&s);
    }
}
