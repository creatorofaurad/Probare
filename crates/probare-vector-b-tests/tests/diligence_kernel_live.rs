//! Diligence Gate 4/5: Live Z3 + cvc5 dual-solver verification via `probare-kernel`
//! against real kernel C verification suites on disk (Linux 7.4.0-rc3 `io_uring`/`vhost`,
//! DPDK v26.11-rc4 `vhost`, and FreeRTOS kernel) plus negative bug-refutation verification.

use std::path::PathBuf;
use std::time::Instant;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

#[test]
fn kernel_live_dual_solver_on_real_linux_dpdk_freertos_targets() {
    let root = repo_root();
    let policy = "[memory_safety]\nAddNsw=true\nOob=true\nDivZero=true\n";

    let linux_patched = root.join("targets/linux_kernel/linux_patched.c");
    let linux_unpatched = root.join("targets/linux_kernel/linux_unpatched.c");
    let dpdk_patched = root.join("targets/dpdk_vhost/dpdk_patched.c");
    let freertos_patched = root.join("targets/freertos_kernel/freertos_patched.c");

    for p in [&linux_patched, &linux_unpatched, &dpdk_patched, &freertos_patched] {
        assert!(p.is_file(), "missing kernel target on disk: {}", p.display());
    }

    let t0 = Instant::now();
    let targets = vec![
        linux_patched.to_string_lossy().to_string(),
        linux_unpatched.to_string_lossy().to_string(),
        dpdk_patched.to_string_lossy().to_string(),
        freertos_patched.to_string_lossy().to_string(),
    ];
    let verdicts = probare_kernel::verify_module::verify_all(&targets, policy);
    assert_eq!(verdicts.len(), 4);
    let [v_linux_ok, v_linux_bug, v_dpdk_ok, v_freertos_ok] = verdicts.as_slice() else {
        unreachable!()
    };
    let elapsed_ms = t0.elapsed().as_millis();

    eprintln!(
        "[DILIGENCE 4/5] Live Z3+cvc5 kernel verdicts ({elapsed_ms} ms total):\n  linux_patched.c:    proved={} refuted={} unknown={}\n  linux_unpatched.c:  proved={} refuted={} unknown={}\n  dpdk_patched.c:     proved={} refuted={} unknown={}\n  freertos_patched.c: proved={} refuted={} unknown={}",
        v_linux_ok.proved, v_linux_ok.refuted, v_linux_ok.unknown,
        v_linux_bug.proved, v_linux_bug.refuted, v_linux_bug.unknown,
        v_dpdk_ok.proved, v_dpdk_ok.refuted, v_dpdk_ok.unknown,
        v_freertos_ok.proved, v_freertos_ok.refuted, v_freertos_ok.unknown,
    );

    // Patched real-world kernel suites MUST prove obligations with ZERO false positives (refuted == 0).
    assert!(
        v_linux_ok.proved > 0 && v_linux_ok.refuted == 0 && v_linux_ok.unknown == 0,
        "linux_patched.c must be cleanly proved by Z3+cvc5: {v_linux_ok:?}"
    );
    assert!(
        v_dpdk_ok.proved > 0 && v_dpdk_ok.refuted == 0 && v_dpdk_ok.unknown == 0,
        "dpdk_patched.c must be cleanly proved by Z3+cvc5: {v_dpdk_ok:?}"
    );
    assert!(
        v_freertos_ok.proved > 0 && v_freertos_ok.refuted == 0 && v_freertos_ok.unknown == 0,
        "freertos_patched.c must be cleanly proved by Z3+cvc5: {v_freertos_ok:?}"
    );

    // Unpatched Linux 7.4.0-rc3 suite MUST actually REFUTE real kernel vulnerabilities via Z3+cvc5+replay!
    assert!(
        v_linux_bug.refuted > 0,
        "linux_unpatched.c MUST catch real io_uring/vhost vulnerabilities as REFUTED: {v_linux_bug:?}"
    );
}
