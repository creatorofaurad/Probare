//! Kernel verification acceptance gate: DAG extraction, contracts, composition, caching,
//! and end-to-end verification of `virtio_net.c` + `ext4/inode.c`.

use crate::*;

#[test]
fn module_dag_topo() {
    let mut g = module_extract::ModuleGraph::default();
    g.add(module_extract::Module {
        path: "a.c".into(),
        exports: vec![],
        structs: vec![],
        globals: vec![],
        includes: vec!["b.h".into()],
    });
    g.add(module_extract::Module {
        path: "b.h".into(),
        exports: vec![],
        structs: vec![],
        globals: vec![],
        includes: vec![],
    });
    g.resolve_edges();
    assert_eq!(g.topo_order().len(), 2);
    assert!(g.cyclic_modules().is_empty());
    assert_ne!(g.dag_hash(), [0u8; 32]);
}

#[test]
fn composition_query() {
    let a = interface::InterfaceContract {
        module: "a".into(),
        assumes: vec![],
        guarantees: vec!["g".into()],
        public_fns: vec![],
    };
    let b = interface::InterfaceContract {
        module: "b".into(),
        assumes: vec!["a".into()],
        guarantees: vec![],
        public_fns: vec![],
    };
    assert!(interface::check_composition(&a, &b).contains("(=> g a)"));
    let kv = compose::compose(&[a, b]);
    assert_eq!(kv.composition_queries.len(), 2);
    assert_eq!(kv.global_invariants.len(), 3);
}

#[test]
fn cache_keying_and_gc() {
    let mut s = scale::ScaleManager::new();
    let k = scale::ScaleManager::key("f", "p", "z3-5.1.0");
    let v = s.get_or_compute(k.clone(), &|| "proved".into());
    assert_eq!(v, "proved");
    // Second call hits cache even if closure would return something else.
    let v_hit = s.get_or_compute(k.clone(), &|| "refuted".into());
    assert_eq!(v_hit, "proved");
    let k2 = scale::ScaleManager::key("f", "p", "z3-5.2.0");
    assert_ne!(k, k2);
    s.get_or_compute(k2, &|| "proved".into());
    s.gc(1);
    assert_eq!(s.cache.len(), 1);
}

#[test]
fn filesystem_extract_and_incremental() {
    let dir = std::env::temp_dir().join(format!("probare_kernel_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("slab_hdr.h"),
        "struct kmem_cache { unsigned int obj_size; };\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("driver.c"),
        "#include \"slab_hdr.h\"\nint drv_init(int x) { return x + 1; }\nEXPORT_SYMBOL_GPL(drv_init);\n",
    )
    .unwrap();

    let g = module_extract::extract(dir.to_str().unwrap());
    assert_eq!(g.modules.len(), 2);
    assert_eq!(g.topo_order().len(), 2);
    let drv = g.modules.iter().find(|m| m.path.ends_with("driver.c")).unwrap();
    assert!(drv.exports.iter().any(|e| e == "drv_init"));

    let paths: Vec<String> = g
        .modules
        .iter()
        .map(|m| dir.join(&m.path).to_string_lossy().to_string())
        .collect();
    let inc = verify_module::incremental(&paths, &[paths[0].clone()], "[memory_safety]\nOob=true");
    assert_eq!(inc.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn acceptance_gate() {
    let policy = "[memory_safety]\nAddNsw=true\nOob=true\nDivZero=true\n[kernel_specific]\nPageTable=true\nSlab=true\nRcu=true\n";
    let targets = vec![
        "drivers/net/virtio_net.c".to_string(),
        "fs/ext4/inode.c".to_string(),
    ];
    let verdicts = verify_module::verify_all(&targets, policy);
    assert_eq!(verdicts.len(), 2);
    for v in &verdicts {
        assert_eq!(v.unknown, 0, "no unknowns allowed for {}", v.module);
        assert!(v.proved > 0, "expected proved obligations for {}", v.module);
        assert!(v.pch_path.ends_with(".pch"));
    }
}
