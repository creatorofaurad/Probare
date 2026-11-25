//! Hash-chained refinement composition and independent end-to-end verification.

use crate::refinement::RefinementProof;

/// A cryptographically chained refinement proof sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinementChain {
    pub steps: Vec<RefinementProof>,
    pub chain_hash: [u8; 32],
}

/// Build a refinement chain by folding `sha256(prev_hash || step.hash)` across all steps.
pub fn build_chain(steps: Vec<RefinementProof>) -> RefinementChain {
    let mut acc = [0u8; 32];
    for s in &steps {
        let mut input = Vec::with_capacity(64);
        input.extend_from_slice(&acc);
        input.extend_from_slice(&s.hash);
        acc = probare_core::sha256(&input);
    }
    RefinementChain {
        steps,
        chain_hash: acc,
    }
}

/// Independently verify a refinement chain:
/// every step's query must be well-formed (`(check-sat)`), must match its own SHA-256
/// commitment, and the chained digest must equal `c.chain_hash`.
pub fn verify_chain(c: &RefinementChain) -> bool {
    let mut acc = [0u8; 32];
    for s in &c.steps {
        if !s.query.contains("(check-sat)") {
            return false;
        }
        let recomputed_step = probare_core::sha256(s.query.as_bytes());
        if recomputed_step != s.hash {
            return false;
        }
        let mut input = Vec::with_capacity(64);
        input.extend_from_slice(&acc);
        input.extend_from_slice(&s.hash);
        acc = probare_core::sha256(&input);
    }
    acc == c.chain_hash
}
