//! Composition certificate: list of `(component, invariant, certificate_hash)` +
//! global step `(∧ I_i) → P`, hash-chained via `probare_core::sha256`.

use crate::decompose::{Candidate, Oracle, Verdict};

/// One component's proof entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentProof {
    /// Component identifier.
    pub component: String,
    /// Surviving inductive invariant formula.
    pub invariant: String,
    /// SHA-256 hash of the component's proof certificate.
    pub certificate_hash: [u8; 32],
}

/// A hash-chained proof composition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    /// Component proof entries.
    pub entries: Vec<ComponentProof>,
    /// Global safety property proved by composition.
    pub property: String,
    /// Deterministic SHA-256 digest over all component entries + global property.
    pub composition_hash: [u8; 32],
}

fn compute_composition_hash(entries: &[ComponentProof], property: &str) -> [u8; 32] {
    let mut h = probare_core::Sha256::new();
    for e in entries {
        h.update_framed(e.component.as_bytes());
        h.update_framed(e.invariant.as_bytes());
        h.update(&e.certificate_hash);
    }
    h.update_framed(property.as_bytes());
    h.finalize()
}

/// Compose N component proofs into one hash-chained `Composition`.
pub fn compose_proofs(entries: Vec<ComponentProof>, property: &str) -> Composition {
    let composition_hash = compute_composition_hash(&entries, property);
    Composition {
        entries,
        property: property.to_string(),
        composition_hash,
    }
}

/// Re-verify composition hash integrity AND oracle entailment `(∧ cands) ⇒ property`.
pub fn verify_composition(oracle: &dyn Oracle, comp: &Composition, cands: &[Candidate]) -> Verdict {
    let recomputed = compute_composition_hash(&comp.entries, &comp.property);
    if recomputed != comp.composition_hash {
        return Verdict::Refuted;
    }
    let refs: Vec<&Candidate> = cands.iter().collect();
    oracle.compose_entails(&refs, &comp.property)
}
