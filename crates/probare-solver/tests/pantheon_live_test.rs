//! Live integration test suite for the Pantheon multi-solver consensus bridge.

use probare_solver::{verify_with_pantheon, ConsensusVerdict, SolverId};

#[tokio::test]
async fn test_omni_consensus_pantheon_sat_refutation() {
    // SMT-LIB2 formula with an intentional invariant violation (SAT):
    // x != y can easily be satisfied by any model
    let smt_script = b"(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(assert (bvult x #x0000000a))\n(check-sat)\n";

    let res = verify_with_pantheon(smt_script).await;
    println!("Pantheon Live Result: {:?}", res);

    assert_eq!(res.verdict, ConsensusVerdict::Vulnerable);
    // At least Bitwuzla or Z3 should have reported SAT
    assert!(res.did_solver_find_bug(SolverId::Bitwuzla) || res.did_solver_find_bug(SolverId::Z3));
}

#[tokio::test]
async fn test_omni_consensus_pantheon_unsat_proof() {
    // SMT-LIB2 formula that is provably UNSAT:
    // x < 5 AND x > 10
    let smt_script = b"(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(assert (bvult x #x00000005))\n(assert (bvugt x #x0000000a))\n(check-sat)\n";

    let res = verify_with_pantheon(smt_script).await;
    println!("Pantheon Live Result (UNSAT): {:?}", res);

    assert_eq!(res.verdict, ConsensusVerdict::Safe);
    assert_eq!(res.solver_matrix, 0);
}
