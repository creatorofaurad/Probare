//! Verifies byte-exact offset parity for the canonical 256-byte `PchHeaderV2` structure.

use probare_core::pch::{offsets, PchBugType, PchHeaderV2, PchVerdict, PCH_MAGIC, PCH_VERSION_2};

#[test]
fn test_rust_c_exact_offset_parity() {
    assert_eq!(PchHeaderV2::SIZE, 256);
    assert_eq!(PchHeaderV2::SIGNED_LEN, 192);
    assert_eq!(offsets::MAGIC, 0);
    assert_eq!(offsets::VERSION, 4);
    assert_eq!(offsets::VERDICT, 5);
    assert_eq!(offsets::BUG_TYPE, 6);
    assert_eq!(offsets::LINE, 14);
    assert_eq!(offsets::K_BOUND, 18);
    assert_eq!(offsets::SOLVER1, 22);
    assert_eq!(offsets::SOLVER2, 38);
    assert_eq!(offsets::LL_SHA256, 54);
    assert_eq!(offsets::SMT_SHA256, 86);
    assert_eq!(offsets::RESULTS_SHA256, 118);
    assert_eq!(offsets::EXPLOIT_SHA256, 150);
    assert_eq!(offsets::TIMESTAMP, 182);
    assert_eq!(offsets::RESERVED, 190);
    assert_eq!(offsets::SIGNATURE, 192);
    assert_eq!(offsets::TOTAL_SIZE, 256);

    let h = PchHeaderV2::default();
    let bytes = h.to_bytes();
    assert_eq!(bytes.len(), 256);
    assert_eq!(&bytes[offsets::MAGIC..offsets::VERSION], &PCH_MAGIC);
    assert_eq!(bytes[offsets::VERSION], PCH_VERSION_2);
    assert_eq!(bytes[offsets::VERDICT], PchVerdict::Proved as u8);
    assert_eq!(bytes[offsets::BUG_TYPE], PchBugType::None as u8);
}
