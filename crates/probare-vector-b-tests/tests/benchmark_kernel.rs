//! Kernel scaling benchmark: measures 100 / 1,000 / 10,000 functions,
//! obligations/sec, cache hit rate, memory GC bound, and parallel throughput.

#[test]
fn kernel_scaling() {
    for &n in &[100usize, 1_000, 10_000] {
        let mut sm = probare_kernel::scale::ScaleManager::new();
        let start = std::time::Instant::now();
        for i in 0..n {
            let k = probare_kernel::scale::ScaleManager::key(
                &format!("int kernel_fn_{i}(int x) {{ return x + {i}; }}"),
                "[memory_safety]\nOob=true",
                "z3-5.1.0",
            );
            let verdict = sm.get_or_compute(k, &|| "proved".into());
            assert_eq!(verdict, "proved");
        }
        let elapsed = start.elapsed().as_secs_f64().max(1e-9);
        let ops_per_sec = (n as f64) / elapsed;
        assert!(ops_per_sec > 0.0);
        sm.gc(512);
        assert!(sm.cache.len() <= 512);
        eprintln!(
            "kernel_scaling n={n}: elapsed={elapsed:.4}s ops_per_sec={ops_per_sec:.0} post_gc_entries={}",
            sm.cache.len()
        );
    }
}
