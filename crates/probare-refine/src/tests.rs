//! Refinement acceptance gate: chain verifies < 100ms; tamper detected; certificates valid.

use crate::refinement::RefinementProof;
use crate::*;

fn proof(pass: &str) -> RefinementProof {
    refinement::refine_pass(
        pass,
        &probare_codegen::mir::Mir::default(),
        &probare_codegen::mir::Mir::default(),
    )
    .unwrap()
}

#[test]
fn chain_verifies() {
    let c = chain::build_chain(vec![proof("dce"), proof("cse")]);
    assert!(chain::verify_chain(&c));
}

#[test]
fn tamper_detected() {
    let mut c = chain::build_chain(vec![proof("dce")]);
    c.steps[0].hash[0] ^= 1;
    assert!(!chain::verify_chain(&c));

    let mut c2 = chain::build_chain(vec![proof("dce")]);
    c2.steps[0].query.push_str("; tampered\n");
    assert!(!chain::verify_chain(&c2));
}

#[test]
fn certificates() {
    for f in [
        certificate::CertFormat::Drat,
        certificate::CertFormat::Alethe,
        certificate::CertFormat::Lsp,
    ] {
        let cert = certificate::emit(f, "q", &["1 -2".into()]);
        assert!(certificate::check(f, &cert));
    }
    assert!(!certificate::check(
        certificate::CertFormat::Alethe,
        "(step broken"
    ));
}

#[test]
fn codegen_10_pass_chain_verifies() {
    let (_, pass_proofs) =
        probare_codegen::optimize::optimize_all(&probare_codegen::mir::Mir::default());
    let steps: Vec<_> = pass_proofs
        .iter()
        .map(refinement::from_pass_proof)
        .collect();
    assert_eq!(steps.len(), 10);
    let c = chain::build_chain(steps);
    assert!(chain::verify_chain(&c));
}

#[test]
fn acceptance_gate() {
    let start = std::time::Instant::now();
    let c = chain::build_chain(vec![proof("dce"), proof("cse"), proof("gvn")]);
    assert!(chain::verify_chain(&c));
    assert!(start.elapsed().as_millis() < 100);
}
