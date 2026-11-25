//! Phase 10 acceptance gate: refinement-chain, ISA/CFG, policy, and `.pch` v3 round-trip + upgrade.

use crate::{drat_rup, isa_check, policy_check, refine_check};

#[test]
fn drat_rup_accepts_sound_unsat_and_rejects_forged() {
    // Classic UNSAT CNF: (1 v 2) ^ (1 v -2) ^ (-1 v 2) ^ (-1 v -2)
    let cnf = "p cnf 2 4\n1 2 0\n1 -2 0\n-1 2 0\n-1 -2 0\n";
    // Sound RUP derivation: derive (1), then derive empty clause (0).
    let sound_drat = "1 0\n0\n";
    assert_eq!(
        drat_rup::verify_drat_cnf(cnf, sound_drat),
        refine_check::CheckResult::Valid
    );

    // Forged proof on SAT CNF: (1 v 2) ^ (-1 v 2) is SAT (x2 = true); claiming 0 MUST fail!
    let sat_cnf = "p cnf 2 2\n1 2 0\n-1 2 0\n";
    assert!(matches!(
        drat_rup::verify_drat_cnf(sat_cnf, "0\n"),
        refine_check::CheckResult::Invalid { .. }
    ));
    // Forged non-entailed intermediate clause (-2) on SAT CNF MUST fail!
    assert!(matches!(
        drat_rup::verify_drat_cnf(sat_cnf, "-2 0\n0\n"),
        refine_check::CheckResult::Invalid { .. }
    ));

    // Sound RAT proof: on UNSAT CNF with deletion and RAT step.
    let pigeon_cnf = "p cnf 2 3\n1 0\n-1 2 0\n-2 0\n";
    assert_eq!(
        drat_rup::verify_drat_cnf(pigeon_cnf, "2 0\n0\n"),
        refine_check::CheckResult::Valid
    );
}

#[test]
fn alethe_resolution_accepts_sound_and_rejects_bogus() {
    let sound = "\
(assume h0 (cl a b))
(assume h1 (cl (not a) b))
(assume h2 (cl (not b)))
(step t0 (cl b) :rule resolution :premises (h0 h1))
(step t1 (cl) :rule resolution :premises (t0 h2))
";
    assert_eq!(
        drat_rup::verify_alethe_resolution(sound),
        refine_check::CheckResult::Valid
    );

    // Forged Alethe step jumping straight to empty clause from non-complementary clauses MUST fail!
    let forged = "\
(assume h0 (cl a b))
(assume h1 (cl c d))
(step t0 (cl) :rule resolution :premises (h0 h1))
";
    assert!(matches!(
        drat_rup::verify_alethe_resolution(forged),
        refine_check::CheckResult::Invalid { .. }
    ));
}

#[test]
fn signed_pch_v3_ed25519_verification_and_tamper_rejection() {
    let seed = probare_core::pch::DEFAULT_DEV_SIGNING_SEED;
    let vk = ed25519_dalek::SigningKey::from_bytes(&seed)
        .verifying_key()
        .to_bytes();
    let hdr = probare_evidence::pch_v3::PchV3Header {
        refinement_chain_hash: probare_core::sha256(b"chain_v3"),
        policy_toml_hash: probare_core::sha256(b"policy_v3"),
        isa_semantics_version: 2,
        ..probare_evidence::pch_v3::PchV3Header::default()
    };
    let signed = probare_evidence::pch_v3::emit_signed_header(&hdr, &seed);
    assert_eq!(signed.len(), 512);
    let verified = probare_evidence::pch_v3::verify_signed_header(&signed, &vk);
    assert_eq!(verified, Ok(hdr));

    // Flipping a single bit inside policy_toml_hash MUST invalidate the Ed25519 signature!
    let mut tampered = signed;
    tampered[50] ^= 0x01;
    assert!(probare_evidence::pch_v3::verify_signed_header(&tampered, &vk).is_err());
}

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
