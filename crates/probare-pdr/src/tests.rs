//! Executable IC3/PDR gate over finite counter mocks (safe & buggy),
//! polynomial invariant synthesis, termination ranking, and CHC fallback.

use crate::pdr::*;

fn val(c: &Cube) -> u32 {
    let mut v = 0;
    for &(var, pol) in c {
        if pol {
            v |= 1 << var;
        }
    }
    v
}

fn cube_of(v: u32) -> Cube {
    vec![(0, v & 1 != 0), (1, v & 2 != 0)]
}

fn cube_matches_state(cube: &Cube, state: u32) -> bool {
    cube.iter().all(|&(var, pol)| ((state >> var) & 1 != 0) == pol)
}

/// Safe 2-bit saturating counter: `s ∈ {0,1,2,3}`, `Init: s = 0`,
/// `Trans: s < 2 => s + 1 else s`, `Bad: s == 3` (unreachable).
struct SafeCounterOracle;

impl SatOracle for SafeCounterOracle {
    fn sat_init(&self, c: &Cube) -> bool {
        cube_matches_state(c, 0)
    }

    fn sat_step(&self, frame: &[Cube], c: &Cube) -> Option<Cube> {
        for s in 0u32..4 {
            let sc = cube_of(s);
            if frame
                .iter()
                .any(|l| l.iter().all(|lit| sc.contains(lit)))
            {
                continue;
            }
            let ns = if s < 2 { s + 1 } else { s };
            if cube_matches_state(c, ns) {
                return Some(sc);
            }
        }
        None
    }

    fn sat_bad(&self, frame: &[Cube]) -> Option<Cube> {
        self.sat_step(frame, &cube_of(3))
    }
}

/// Buggy 2-bit counter: `0 -> 1 -> 2 -> 3 = Bad` (reachable in 3 steps).
struct BuggyCounterOracle;

impl SatOracle for BuggyCounterOracle {
    fn sat_init(&self, c: &Cube) -> bool {
        cube_matches_state(c, 0)
    }

    fn sat_step(&self, frame: &[Cube], c: &Cube) -> Option<Cube> {
        for s in 0u32..4 {
            let sc = cube_of(s);
            if frame
                .iter()
                .any(|l| l.iter().all(|lit| sc.contains(lit)))
            {
                continue;
            }
            let ns = if s < 3 { s + 1 } else { 3 };
            if cube_matches_state(c, ns) {
                return Some(sc);
            }
        }
        None
    }

    fn sat_bad(&self, frame: &[Cube]) -> Option<Cube> {
        self.sat_step(frame, &cube_of(3))
    }
}

#[test]
fn ic3_proves_safe_counter() {
    match ic3(&SafeCounterOracle, 16) {
        PdrResult::Proved { invariant } => {
            assert!(!invariant.is_empty());
            // Invariant must exclude Bad state s == 3.
            assert!(invariant.iter().any(|l| cube_matches_state(l, 3)));
            // Invariant must NOT exclude Init state s == 0.
            assert!(!invariant.iter().any(|l| cube_matches_state(l, 0)));
        }
        other => panic!("expected Proved, got {other:?}"),
    }
}

#[test]
fn ic3_refutes_reachable_bug() {
    match ic3(&BuggyCounterOracle, 16) {
        PdrResult::Refuted { counterexample } => {
            assert!(!counterexample.is_empty());
            assert_eq!(val(&counterexample[0]), 0);
        }
        other => panic!("expected Refuted, got {other:?}"),
    }
}

#[test]
fn polynomial_monomials_and_synthesis() {
    assert_eq!(crate::polynomial::monomials(2, 2).len(), 6);
    let r = crate::polynomial::synthesize(
        &["x".into(), "y".into()],
        "(= x 0)",
        "(= x_next (+ x 1))",
        &|q| {
            if q.contains("QF_NIA") {
                Some(vec![1, 0, 0])
            } else {
                None
            }
        },
    );
    assert!(matches!(r, crate::polynomial::PolyResult::Found { degree: 1, .. }));
}

#[test]
fn termination_linear_and_unknown() {
    let r = crate::termination::prove_termination(
        "(> x0 0)",
        "(= x0_next (- x0 1))",
        1,
        &|q| q.contains("(* 1 x0)"),
    );
    assert!(matches!(r, crate::termination::TermResult::Terminating(_)));

    let non_term = crate::termination::prove_termination("true", "(= x0_next x0)", 1, &|_| false);
    assert!(matches!(
        non_term,
        crate::termination::TermResult::MayNotTerminate { .. }
    ));
}

#[test]
fn chc_emission_and_fallback() {
    let h = crate::chc::emit_horn("Inv", "(= x 0)", "(= xp (+ x 1))", "(> x 0)", "(>= x 0)");
    assert!(h.contains("(set-logic HORN)"));
    assert!(matches!(
        crate::chc::parse_result("unsat"),
        crate::chc::ChcResult::Invariant(_)
    ));
    let fb = crate::chc::solve_with_fallback(
        &h,
        &|_| crate::chc::ChcResult::Timeout,
        &SafeCounterOracle,
    );
    assert!(matches!(fb, PdrResult::Proved { .. }));
}

#[test]
fn acceptance_gate() {
    assert!(matches!(
        ic3(&SafeCounterOracle, 16),
        PdrResult::Proved { .. }
    ));
}
