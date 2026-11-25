//! Autoform gate: 26/26 templates instantiate; policy validates; SER >= 2x reduction;
//! SemPattern detects SpectreV1; iterative Tarjan handles cycles, DAGs, and 10,000-node chains.

use crate::*;

/// Normative template count gate.
pub const GATE_TEMPLATES: usize = 26;

#[test]
fn templates_complete_and_instantiate() {
    assert_eq!(VC_TEMPLATES.len(), GATE_TEMPLATES);
    for t in VC_TEMPLATES {
        assert!(t.smt.contains("(assert"), "{}", t.name);
        let inst = t.instantiate("fn kernel_op(a: i64, b: i64) -> i64 { a + b }");
        assert!(inst.contains("(set-logic "), "{}", t.name);
        assert!(inst.contains("(assert "), "{}", t.name);
        assert!(inst.contains("(check-sat)"), "{}", t.name);
    }
}

#[test]
fn policy_parse_validate_conflicts_and_globs() {
    let toml = r#"
        [memory_safety]
        AddNsw = true
        DivZero = true
        targets = ["drivers/*", "mm/slab*"]

        [[assumption]]
        function = "kmalloc"
        param = "size"
        constraint = "(bvule size (_ bv4096 64))"
    "#;
    let p = policy::parse_policy(toml).unwrap();
    assert!(p.enables("AddNsw"));
    assert!(p.enables("DivZero"));
    assert!(p.matches_target("AddNsw", "drivers/virtio_net"));
    assert!(p.matches_target("AddNsw", "mm/slab_common"));
    assert!(!p.matches_target("AddNsw", "fs/ext4"));
    assert!(p.validate(&["kmalloc".into()]).is_ok());
    assert!(matches!(
        p.validate(&[]),
        Err(PolicyError::UnknownFunction(f)) if f == "kmalloc"
    ));

    // Conflict rejection.
    let bad = "[side_channels]\nSpectreV1 = true\nallow_unfenced_load = true\n";
    let pb = policy::parse_policy(bad).unwrap();
    assert!(matches!(pb.validate(&[]), Err(PolicyError::Conflict { .. })));
}

#[test]
fn ser_reduction_exceeds_2x() {
    // 8 relevant bytes out of 1000-byte frame => 125x reduction (>= 2x gate).
    let s = micro_update::compute_ser("region_bytes=1000\nload i64 0x0\n");
    assert_eq!(s.abstracted_bytes, 8);
    assert_eq!(s.original_bytes, 1000);
    assert!(s.reduction() >= 2.0);
    assert!(s.smt.contains("ser_abs"));

    // Also test direct MemoryState walk.
    let mut ms = probare_ir::MemoryState::new(64, 8);
    let _ = ms.load(probare_ir::Term::bv_lit(0x20, 64));
    let s2 = micro_update::compute_ser_from_memory(&ms, 512);
    assert!(s2.reduction() >= 2.0);
}

#[test]
fn sempat_spectre_v1_detection() {
    let pol = policy::parse_policy("[side_channels]\nSpectreV1 = true\n").unwrap();
    let hits = sempat::scan("load(attacker_index); store(shared_cache);", &pol);
    assert_eq!(hits, vec!["SpectreV1"]);
    let fenced = sempat::scan("lfence; load(attacker_index); store(shared_cache);", &pol);
    assert!(fenced.is_empty());
}

#[test]
fn tarjan_scc_and_from_ir_and_deep_chain() {
    let mut g = callgraph::CallGraph {
        nodes: vec!["a".into(), "b".into(), "c".into()],
        edges: vec![vec![1], vec![2], vec![0]],
    };
    let sccs = callgraph::scc_tarjan(&g);
    assert!(sccs.iter().any(|c| c.len() == 3));
    assert!(g.is_recursive(&sccs, 0));

    g.edges = vec![vec![1], vec![2], vec![]];
    let sccs = callgraph::scc_tarjan(&g);
    assert!(sccs.iter().all(|c| c.len() == 1));
    assert!(!g.is_recursive(&sccs, 0));

    // Prove zero host recursion on a 10,000-node chain.
    let n = 10_000usize;
    let deep = callgraph::CallGraph {
        nodes: (0..n).map(|i| format!("f{i}")).collect(),
        edges: (0..n).map(|i| if i + 1 < n { vec![i + 1] } else { vec![] }).collect(),
    };
    let deep_sccs = callgraph::scc_tarjan(&deep);
    assert_eq!(deep_sccs.len(), n);

    // Build from LLVM IR and check summary threshold >= 50 blocks.
    let ir = "define void @a() {\n  call void @b()\n}\ndefine void @b() {\n  call void @a()\n}\n";
    let cg = callgraph::CallGraph::from_ir(ir);
    assert_eq!(cg.nodes.len(), 2);
    assert_eq!(cg.needs_summary(&[10, 65]), vec![1]);
}

#[test]
fn acceptance_gate() {
    let vcs = autoform(
        "region_bytes=1000\nfn f(a: i64, b: i64) { load i64 0x0; }",
        "[memory_safety]\nAddNsw=true\nDivZero=true\n[side_channels]\nSpectreV1=true\n",
    )
    .unwrap();
    assert!(vcs.len() >= 4);
    assert_eq!(VC_TEMPLATES.len(), GATE_TEMPLATES);
}
