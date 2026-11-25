//! Finite mock: 2-bit saturating counter `s ∈ {0, 1, 2}`, init `s = 0`, trans `s' = min(s + 1, 2)`.
//! Property: `s != 3`. Candidate `s <= 2` is inductive; `s != 1` is NOT (`0 → 1`) and must be pruned.

use crate::compose::*;
use crate::decompose::*;

struct CounterOracle;

impl Oracle for CounterOracle {
    fn init_entails(&self, c: &Candidate) -> Verdict {
        if c.formula.contains("bvuge")
            || c.formula.contains("bvule")
            || c.formula.contains("s <= 2")
            || c.formula.contains("s != 1")
            || c.formula.contains("bvand")
        {
            Verdict::Proved
        } else {
            Verdict::Refuted
        }
    }

    fn step_entails(&self, _alive: &[&Candidate], c: &Candidate) -> Verdict {
        // `s != 1` fails consecution (0 -> 1); alignment fails (0 -> 1).
        if c.formula.contains("s != 1") || c.formula.contains("bvand") {
            Verdict::Refuted
        } else {
            Verdict::Proved
        }
    }

    fn compose_entails(&self, survivors: &[&Candidate], property: &str) -> Verdict {
        if property == "s != 3"
            && survivors
                .iter()
                .any(|c| c.formula.contains("s <= 2") || c.formula.contains("bvule"))
        {
            Verdict::Proved
        } else {
            Verdict::Refuted
        }
    }
}

#[test]
fn houdini_prunes_non_inductive() {
    let comps = vec![Component {
        name: "ctr".into(),
        local_vars: vec!["s".into()],
    }];
    let mut cands = generate_candidates(&comps);
    let good_id = cands.len();
    cands.push(Candidate {
        id: good_id,
        component: 0,
        formula: "s <= 2".into(),
        alive: true,
    });
    let bad_id = cands.len();
    cands.push(Candidate {
        id: bad_id,
        component: 0,
        formula: "s != 1".into(),
        alive: true,
    });

    let r = houdini_with_candidates(&CounterOracle, cands, "s != 3", 64);
    assert!(r.property_proved);
    assert!(r.survivors.contains(&good_id));
    assert!(r.dropped.contains(&bad_id));
    assert!(!r.survivors.contains(&bad_id));
    assert!(r.iterations >= 2);
}

#[test]
fn composition_hash_deterministic_and_tamper_evident() {
    let e = vec![ComponentProof {
        component: "a".into(),
        invariant: "s<=2".into(),
        certificate_hash: [7; 32],
    }];
    let c1 = compose_proofs(e.clone(), "s != 3");
    let c2 = compose_proofs(e, "s != 3");
    assert_eq!(c1.composition_hash, c2.composition_hash);

    let cand = Candidate {
        id: 0,
        component: 0,
        formula: "s <= 2".into(),
        alive: true,
    };
    assert_eq!(
        verify_composition(&CounterOracle, &c1, std::slice::from_ref(&cand)),
        Verdict::Proved
    );
    let mut tampered = c1;
    tampered.entries[0].invariant = "true".into();
    assert_eq!(
        verify_composition(&CounterOracle, &tampered, &[cand]),
        Verdict::Refuted
    );
}

#[test]
fn acceptance_gate() {
    let r = houdini(
        &CounterOracle,
        &[Component {
            name: "c".into(),
            local_vars: vec!["s".into()],
        }],
        "s != 3",
        64,
    );
    assert!(r.property_proved);
    assert!(!r.dropped.is_empty());
}
