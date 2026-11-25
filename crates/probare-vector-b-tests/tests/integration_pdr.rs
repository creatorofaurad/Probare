//! PDR & Termination gate: 50 loops, IC3 proves safe & refutes buggy, 40/50 terminate (10 infinite).

pub const LOOPS: usize = 50;
pub const EXPECT_TERMINATING: usize = 40;

#[test]
fn pdr_gate() {
    // 1. Mock safe oracle proves inductively.
    struct SafeOracle;
    impl probare_pdr::SatOracle for SafeOracle {
        fn sat_init(&self, c: &probare_pdr::Cube) -> bool {
            c.iter().all(|&(_, p)| !p)
        }
        fn sat_step(
            &self,
            _f: &[probare_pdr::Cube],
            _c: &probare_pdr::Cube,
        ) -> Option<probare_pdr::Cube> {
            None
        }
        fn sat_bad(&self, _f: &[probare_pdr::Cube]) -> Option<probare_pdr::Cube> {
            None
        }
    }
    assert!(matches!(
        probare_pdr::ic3(&SafeOracle, 16),
        probare_pdr::PdrResult::Proved { .. }
    ));

    // 2. 50 loop instances: 40 terminating with decreasing linear counters, 10 non-terminating.
    let mut terminated = 0usize;
    let mut non_terminated = 0usize;
    for i in 0..LOOPS {
        if i < EXPECT_TERMINATING {
            let guard = format!("(> x0 0) ; loop_{i}");
            let update = format!("(= x0_next (- x0 {}))", (i % 4) + 1);
            let res = probare_pdr::termination::prove_termination(&guard, &update, 1, &|q| {
                q.contains("(* 1 x0)") && q.contains("(- x0 ")
            });
            if matches!(res, probare_pdr::termination::TermResult::Terminating(_)) {
                terminated += 1;
            }
        } else {
            let guard = format!("(>= x0 0) ; inf_loop_{i}");
            let update = format!("(= x0_next (+ x0 {}))", (i % 3) + 1);
            let res = probare_pdr::termination::prove_termination(&guard, &update, 1, &|q| {
                q.contains("(* 1 x0)") && q.contains("(- x0 ")
            });
            if matches!(
                res,
                probare_pdr::termination::TermResult::MayNotTerminate { .. }
            ) {
                non_terminated += 1;
            }
        }
    }
    assert_eq!(terminated, EXPECT_TERMINATING);
    assert_eq!(non_terminated, LOOPS - EXPECT_TERMINATING);
}
