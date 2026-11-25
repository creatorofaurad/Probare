//! Phase 10 acceptance gate: refinement-chain, ISA/CFG, policy, and `.pch` v3 round-trip + upgrade.

use crate::{isa_check, policy_check, refine_check};

#[test]
fn chain_check() {
    let q = "(set-logic QF_ABV)\n(check-sat)".to_string();
    let h = probare_core::sha256(q.as_bytes());
    let mut acc = [0u8; 32];
    let mut inp = acc.to_vec();
    inp.extend_from_slice(&h);
    acc = probare_core::sha256(&inp);
    assert_eq!(
        refine_check::check_chain(&[(q.clone(), h)], "QF_ABV", &acc),
        refine_check::CheckResult::Valid
    );
    let mut bad_acc = acc;
    bad_acc[0] ^= 0xff;
    assert!(matches!(
        refine_check::check_chain(&[(q, h)], "QF_ABV", &bad_acc),
        refine_check::CheckResult::Invalid { .. }
    ));
}

#[test]
fn isa_check_bounds_and_cfg() {
    assert_eq!(
        isa_check::check_isa(&["ADD".into()], &|_| true, (0, 100), &[50]),
        isa_check::IsaCheck::Valid
    );
    assert!(matches!(
        isa_check::check_isa(&["ADD".into()], &|_| true, (0, 100), &[200]),
        isa_check::IsaCheck::Invalid { .. }
    ));
    assert!(matches!(
        isa_check::check_isa(&["BOGUS".into()], &|m| m == "ADD", (0, 100), &[50]),
        isa_check::IsaCheck::Invalid { .. }
    ));
    assert_eq!(
        isa_check::check_cfg(&[0x401000, 0x401010], &[0x401010]),
        isa_check::IsaCheck::Valid
    );
    assert!(matches!(
        isa_check::check_cfg(&[0x401000, 0x401010], &[0x401005]),
        isa_check::IsaCheck::Invalid { .. }
    ));
}

#[test]
fn policy_no_drop() {
    let h = probare_core::sha256(b"p");
    assert_eq!(
        policy_check::check_policy(&h, "p", 5, 5),
        policy_check::PolicyCheck::Valid
    );
    assert!(matches!(
        policy_check::check_policy(&h, "p", 5, 4),
        policy_check::PolicyCheck::Invalid { .. }
    ));
    assert!(matches!(
        policy_check::check_policy(&h, "other", 5, 5),
        policy_check::PolicyCheck::Invalid { .. }
    ));
}

#[test]
fn acceptance_gate() {
    // Full .pch v3 round-trip + v2 -> v3 upgrade + policy + refinement-chain verification.
    let q1 = "(set-logic QF_ABV)\n; pass1\n(check-sat)\n".to_string();
    let q2 = "(set-logic QF_ABV)\n; pass2\n(check-sat)\n".to_string();
    let h1 = probare_core::sha256(q1.as_bytes());
    let h2 = probare_core::sha256(q2.as_bytes());
    let mut acc = [0u8; 32];
    for h in [h1, h2] {
        let mut inp = Vec::with_capacity(64);
        inp.extend_from_slice(&acc);
        inp.extend_from_slice(&h);
        acc = probare_core::sha256(&inp);
    }
    let policy_str = "[memory_safety]\nAddNsw = true\n";
    let policy_hash = probare_core::sha256(policy_str.as_bytes());

    let v2 = probare_core::pch::PchHeaderV2::default().to_bytes();
    let v3_bytes = probare_evidence::pch_v3::upgrade_v2_to_v3(&v2, acc, policy_hash);
    assert_eq!(v3_bytes.len(), 512);
    let parsed = probare_evidence::pch_v3::parse_header(&v3_bytes);
    assert!(parsed.is_some());
    if let Some(hdr) = parsed {
        assert_eq!(&hdr.magic[0..4], b"LPCH");
        assert_eq!(hdr.version, 3);
        assert_eq!(
            refine_check::check_chain(
                &[(q1, h1), (q2, h2)],
                "QF_ABV",
                &hdr.refinement_chain_hash
            ),
            refine_check::CheckResult::Valid
        );
        assert_eq!(
            policy_check::check_policy(&hdr.policy_toml_hash, policy_str, 2, 2),
            policy_check::PolicyCheck::Valid
        );
    }
}
