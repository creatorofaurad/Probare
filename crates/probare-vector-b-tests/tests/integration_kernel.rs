//! Kernel gate: virtio_net.c + ext4/inode.c fully decided (0 unknowns) + .pch v3 valid.

#[test]
fn kernel_gate() {
    let policy = "[memory_safety]\nAddNsw=true\nOob=true\nDivZero=true\n[kernel_specific]\nPageTable=true\nSlabIntegrity=true\nRcuProgress=true\n";
    let targets = vec![
        "drivers/net/virtio_net.c".to_string(),
        "fs/ext4/inode.c".to_string(),
    ];

    let verdicts = probare_kernel::verify_module::verify_all(&targets, policy);
    assert_eq!(verdicts.len(), 2);
    for v in &verdicts {
        assert_eq!(v.unknown, 0, "no unknowns allowed for {}", v.module);
        assert!(v.proved > 0, "expected proved obligations for {}", v.module);
    }

    // Whole-kernel contract composition + .pch v3 sealing + offline policy check.
    let c1 = probare_kernel::interface::InterfaceContract {
        module: "drivers/net/virtio_net.c".into(),
        assumes: vec!["slab_ready".into()],
        guarantees: vec!["virtnet_bounds_ok".into()],
        public_fns: vec!["virtnet_xmit_bounds".into()],
    };
    let c2 = probare_kernel::interface::InterfaceContract {
        module: "fs/ext4/inode.c".into(),
        assumes: vec!["virtnet_bounds_ok".into()],
        guarantees: vec!["slab_ready".into()],
        public_fns: vec!["ext4_check_extent".into()],
    };
    let kv = probare_kernel::compose::compose(&[c1, c2]);
    assert_eq!(kv.modules_proved, 2);
    assert_eq!(kv.global_invariants.len(), 3);

    let hdr = probare_evidence::pch_v3::PchV3Header {
        policy_toml_hash: probare_core::sha256(policy.as_bytes()),
        ..probare_evidence::pch_v3::PchV3Header::default()
    };
    let bytes = probare_evidence::pch_v3::emit_header(&hdr);
    assert_eq!(bytes.len(), 512);
    let parsed = probare_evidence::pch_v3::parse_header(&bytes).unwrap();
    let total_proved: usize = verdicts.iter().map(|v| v.proved).sum();
    assert_eq!(
        probare_verify::policy_check::check_policy(
            &parsed.policy_toml_hash,
            policy,
            total_proved,
            total_proved
        ),
        probare_verify::policy_check::PolicyCheck::Valid
    );
}
