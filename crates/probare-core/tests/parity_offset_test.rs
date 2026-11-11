use probare_core::pch::{offsets, PchHeaderV2, PCH_MAGIC, PCH_VERSION_2, ProofKind, ProofPackaging};

#[test]
fn test_rust_c_exact_offset_parity() {
    assert_eq!(PchHeaderV2::SIZE, 256);
    assert_eq!(offsets::MAGIC, 0);
    assert_eq!(offsets::VERSION, 4);
    assert_eq!(offsets::ISA_TARGET, 6);
    assert_eq!(offsets::CHECKER_MIN_VERSION, 8);
    assert_eq!(offsets::PROOF_KIND, 10);
    assert_eq!(offsets::PROOF_PACKAGING, 11);
    assert_eq!(offsets::ADVISORY_SOLVER_MASK, 12);
    assert_eq!(offsets::RESERVED_PAD, 13);
    assert_eq!(offsets::IR_SHA256, 16);
    assert_eq!(offsets::BIN_SHA256, 48);
    assert_eq!(offsets::PROOF_DIGEST, 80);
    assert_eq!(offsets::VACUITY_WITNESS_DIGEST, 112);
    assert_eq!(offsets::PROOF_OFFSET, 144);
    assert_eq!(offsets::PROOF_LEN, 152);
    assert_eq!(offsets::SIGNER_ID, 160);
    assert_eq!(offsets::RESERVED_EXPANSION, 168);
    assert_eq!(offsets::SIGNATURE, 192);
    assert_eq!(offsets::TOTAL_SIZE, 256);

    let h = PchHeaderV2::default();
    let bytes = h.to_bytes();
    assert_eq!(bytes.len(), 256);

    // Verify raw byte slice positions directly match offsets
    assert_eq!(&bytes[offsets::MAGIC..offsets::VERSION], &PCH_MAGIC);
    assert_eq!(u16::from_le_bytes([bytes[offsets::VERSION], bytes[offsets::VERSION+1]]), PCH_VERSION_2);
    assert_eq!(bytes[offsets::PROOF_KIND], ProofKind::Drat as u8);
    assert_eq!(bytes[offsets::PROOF_PACKAGING], ProofPackaging::Sidecar as u8);
    assert_eq!(bytes[offsets::ADVISORY_SOLVER_MASK], 0x7F);
}
